use serde::Serialize;

/// Version de l'agent (sans le commit), comparée à celle de l'API (CFG-62).
pub fn version() -> &'static str {
    let version = option_env!("TAFARINA_AGENT_VERSION").unwrap_or("0.0.0-dev");
    version.split('+').next().unwrap_or(version)
}

/// Limites du rapport, alignées sur celles de l'API.
pub const MAX_SOFTWARE: usize = 5000;
pub const MAX_SERVICES: usize = 300;
pub const MAX_INTERFACES: usize = 64;

/// Rapport d'inventaire envoyé à `POST /api/agent/report` (CFG-60) : le poste et rien d'autre.
/// Aucune donnée d'utilisateur (ni compte connecté, ni fichiers, ni navigation, CFG-63).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub hostname: String,
    pub fqdn: Option<String>,
    pub domain: Option<String>,
    pub operating_system: Option<String>,
    pub os_version: Option<String>,
    pub kind: Option<String>,
    pub manufacturer: Option<String>,
    pub model: Option<String>,
    pub serial_number: Option<String>,
    pub interfaces: Vec<NetworkInterface>,
    pub software: Vec<Software>,
    pub services: Vec<String>,
    pub agent_version: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct NetworkInterface {
    pub name: Option<String>,
    pub mac: Option<String>,
    pub addresses: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Software {
    pub name: String,
    pub version: Option<String>,
}

/// Demande d'enrôlement (CFG-59) : le jeton n'y sert qu'une fois.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EnrollRequest<'a> {
    pub token: &'a str,
    pub hostname: &'a str,
    pub operating_system: Option<&'a str>,
    pub agent_version: &'a str,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn le_rapport_ne_porte_aucune_donnee_d_utilisateur() {
        let report = Report {
            hostname: "pc-01".into(),
            fqdn: None,
            domain: Some("corp.local".into()),
            operating_system: Some("Windows 11 Pro".into()),
            os_version: Some("24H2".into()),
            kind: Some("workstation".into()),
            manufacturer: Some("Dell Inc.".into()),
            model: Some("Latitude 7450".into()),
            serial_number: Some("5CG1234XYZ".into()),
            interfaces: vec![NetworkInterface {
                name: Some("Ethernet".into()),
                mac: Some("00:1A:2B:3C:4D:5E".into()),
                addresses: vec!["10.58.0.21".into()],
            }],
            software: vec![Software { name: "7-Zip".into(), version: Some("24.08".into()) }],
            services: vec!["WinDefend".into()],
            agent_version: "1.2.0".into(),
        };
        let json = serde_json::to_value(&report).unwrap();
        // Exactement le contrat de POST /api/agent/report (AgentReportDto) : ni compte, ni profil, ni fichier.
        let keys = |v: &serde_json::Value| v.as_object().unwrap().keys().cloned().collect::<Vec<_>>();
        assert_eq!(
            keys(&json),
            [
                "hostname",
                "fqdn",
                "domain",
                "operatingSystem",
                "osVersion",
                "kind",
                "manufacturer",
                "model",
                "serialNumber",
                "interfaces",
                "software",
                "services",
                "agentVersion"
            ]
        );
        assert_eq!(keys(&json["interfaces"][0]), ["name", "mac", "addresses"]);
        assert_eq!(keys(&json["software"][0]), ["name", "version"]);
        assert!(json["fqdn"].is_null());
    }
}
