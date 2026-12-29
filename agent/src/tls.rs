//! Certificat du serveur (CFG-63) : validé par le magasin du système, ou par l'autorité de
//! l'organisation fournie à l'installation ; le nom du serveur doit toujours correspondre.

use std::path::Path;
use std::sync::Arc;

use rustls::client::WebPkiServerVerifier;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::client::verify_server_name;
use rustls::crypto::{CryptoProvider, aws_lc_rs};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::server::ParsedCertificate;
use rustls::{CertificateError, ClientConfig, DigitallySignedStruct, Error, RootCertStore, SignatureScheme};
use x509_parser::prelude::{ASN1Time, FromDer, X509Certificate};

pub fn client_config(ca_file: Option<&Path>) -> Result<ClientConfig, String> {
    let provider = Arc::new(aws_lc_rs::default_provider());
    let system = rustls_platform_verifier::Verifier::new(provider.clone());
    let verifier: Arc<dyn ServerCertVerifier> = match ca_file {
        Some(file) => Arc::new(OrganisationVerifier::new(file, system.ok(), provider.clone())?),
        None => Arc::new(system.map_err(|e| format!("Magasin de certificats du système illisible ({e})."))?),
    };
    Ok(ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| e.to_string())?
        .dangerous()
        .with_custom_certificate_verifier(verifier)
        .with_no_client_auth())
}

/// Valide par le système, sinon par la seule autorité fournie ; jamais un nom qui ne correspond pas, ni un
/// certificat réservé à un autre usage que « authentification serveur » (ce que le système exige aussi).
/// Les certificats que le serveur présente avec le sien (autorités intermédiaires) servent à relier
/// le sien à l'autorité fournie ; ils ne donnent aucune confiance par eux-mêmes.
#[derive(Debug)]
struct OrganisationVerifier {
    /// Absent si le poste n'a aucune autorité : celle qui est fournie suffit alors.
    system: Option<rustls_platform_verifier::Verifier>,
    organisation: Arc<WebPkiServerVerifier>,
    authorities: Vec<CertificateDer<'static>>,
}

impl OrganisationVerifier {
    fn new(
        file: &Path,
        system: Option<rustls_platform_verifier::Verifier>,
        provider: Arc<CryptoProvider>,
    ) -> Result<Self, String> {
        let unreadable = |e: &dyn std::fmt::Display| format!("Autorité illisible : {} ({e}).", file.display());
        let pem = std::fs::read(file).map_err(|e| unreadable(&e))?;
        let authorities = CertificateDer::pem_slice_iter(&pem).collect::<Result<Vec<_>, _>>().map_err(|e| unreadable(&e))?;
        if authorities.is_empty() {
            return Err(format!("Aucun certificat dans {}.", file.display()));
        }
        let mut roots = RootCertStore::empty();
        for authority in &authorities {
            roots.add(authority.clone()).map_err(|e| unreadable(&e))?;
        }
        let organisation =
            WebPkiServerVerifier::builder_with_provider(Arc::new(roots), provider).build().map_err(|e| unreadable(&e))?;
        Ok(Self { system, organisation, authorities })
    }

    /// Le serveur présente un certificat autosigné, et c'est lui qui a été fourni comme autorité : il
    /// vaut à la fois racine et feuille, ce que la construction d'une chaîne refuse. Restent exigés le
    /// nom, les dates et l'usage ; la poignée de main prouve qu'il tient la clé.
    fn is_provided_itself(&self, certificate: &CertificateDer, name: &ServerName, now: UnixTime) -> Result<bool, Error> {
        if !self.authorities.iter().any(|authority| authority == certificate) {
            return Ok(false);
        }
        verify_server_name(&ParsedCertificate::try_from(certificate)?, name)?;
        let malformed = || Error::InvalidCertificate(CertificateError::BadEncoding);
        let (_, parsed) = X509Certificate::from_der(certificate).map_err(|_| malformed())?;
        let at = ASN1Time::from_timestamp(now.as_secs() as i64).map_err(|_| malformed())?;
        let usage = parsed.extended_key_usage().map_err(|_| malformed())?;
        Ok(parsed.issuer() == parsed.subject()
            && parsed.validity().is_valid_at(at)
            && usage.is_none_or(|usage| usage.value.server_auth))
    }
}

impl ServerCertVerifier for OrganisationVerifier {
    fn verify_server_cert(
        &self,
        certificate: &CertificateDer,
        presented: &[CertificateDer],
        name: &ServerName,
        ocsp: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        if let Some(system) = &self.system
            && let Ok(verified) = system.verify_server_cert(certificate, presented, name, ocsp, now)
        {
            return Ok(verified);
        }
        match self.organisation.verify_server_cert(certificate, presented, name, ocsp, now) {
            Err(_) if self.is_provided_itself(certificate, name, now)? => Ok(ServerCertVerified::assertion()),
            result => result,
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        certificate: &CertificateDer,
        signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        self.organisation.verify_tls12_signature(message, certificate, signature)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        certificate: &CertificateDer,
        signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        self.organisation.verify_tls13_signature(message, certificate, signature)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.organisation.supported_verify_schemes()
    }
}
