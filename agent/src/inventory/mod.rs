//! Inventaire du poste (CFG-63, ADR-0034 point 2) : celui que lisent déjà les collecteurs SSH et
//! WinRM de l'API — nom, système, constructeur, modèle, numéro de série, interfaces, logiciels
//! installés, services actifs. Rien de ce qui touche un utilisateur : ni compte connecté, ni
//! profil, ni fichiers, ni navigation.

#[cfg_attr(windows, allow(dead_code))]
mod linux;
#[cfg_attr(not(windows), allow(dead_code))]
mod smbios;
#[cfg(windows)]
mod windows;
#[cfg_attr(not(windows), allow(dead_code))]
mod windows_facts;

use std::collections::HashSet;
use std::sync::mpsc;
use std::time::Duration;

use crate::report::{MAX_SERVICES, MAX_SOFTWARE, Software};

#[cfg(not(windows))]
pub use linux::collect;
#[cfg(windows)]
pub use windows::collect;

struct Names {
    hostname: String,
    fqdn: Option<String>,
    domain: Option<String>,
}

/// Nom court, nom complet et domaine du poste ; `lookup` donne le nom complet connu du DNS, et un nom
/// introuvable ou un DNS muet n'empêche rien.
fn names(host: &str, domain: Option<&str>, lookup: fn(&str) -> Option<String>) -> Names {
    let host = host.trim().trim_end_matches('.').to_owned();
    let (send, receive) = mpsc::channel();
    let asked = host.clone();
    std::thread::spawn(move || send.send(lookup(&asked)));
    let resolved = receive.recv_timeout(Duration::from_secs(3)).ok().flatten();
    qualify(&host, domain, resolved.as_deref())
}

fn qualify(host: &str, domain: Option<&str>, resolved: Option<&str>) -> Names {
    let mut fqdn = resolved.map(|name| name.trim_end_matches('.')).filter(|name| name.contains('.')).map(str::to_owned);
    let mut domain = domain.and_then(|d| clean(d, 200)).filter(|d| d != "(none)" && d != "localdomain");
    let mut short = host;
    if let Some((name, suffix)) = host.split_once('.') {
        fqdn = fqdn.or(Some(host.to_owned()));
        domain = domain.or(Some(suffix.to_owned()));
        short = name;
    }
    let fqdn = fqdn.or_else(|| domain.as_ref().map(|d| format!("{short}.{d}")));
    let domain = domain.or_else(|| fqdn.as_deref().and_then(|f| f.split_once('.')).map(|(_, suffix)| suffix.to_owned()));
    Names { hostname: short.to_lowercase(), fqdn: fqdn.map(|f| f.to_lowercase()), domain: domain.map(|d| d.to_lowercase()) }
}

/// MAC au format 00:1A:2B:3C:4D:5E ; vide ou nulle, rien.
fn mac(bytes: &[u8]) -> Option<String> {
    (bytes.len() == 6 && bytes.iter().any(|b| *b != 0))
        .then(|| bytes.iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(":"))
}

const PLACEHOLDERS: [&str; 11] = [
    "0",
    "none",
    "default string",
    "to be filled by o.e.m.",
    "not specified",
    "not applicable",
    "system serial number",
    "system product name",
    "system manufacturer",
    "o.e.m.",
    "123456789",
];

/// Valeur utile d'un champ du micrologiciel : les valeurs de remplissage des constructeurs sont écartées.
fn useful(value: &str) -> Option<String> {
    clean(value, 200).filter(|v| !PLACEHOLDERS.contains(&v.to_lowercase().as_str()))
}

/// Sans blancs autour ni zéros, coupé à `max` unités UTF-16 (ce que compte l'API) ; vide, rien.
fn clean(value: &str, max: usize) -> Option<String> {
    let value = value.replace('\0', " ");
    let mut length = 0;
    let kept: String = value
        .trim()
        .chars()
        .take_while(|c| {
            length += c.len_utf16();
            length <= max
        })
        .collect();
    (!kept.is_empty()).then_some(kept)
}

/// Clé de tri sans égard à la casse.
fn folded(text: &str) -> String {
    text.chars().flat_map(char::to_uppercase).collect()
}

