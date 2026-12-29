use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value};
use url::Url;

/// Configuration de l'agent (CFG-63), écrite à l'installation : adresse de Tafarina (HTTPS
/// seulement), jeton d'enrôlement (effacé du fichier dès l'enrôlement réussi) et, au besoin,
/// l'autorité de certification de l'organisation.
#[derive(Clone, PartialEq)]
pub struct AgentConfig {
    pub server: Url,
    pub enrollment_token: Option<String>,
    pub ca_file: Option<PathBuf>,
}

/// Dossier des données communes de Windows.
#[cfg(windows)]
pub(crate) fn program_data(product: &str) -> PathBuf {
    let root = std::env::var_os("ProgramData").unwrap_or_else(|| r"C:\ProgramData".into());
    PathBuf::from(root).join(product).join("Agent")
}

impl AgentConfig {
    /// Emplacement par défaut ; `TAFARINA_AGENT_CONFIG` ou `--config` le remplacent.
    pub fn default_path() -> PathBuf {
        #[cfg(windows)]
        return program_data("Tafarina").join("agent.json");
        #[cfg(not(windows))]
        return "/etc/tafarina-agent/agent.json".into();
    }

    /// Emplacement de la configuration avant le renommage (ADR-0033).
    pub fn legacy_default_path() -> PathBuf {
        #[cfg(windows)]
        return program_data("S-Aloha").join("agent.json");
        #[cfg(not(windows))]
        return "/etc/saloha-agent/agent.json".into();
    }

    /// Lit et valide le fichier ; une adresse `http://` est refusée.
    pub fn load(path: &Path) -> Result<Self, String> {
        if !path.exists() {
            return Err(format!("Configuration absente : {}.", path.display()));
        }
        let json = read_json(path)?;
        let text = |key: &str| match json.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::String(value)) => Ok(Some(value.as_str())),
            Some(_) => Err(format!("Configuration illisible (« {key} » n'est pas un texte) : {}.", path.display())),
        };
        Self::parse(text("server")?, text("enrollmentToken")?, text("caFile")?)
    }

    pub fn parse(server: Option<&str>, token: Option<&str>, ca_file: Option<&str>) -> Result<Self, String> {
        let present = |value: Option<&str>| value.map(str::trim).filter(|v| !v.is_empty()).map(str::to_owned);
        let server = present(server).ok_or("Adresse de Tafarina absente (« server »).")?;
        let mut url = Url::parse(&server).map_err(|_| format!("Adresse de Tafarina invalide : {server}."))?;
        if url.scheme() != "https" {
            return Err("L'agent ne parle qu'en HTTPS : une adresse http:// est refusée.".into());
        }
        // Seuls l'hôte, le port et le chemin comptent : ni compte, ni requête, ni fragment.
        let _ = url.set_username("");
        let _ = url.set_password(None);
        url.set_query(None);
        url.set_fragment(None);
        let path = format!("{}/", url.path().trim_end_matches('/'));
        url.set_path(&path);
        Ok(Self { server: url, enrollment_token: present(token), ca_file: present(ca_file).map(PathBuf::from) })
    }

    /// Retire le jeton d'enrôlement du fichier, sans toucher au reste (CFG-63).
    pub fn erase_token(path: &Path) -> Result<(), String> {
        let mut json = read_json(path)?;
        if json.shift_remove("enrollmentToken").is_none() {
            return Ok(());
        }
        let text = serde_json::to_string_pretty(&Value::Object(json)).map_err(|e| e.to_string())?;
        let mut temp = path.as_os_str().to_owned();
        temp.push(".tmp");
        let written = || {
            fs::write(&temp, text)?;
            #[cfg(unix)]
            fs::set_permissions(&temp, fs::metadata(path)?.permissions())?;
            fs::rename(&temp, path)
        };
        written().map_err(|e: std::io::Error| format!("{} : {e}", path.display()))
    }
}

fn read_json(path: &Path) -> Result<Map<String, Value>, String> {
    let bytes = fs::read(path).map_err(|e| format!("Configuration illisible : {} ({e}).", path.display()))?;
    decode(&bytes)
        .and_then(|text| serde_json::from_str(&text).ok())
        .ok_or_else(|| format!("Configuration illisible (JSON attendu) : {}.", path.display()))
}

