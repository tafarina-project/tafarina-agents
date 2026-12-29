//! CFG-59, CFG-60, CFG-61, CFG-63 : enrôlement puis rapport, identité gardée et protégée, jeton effacé,
//! identité révoquée, nouvelles tentatives ; jamais de secret au journal. Contre un vrai serveur HTTPS.

mod commun;

use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use commun::{Answer, Authority, FakeApi, Request};
use rcgen::ExtendedKeyUsagePurpose::ServerAuth;
use serde_json::{Value, json};
use tafarina_agent::identity::{AgentIdentity, IdentityStore};
use tafarina_agent::journal::{Journal, Level};
use tafarina_agent::report::{NetworkInterface, Report, Software};
use tafarina_agent::runner::AgentRunner;
use tempfile::TempDir;

const HOUR: Duration = Duration::from_secs(3600);
const MINUTE: Duration = Duration::from_secs(60);

#[derive(Default)]
struct Lines(Mutex<Vec<String>>);

impl Journal for Lines {
    fn write(&self, _: Level, message: &str) {
        self.0.lock().unwrap().push(message.into());
    }
}

impl Lines {
    fn contain(&self, text: &str) -> bool {
        self.0.lock().unwrap().iter().any(|line| line.contains(text))
    }
}

fn sample() -> Report {
    Report {
        hostname: "pc-01".into(),
        fqdn: Some("pc-01.corp.local".into()),
        domain: Some("corp.local".into()),
        operating_system: Some("Windows 11 Pro".into()),
        os_version: Some("24H2".into()),
        kind: Some("workstation".into()),
        manufacturer: Some("Dell Inc.".into()),
        model: Some("Latitude 7450".into()),
        serial_number: Some("5CG1234XYZ".into()),
        interfaces: vec![NetworkInterface { name: None, mac: None, addresses: vec!["10.58.0.21".into()] }],
        software: vec![Software { name: "7-Zip".into(), version: Some("24.08".into()) }],
        services: vec!["WinDefend".into()],
        agent_version: "1.2.0".into(),
    }
}

struct Bench {
    dir: TempDir,
    api: FakeApi,
    log: Arc<Lines>,
}

impl Bench {
    fn new() -> Self {
        let root = Authority::root("Autorité de l'organisation");
        let (leaf, key) = root.leaf("localhost", Some(ServerAuth));
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("ca.pem"), &root.pem).unwrap();
        Self { dir, api: FakeApi::start(vec![leaf], &key), log: Arc::default() }
    }

    fn config_path(&self) -> PathBuf {
        self.dir.path().join("agent.json")
    }

    fn configure(&self, token: Option<&str>) {
        self.configure_server(token, &format!("https://localhost:{}", self.api.port));
    }

    fn configure_server(&self, token: Option<&str>, server: &str) {
        let mut config = json!({ "server": server, "caFile": self.dir.path().join("ca.pem") });
        if let Some(token) = token {
            config["enrollmentToken"] = token.into();
        }
        fs::write(self.config_path(), config.to_string()).unwrap();
    }

    fn store(&self) -> IdentityStore {
        IdentityStore::new(self.dir.path().join("identity.json"))
    }

    fn runner(&self) -> AgentRunner {
        AgentRunner::new(self.config_path(), self.store(), sample, self.log.clone())
    }
}

fn identity(agent_id: i64, secret: &str) -> AgentIdentity {
    AgentIdentity { agent_id, secret: secret.into() }
}

fn status(status: u16) -> impl Fn(&Request) -> Answer {
    move |_| (status, "", String::new())
}

/// Enrôle sous `identity`, puis accepte les rapports.
fn accept(id: i64, secret: &'static str, hours: i64) -> impl Fn(&Request) -> Answer {
    move |request| match request.path.as_str() {
        "/api/agent/enroll" => (201, "", json!({ "agentId": id, "secret": secret, "intervalHours": hours }).to_string()),
        "/api/agent/report" => (200, "", json!({ "intervalHours": hours }).to_string()),
        _ => (404, "", String::new()),
    }
}

#[test]
fn cfg_59_63_enrolement_puis_rapport_identite_gardee_et_jeton_efface() {
    let bench = Bench::new();
    bench.configure(Some("sae_jeton-secret"));
    bench.api.answer(accept(42, "saa_secret-de-l-agent", 12));
    let mut runner = bench.runner();

    let cycle = runner.run();
    assert!(cycle.reported, "{:?}", bench.log.0);
    assert!((HOUR.mul_f64(10.8)..=HOUR.mul_f64(13.2)).contains(&cycle.next));

    {
        // Enrôlement : le jeton, le nom et le système ; puis le rapport, sous l'identité d'agent.
        let requests = bench.api.requests.lock().unwrap();
        let enroll: Value = serde_json::from_str(&requests[0].body).unwrap();
        assert_eq!(requests[0].path, "/api/agent/enroll");
        assert_eq!(enroll["token"], "sae_jeton-secret");
        assert_eq!(enroll["hostname"], "pc-01");
        assert_eq!(enroll["operatingSystem"], "Windows 11 Pro");
        assert_eq!(enroll["agentVersion"], tafarina_agent::report::version());
        assert_eq!(requests[0].authorization, None);
        assert_eq!(requests[1].path, "/api/agent/report");
        assert_eq!(requests[1].authorization.as_deref(), Some("Agent 42.saa_secret-de-l-agent"));
        assert_eq!(serde_json::from_str::<Value>(&requests[1].body).unwrap()["serialNumber"], "5CG1234XYZ");
    }
    assert_eq!(bench.store().load(), Some(identity(42, "saa_secret-de-l-agent")));
    assert!(!fs::read_to_string(bench.config_path()).unwrap().contains("sae_jeton-secret"));

    // Cycle suivant : plus d'enrôlement, un rapport.
    assert!(runner.run().reported);
    assert_eq!(bench.api.paths(), ["/api/agent/enroll", "/api/agent/report", "/api/agent/report"]);
    assert!(bench.log.contain("agent 42") && !bench.log.contain("sae_") && !bench.log.contain("saa_"));
}