/// Logiciels sans doublon, triés, dans la limite de l'API.
fn distinct_software(software: impl IntoIterator<Item = Software>) -> Vec<Software> {
    let mut seen = HashSet::new();
    let mut kept: Vec<_> = software.into_iter().filter(|s| seen.insert((s.name.to_lowercase(), s.version.clone()))).collect();
    kept.sort_by_cached_key(|s| folded(&s.name));
    kept.truncate(MAX_SOFTWARE);
    kept
}

/// Services sans doublon, triés, dans la limite de l'API.
fn distinct_services(services: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut kept: Vec<_> = services.into_iter().filter(|s| seen.insert(folded(s))).collect();
    kept.sort_by_cached_key(|s| folded(s));
    kept.truncate(MAX_SERVICES);
    kept
}

/// Type SMBIOS du châssis (DMI) → « workstation » (bureau, portable, tablette…) ou « server »
/// (serveur, lame, baie) ; sinon rien.
fn kind_of_chassis(chassis: u8) -> Option<&'static str> {
    match chassis {
        3..=11 | 13..=16 | 30..=32 | 35 | 36 => Some("workstation"),
        17 | 23 | 25 | 28 | 29 => Some("server"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn software(name: &str, version: &str) -> Software {
        Software { name: name.into(), version: Some(version.into()) }
    }

    #[test]
    fn doublons_et_limites_de_l_api() {
        let kept = distinct_software([
            software("Zoom", "6.1"),
            software("zoom", "6.1"),
            software("7-Zip", "24.08"),
            software("zoom", "6.2"),
        ]);
        assert_eq!(kept, [software("7-Zip", "24.08"), software("Zoom", "6.1"), software("zoom", "6.2")]);
        assert_eq!(distinct_software((0..6000).map(|i| software(&format!("p{i}"), "1"))).len(), MAX_SOFTWARE);
        assert_eq!(distinct_services(["ssh", "cron", "SSH"].map(String::from)), ["cron", "ssh"]);
        assert_eq!(distinct_services((0..400).map(|i| format!("s{i}"))).len(), MAX_SERVICES);
    }

    #[test]
    fn valeurs_de_remplissage_du_micrologiciel_ecartees() {
        assert_eq!(useful("To Be Filled By O.E.M."), None);
        assert_eq!(useful(" Default string\n"), None);
        assert_eq!(useful("0"), None);
        assert_eq!(useful("\0 "), None);
        assert_eq!(useful("5CG1234XYZ\n").as_deref(), Some("5CG1234XYZ"));
        assert_eq!(clean(&"é".repeat(300), 200).unwrap().chars().count(), 200);
        assert_eq!(kind_of_chassis(10), Some("workstation")); // portable
        assert_eq!(kind_of_chassis(3), Some("workstation")); // bureau
        assert_eq!(kind_of_chassis(23), Some("server")); // serveur en baie
        assert_eq!(kind_of_chassis(1), None); // autre (machine virtuelle)
    }

    #[test]
    fn nom_court_nom_complet_et_domaine() {
        let check = |host, domain, resolved, expected: (&str, Option<&str>, Option<&str>)| {
            let names = qualify(host, domain, resolved);
            assert_eq!((names.hostname.as_str(), names.fqdn.as_deref(), names.domain.as_deref()), expected);
        };
        check("PC-01", None, None, ("pc-01", None, None));
        check("PC-01", Some("(none)"), Some("pc-01"), ("pc-01", None, None));
        check("PC-01", Some("Corp.local"), None, ("pc-01", Some("pc-01.corp.local"), Some("corp.local")));
        check("pc-01", None, Some("pc-01.corp.local."), ("pc-01", Some("pc-01.corp.local"), Some("corp.local")));
        check("pc-01.site.org", Some("localdomain"), None, ("pc-01", Some("pc-01.site.org"), Some("site.org")));
    }

    #[test]
    fn mac_vide_ou_nulle_ecartee() {
        assert_eq!(mac(&[0, 0x1A, 0x2B, 0x3C, 0x4D, 0x5E]).as_deref(), Some("00:1A:2B:3C:4D:5E"));
        assert_eq!(mac(&[0; 6]), None);
        assert_eq!(mac(&[1, 2, 3, 4]), None);
    }

    #[test]
    fn le_poste_se_releve() {
        let report = collect();
        assert!(!report.hostname.is_empty());
        assert!(report.operating_system.is_some());
        assert_eq!(report.agent_version, crate::report::version());
    }
}
