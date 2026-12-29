//! Tafarina simulée : un vrai serveur HTTPS sur la boucle locale, ses certificats, et les requêtes reçues.
#![allow(dead_code)]

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

use rcgen::{BasicConstraints, CertificateParams, DnType, ExtendedKeyUsagePurpose, IsCa, Issuer, KeyPair, KeyUsagePurpose};
use rustls::pki_types::{CertificateDer, PrivatePkcs8KeyDer};

pub struct Request {
    pub path: String,
    pub authorization: Option<String>,
    pub body: String,
}

/// Statut, en-têtes de plus, corps.
pub type Answer = (u16, &'static str, String);
type Handler = Box<dyn Fn(&Request) -> Answer + Send>;

pub struct FakeApi {
    pub port: u16,
    pub requests: Arc<Mutex<Vec<Request>>>,
    handler: Arc<Mutex<Handler>>,
}

impl FakeApi {
    /// `chain` : le certificat du serveur, puis ceux qu'il présente avec lui.
    pub fn start(chain: Vec<CertificateDer<'static>>, key: &KeyPair) -> Self {
        let config = rustls::ServerConfig::builder_with_provider(Arc::new(rustls::crypto::aws_lc_rs::default_provider()))
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(chain, PrivatePkcs8KeyDer::from(key.serialize_der()).into())
            .unwrap();
        let config = Arc::new(config);
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let handler: Arc<Mutex<Handler>> = Arc::new(Mutex::new(Box::new(|_| (500, "", String::new()))));
        let (kept, answers) = (requests.clone(), handler.clone());
        std::thread::spawn(move || {
            for socket in listener.incoming().flatten() {
                let connection = rustls::ServerConnection::new(config.clone()).unwrap();
                let mut stream = BufReader::new(rustls::StreamOwned::new(connection, socket));
                // Un client qui refuse le certificat raccroche : rien n'est reçu.
                let Some(request) = read(&mut stream) else { continue };
                let (status, headers, body) = answers.lock().unwrap()(&request);
                kept.lock().unwrap().push(request);
                let head = format!("HTTP/1.1 {status} X\r\n{headers}Content-Type: application/json\r\nConnection: close\r\n");
                let stream = stream.get_mut();
                let _ = write!(stream, "{head}Content-Length: {}\r\n\r\n{body}", body.len());
                stream.conn.send_close_notify();
                let _ = stream.flush();
            }
        });
        Self { port, requests, handler }
    }

    pub fn answer(&self, handler: impl Fn(&Request) -> Answer + Send + 'static) {
        *self.handler.lock().unwrap() = Box::new(handler);
    }

    pub fn paths(&self) -> Vec<String> {
        self.requests.lock().unwrap().iter().map(|r| r.path.clone()).collect()
    }
}

fn read(stream: &mut impl BufRead) -> Option<Request> {
    let mut line = String::new();
    stream.read_line(&mut line).ok()?;
    let path = line.split(' ').nth(1)?.to_owned();
    let (mut authorization, mut length) = (None, 0);
    loop {
        line.clear();
        stream.read_line(&mut line).ok()?;
        let Some((name, value)) = line.trim_end().split_once(": ") else { break };
        match name.to_ascii_lowercase().as_str() {
            "authorization" => authorization = Some(value.to_owned()),
            "content-length" => length = value.parse().ok()?,
            _ => {}
        }
    }
    let mut body = vec![0; length];
    stream.read_exact(&mut body).ok()?;
    Some(Request { path, authorization, body: String::from_utf8(body).ok()? })
}

fn params(name: &str, hosts: &[&str]) -> CertificateParams {
    let mut params = CertificateParams::new(hosts.iter().map(|h| h.to_string()).collect::<Vec<_>>()).unwrap();
    params.distinguished_name.push(DnType::CommonName, name);
    params
}

pub struct Authority {
    issuer: Issuer<'static, KeyPair>,
    pub der: CertificateDer<'static>,
    pub pem: String,
}

impl Authority {
    fn build(name: &str, parent: Option<&Authority>) -> Self {
        let mut params = params(name, &[]);
        params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        params.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
        let key = KeyPair::generate().unwrap();
        let certificate = match parent {
            None => params.self_signed(&key),
            Some(parent) => params.signed_by(&key, &parent.issuer),
        }
        .unwrap();
        Self { der: certificate.der().clone(), pem: certificate.pem(), issuer: Issuer::new(params, key) }
    }

    pub fn root(name: &str) -> Self {
        Self::build(name, None)
    }

    pub fn intermediate(&self, name: &str) -> Self {
        Self::build(name, Some(self))
    }

    /// Certificat pour `host`, avec ou sans usage étendu.
    pub fn leaf(&self, host: &str, usage: Option<ExtendedKeyUsagePurpose>) -> (CertificateDer<'static>, KeyPair) {
        let mut params = params(host, &[host]);
        params.extended_key_usages = usage.into_iter().collect();
        let key = KeyPair::generate().unwrap();
        (params.signed_by(&key, &self.issuer).unwrap().der().clone(), key)
    }
}

/// Certificat autosigné pour `host`, marqué autorité, comme le fait `openssl req -x509`.
pub fn self_signed(
    host: &str,
    usage: Option<ExtendedKeyUsagePurpose>,
    expired: bool,
) -> (CertificateDer<'static>, String, KeyPair) {
    let mut params = params(host, &[host]);
    params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    params.extended_key_usages = usage.into_iter().collect();
    if expired {
        params.not_after = rcgen::date_time_ymd(2020, 1, 1);
    }
    let key = KeyPair::generate().unwrap();
    let certificate = params.self_signed(&key).unwrap();
    (certificate.der().clone(), certificate.pem(), key)
}
