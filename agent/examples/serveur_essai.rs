//! Tafarina simulée pour les essais d'installation (scripts/essai-installation.*), jamais pour un vrai poste :
//! `serveur_essai <dossier>` écrit dans ce dossier son autorité (ca.pem) et son adresse (adresse.txt), puis
//! enrôle et accepte tout ; chaque requête reçue s'ajoute à requetes.jsonl, sans le secret ni le jeton.

#[path = "../tests/commun/mod.rs"]
mod commun;

use std::fs;
use std::io::Write;
use std::path::PathBuf;

fn main() {
    let folder = PathBuf::from(std::env::args_os().nth(1).expect("dossier attendu"));
    fs::create_dir_all(&folder).unwrap();
    let root = commun::Authority::root("Autorité d'essai");
    let intermediate = root.intermediate("Autorité intermédiaire d'essai");
    let (leaf, key) = intermediate.leaf("localhost", Some(rcgen::ExtendedKeyUsagePurpose::ServerAuth));
    let api = commun::FakeApi::start(vec![leaf, intermediate.der.clone()], &key);
    let log = folder.join("requetes.jsonl");
    fs::write(&log, "").unwrap();
    api.answer(move |request| {
        let mut body: serde_json::Value = serde_json::from_str(&request.body).unwrap_or_default();
        if let Some(token) = body.get_mut("token") {
            *token = token.as_str().is_some_and(|t| t.starts_with("sae_")).into();
        }
        let agent = request.authorization.as_deref().and_then(|a| a.split('.').next());
        let line = serde_json::json!({ "path": request.path, "agent": agent, "body": body });
        writeln!(fs::OpenOptions::new().append(true).open(&log).unwrap(), "{line}").unwrap();
        match request.path.as_str() {
            "/api/agent/enroll" => (201, "", r#"{ "agentId": 42, "secret": "saa_essai", "intervalHours": 24 }"#.into()),
            _ => (200, "", r#"{ "intervalHours": 24 }"#.into()),
        }
    });
    fs::write(folder.join("ca.pem"), &root.pem).unwrap();
    fs::write(folder.join("adresse.txt"), format!("https://localhost:{}", api.port)).unwrap();
    loop {
        std::thread::park();
    }
}