#[test]
fn cfg_59_jeton_refuse_ou_absent_on_reessaie_dans_une_heure() {
    let bench = Bench::new();
    bench.configure(Some("sae_jeton-secret"));
    bench.api.answer(status(401));
    let mut runner = bench.runner();
    let cycle = runner.run();
    assert_eq!((cycle.reported, cycle.next), (false, HOUR));
    assert_eq!(bench.store().load(), None);
    // Gardé : l'administrateur peut le remplacer.
    assert!(fs::read_to_string(bench.config_path()).unwrap().contains("sae_jeton-secret"));
    assert!(bench.log.contain("Jeton d'enrôlement refusé"));

    bench.configure(None);
    assert_eq!(runner.run().next, HOUR);
    assert!(bench.log.contain("Ni identité d'agent ni jeton") && !bench.log.contain("sae_"));
}

#[test]
fn cfg_59_reponse_d_enrolement_incomplete_ou_illisible() {
    let bench = Bench::new();
    bench.configure(Some("sae_x"));
    let mut runner = bench.runner();
    for body in [r#"{ "agentId": 0, "secret": "saa_x" }"#, r#"{ "agentId": 3, "secret": "" }"#, "<html>", ""] {
        bench.api.answer(move |_| (200, "", body.into()));
        assert!(!runner.run().reported);
        assert_eq!(bench.store().load(), None);
    }
    assert!(fs::read_to_string(bench.config_path()).unwrap().contains("sae_x"));
}

#[test]
fn cfg_63_identite_revoquee_effacee_puis_reenrolement_si_un_jeton_est_fourni() {
    let bench = Bench::new();
    bench.configure(None);
    bench.store().save(&identity(7, "saa_ancien")).unwrap();
    bench.api.answer(status(401));
    let mut runner = bench.runner();
    let cycle = runner.run();
    assert_eq!((cycle.reported, cycle.next), (false, HOUR));
    assert_eq!(bench.store().load(), None);

    // Avec un nouveau jeton : nouvel enrôlement sans attendre.
    bench.store().save(&identity(7, "saa_ancien")).unwrap();
    bench.configure(Some("sae_nouveau"));
    assert_eq!(runner.run().next, Duration::ZERO);
    bench.api.answer(accept(8, "saa_nouveau", 24));
    assert!(runner.run().reported);
    assert_eq!(bench.store().load(), Some(identity(8, "saa_nouveau")));
}

#[test]
fn cfg_61_reseau_absent_trop_tot_ou_rapport_refuse() {
    let bench = Bench::new();
    bench.store().save(&identity(5, "saa_x")).unwrap();
    let mut runner = bench.runner();

    // Un port que rien n'écoute.
    let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    bench.configure_server(None, &format!("https://localhost:{closed}"));
    assert_eq!(runner.run().next, 5 * MINUTE);
    assert!(bench.log.contain("connexion impossible"), "{:?}", bench.log.0);
    bench.configure_server(None, "https://nom-qui-n-existe-pas.invalid");
    assert_eq!(runner.run().next, 10 * MINUTE);
    assert!(bench.log.contain("nom du serveur introuvable"), "{:?}", bench.log.0);
    bench.configure(None);
    bench.api.answer(status(502));
    assert_eq!(runner.run().next, 20 * MINUTE);
    // Une redirection n'est pas suivie.
    bench.api.answer(|_| (302, "Location: https://ailleurs.invalid/\r\n", String::new()));
    assert_eq!(runner.run().next, 40 * MINUTE);
    assert!(bench.log.contain("HTTP 502") && bench.log.contain("HTTP 302"));

    bench.api.answer(|_| (429, "Retry-After: 900\r\n", String::new()));
    assert_eq!(runner.run().next, 15 * MINUTE);

    // Refusé tel quel (413, 400) : inutile d'insister avant l'intervalle.
    bench.api.answer(status(413));
    assert_eq!(runner.run().next, 24 * HOUR);
    bench.api.answer(|_| (400, "", r#"{ "message": "Rapport sans nom d'hôte." }"#.into()));
    assert_eq!(runner.run().next, 24 * HOUR);
    assert!(bench.log.contain("Rapport sans nom d'hôte."));
    assert_eq!(bench.store().load(), Some(identity(5, "saa_x"))); // l'identité reste
}

#[test]
fn cfg_63_adresse_http_refusee_sans_rien_envoyer() {
    let bench = Bench::new();
    bench.configure_server(Some("sae_x"), &format!("http://localhost:{}", bench.api.port));
    let cycle = bench.runner().run();
    assert_eq!((cycle.reported, cycle.next), (false, HOUR));
    assert!(bench.api.paths().is_empty() && bench.log.contain("HTTPS"));
}

#[test]
fn cfg_63_autorite_fournie_absente_ou_vide() {
    let bench = Bench::new();
    bench.configure(Some("sae_x"));
    fs::write(bench.dir.path().join("ca.pem"), "rien").unwrap();
    assert_eq!(bench.runner().run().next, HOUR);
    assert!(bench.log.contain("Aucun certificat"));
    fs::remove_file(bench.dir.path().join("ca.pem")).unwrap();
    assert_eq!(bench.runner().run().next, HOUR);
    assert!(bench.log.contain("Autorité illisible") && bench.api.paths().is_empty());
}