/// Texte d'un fichier écrit par les outils de Windows : PowerShell 5 et le Bloc-notes le font
/// précéder d'une marque d'ordre des octets, en UTF-8 ou en UTF-16.
fn decode(bytes: &[u8]) -> Option<String> {
    let utf16 = |rest: &[u8], unit: fn([u8; 2]) -> u16| {
        let units: Vec<u16> = rest.as_chunks().0.iter().map(|pair| unit(*pair)).collect();
        String::from_utf16(&units).ok()
    };
    match bytes {
        [0xEF, 0xBB, 0xBF, rest @ ..] => String::from_utf8(rest.to_vec()).ok(),
        [0xFF, 0xFE, rest @ ..] => utf16(rest, u16::from_le_bytes),
        [0xFE, 0xFF, rest @ ..] => utf16(rest, u16::from_be_bytes),
        _ => String::from_utf8(bytes.to_vec()).ok(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn refusal(server: &str) -> String {
        AgentConfig::parse(Some(server), Some("sae_x"), None).err().expect("adresse refusée")
    }

    #[test]
    fn cfg_63_https_seulement() {
        let config =
            AgentConfig::parse(Some(" https://tafarina.exemple.org/s-aloha "), Some(" sae_jeton "), Some("")).ok().unwrap();
        assert_eq!(config.server.as_str(), "https://tafarina.exemple.org/s-aloha/");
        assert_eq!(config.enrollment_token.as_deref(), Some("sae_jeton"));
        assert_eq!(config.ca_file, None);
        let server = |text| AgentConfig::parse(Some(text), None, None).ok().unwrap().server.to_string();
        assert_eq!(server("https://tafarina.exemple.org"), "https://tafarina.exemple.org/");
        assert_eq!(server("https://compte:secret@tafarina.exemple.org:8443/?a=b#c"), "https://tafarina.exemple.org:8443/");

        assert!(refusal("http://tafarina.exemple.org").contains("HTTPS"));
        assert!(refusal("ftp://tafarina.exemple.org").contains("HTTPS"));
        assert!(refusal("").contains("absente"));
        assert!(refusal("tafarina.exemple.org").contains("invalide"));
    }

    #[test]
    fn cfg_63_le_jeton_est_efface_du_fichier_et_le_reste_garde() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("agent.json");
        fs::write(
            &path,
            r#"{ "server": "https://tafarina.exemple.org", "enrollmentToken": "sae_secret", "caFile": "/etc/tafarina-agent/ca.pem", "autre": 1 }"#,
        )
        .unwrap();
        #[cfg(unix)]
        fs::set_permissions(&path, std::os::unix::fs::PermissionsExt::from_mode(0o600)).unwrap();

        AgentConfig::erase_token(&path).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(!text.contains("enrollmentToken") && !text.contains("sae_secret"));
        let json: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(json["server"], "https://tafarina.exemple.org");
        assert_eq!(json["caFile"], "/etc/tafarina-agent/ca.pem");
        assert_eq!(json["autre"], 1);
        #[cfg(unix)]
        assert_eq!(std::os::unix::fs::PermissionsExt::mode(&fs::metadata(&path).unwrap().permissions()) & 0o777, 0o600);

        assert!(AgentConfig::load(&path).ok().unwrap().enrollment_token.is_none());
        AgentConfig::erase_token(&path).unwrap(); // déjà effacé : rien ne change
        assert_eq!(fs::read_to_string(&path).unwrap(), text);
    }

    #[test]
    fn cfg_63_configuration_absente_ou_illisible() {
        let error = |path: &Path| AgentConfig::load(path).err().unwrap();
        assert!(error(Path::new("/nulle/part/agent.json")).contains("absente"));
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("agent.json");
        for text in ["pas du JSON", "[]", "", r#"{ "server": 3 }"#] {
            fs::write(&path, text).unwrap();
            assert!(error(&path).contains("illisible"), "{text}");
        }
    }

    #[test]
    fn cfg_63_configuration_ecrite_par_powershell_avec_marque_d_ordre_des_octets() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("agent.json");
        let text = "{ \"server\": \"https://tafarina.exemple.org\", \"enrollmentToken\": \"sae_é\" }";
        let utf8 = [&[0xEF, 0xBB, 0xBF], text.as_bytes()].concat();
        let little: Vec<u8> = [0xFF, 0xFE].into_iter().chain(text.encode_utf16().flat_map(u16::to_le_bytes)).collect();
        let big: Vec<u8> = [0xFE, 0xFF].into_iter().chain(text.encode_utf16().flat_map(u16::to_be_bytes)).collect();
        for bytes in [utf8, little, big] {
            fs::write(&path, bytes).unwrap();
            assert_eq!(AgentConfig::load(&path).ok().unwrap().enrollment_token.as_deref(), Some("sae_é"));
            AgentConfig::erase_token(&path).unwrap();
            assert!(AgentConfig::load(&path).ok().unwrap().enrollment_token.is_none());
        }
    }
}
