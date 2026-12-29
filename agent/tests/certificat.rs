//! CFG-63 : certificat du serveur validé par le système ou par l'autorité fournie, jamais pour un autre nom
//! ni pour un autre usage. Chaque cas est une vraie poignée de main avec un serveur HTTPS.

mod commun;

use std::fs;

use commun::{Authority, FakeApi, self_signed};
use rcgen::ExtendedKeyUsagePurpose::{ClientAuth, ServerAuth};
use rcgen::KeyPair;
use rustls::pki_types::CertificateDer;
use tafarina_agent::api::{AgentApi, Failure};
use tafarina_agent::config::AgentConfig;
use tafarina_agent::report::EnrollRequest;

/// L'agent accepte-t-il un serveur qui présente `chain`, avec `ca` pour autorité fournie ?
fn accepted(chain: &[&CertificateDer<'static>], key: &KeyPair, ca: Option<&str>) -> bool {
    let api = FakeApi::start(chain.iter().map(|c| (*c).clone()).collect(), key);
    api.answer(|_| (201, "", r#"{ "agentId": 1, "secret": "saa_x" }"#.into()));
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("ca.pem");
    fs::write(&file, ca.unwrap_or_default()).unwrap();
    let config = AgentConfig::parse(Some(&format!("https://localhost:{}", api.port)), None, ca.and(file.to_str()));
    let client = AgentApi::new(&config.ok().unwrap()).ok().unwrap();
    let request = EnrollRequest { token: "sae_x", hostname: "pc", operating_system: None, agent_version: "1" };
    match client.enroll(&request) {
        Ok(_) => true,
        Err(failure) => {
            assert_eq!(failure, Failure::Failed("certificat du serveur refusé".into()));
            assert!(api.paths().is_empty(), "rien n'est envoyé à un serveur refusé");
            false
        }
    }
}

#[test]
fn cfg_63_autorite_fournie_ou_systeme_jamais_un_autre_nom() {
    let (root, other) = (Authority::root("Autorité de l'organisation"), Authority::root("Autre autorité"));
    let (leaf, key) = root.leaf("localhost", None);
    assert!(accepted(&[&leaf], &key, Some(&root.pem)));
    assert!(accepted(&[&leaf], &key, Some(&format!("{}{}", other.pem, root.pem))));
    assert!(!accepted(&[&leaf], &key, Some(&other.pem)));
    assert!(!accepted(&[&leaf], &key, None)); // inconnue du système
    let (leaf, key) = root.leaf("autre.exemple.org", None);
    assert!(!accepted(&[&leaf], &key, Some(&root.pem)));
}

#[test]
fn cfg_63_autorite_intermediaire_presentee_par_le_serveur() {
    // Le cas d'une autorité d'organisation : l'installation ne fournit que la racine ; le serveur
    // présente l'intermédiaire avec son certificat.
    let (root, other) = (Authority::root("Racine de l'organisation"), Authority::root("Autre racine"));
    let intermediate = root.intermediate("Autorité intermédiaire");
    let (leaf, key) = intermediate.leaf("localhost", Some(ServerAuth));
    assert!(accepted(&[&leaf, &intermediate.der], &key, Some(&root.pem)));
    // Sans l'intermédiaire, rien ne relie le serveur à la racine ; l'intermédiaire seul ne vaut pas confiance.
    assert!(!accepted(&[&leaf], &key, Some(&root.pem)));
    assert!(!accepted(&[&leaf, &intermediate.der], &key, Some(&other.pem)));
    // Présenter soi-même sa racine ne donne aucune confiance.
    assert!(!accepted(&[&leaf, &intermediate.der, &root.der], &key, Some(&other.pem)));
    let (leaf, key) = intermediate.leaf("autre.exemple.org", Some(ServerAuth));
    assert!(!accepted(&[&leaf, &intermediate.der], &key, Some(&root.pem)));
}

#[test]
fn cfg_63_l_autorite_fournie_n_accepte_qu_un_certificat_d_authentification_serveur() {
    // Un certificat client émis au même nom par cette autorité ne vaut pas serveur.
    let root = Authority::root("Racine de l'organisation");
    let intermediate = root.intermediate("Autorité intermédiaire");
    for (usage, expected) in [(ServerAuth, true), (ClientAuth, false)] {
        let (leaf, key) = root.leaf("localhost", Some(usage.clone()));
        assert_eq!(accepted(&[&leaf], &key, Some(&root.pem)), expected);
        let (leaf, key) = intermediate.leaf("localhost", Some(usage));
        assert_eq!(accepted(&[&leaf, &intermediate.der], &key, Some(&root.pem)), expected);
    }
}

#[test]
fn cfg_63_certificat_autosigne_du_serveur_fourni_comme_autorite() {
    let (leaf, pem, key) = self_signed("localhost", None, false);
    assert!(accepted(&[&leaf], &key, Some(&pem)));
    assert!(!accepted(&[&leaf], &key, None));
    // Un autre certificat autosigné, au même nom, n'est pas celui qui a été fourni.
    let (impostor, _, impostor_key) = self_signed("localhost", None, false);
    assert!(!accepted(&[&impostor], &impostor_key, Some(&pem)));
    for (host, usage, expired) in
        [("autre.exemple.org", None, false), ("localhost", Some(ClientAuth), false), ("localhost", None, true)]
    {
        let (leaf, pem, key) = self_signed(host, usage, expired);
        assert!(!accepted(&[&leaf], &key, Some(&pem)), "{host}, périmé : {expired}");
    }
}
