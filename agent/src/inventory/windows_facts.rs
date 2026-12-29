//! Correspondances Windows sans appel au système (testables partout).

use super::clean;

/// Nom du système : `ProductName` du registre, qui dit encore « Windows 10 » sur un Windows 11
/// (build 22000 et suivants).
pub fn os_name(product_name: &str, build: Option<&str>) -> Option<String> {
    let name = clean(product_name, 150)?;
    let recent = build.and_then(|b| b.trim().parse::<u32>().ok()).is_some_and(|b| b >= 22000);
    Some(match name.strip_prefix("Windows 10") {
        Some(edition) if recent => format!("Windows 11{edition}"),
        _ => name,
    })
}

/// `ProductType` : WinNT → poste de travail ; ServerNT, LanmanNT → serveur.
pub fn kind_of_product(product_type: &str) -> Option<&'static str> {
    match product_type.trim().to_ascii_lowercase().as_str() {
        "winnt" => Some("workstation"),
        "servernt" | "lanmannt" => Some("server"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_nom_du_systeme_et_type() {
        assert_eq!(os_name("Windows 10 Pro", Some("26100")).as_deref(), Some("Windows 11 Pro"));
        assert_eq!(os_name("Windows 10 Enterprise", Some("19045")).as_deref(), Some("Windows 10 Enterprise"));
        assert_eq!(os_name("Windows Server 2022 Standard", Some("20348")).as_deref(), Some("Windows Server 2022 Standard"));
        assert_eq!(os_name("Windows 10 Pro", None).as_deref(), Some("Windows 10 Pro"));
        assert_eq!(kind_of_product("WinNT"), Some("workstation"));
        assert_eq!(kind_of_product("ServerNT"), Some("server"));
        assert_eq!(kind_of_product("LanmanNT"), Some("server"));
        assert_eq!(kind_of_product(""), None);
    }
}
