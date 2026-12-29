use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Identité d'agent rendue par l'enrôlement (CFG-59) : ne sert qu'à déposer des rapports.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentIdentity {
    pub agent_id: i64,
    pub secret: String,
}

impl AgentIdentity {
    /// Une identité complète : un numéro et un secret.
    pub fn is_valid(&self) -> bool {
        self.agent_id > 0 && !self.secret.is_empty()
    }

    /// En-tête `Authorization: Agent <id>.<secret>`.
    pub fn authorization(&self) -> String {
        format!("Agent {}.{}", self.agent_id, self.secret)
    }
}

/// Jamais le secret dans un journal (CFG-63).
impl fmt::Display for AgentIdentity {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "agent {}", self.agent_id)
    }
}

impl fmt::Debug for AgentIdentity {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

/// Garde l'identité de l'agent (CFG-63) : sous Windows, chiffrée par DPAPI à la portée de la
/// machine ; sous Linux, dans un fichier lisible du seul compte de l'agent (0600).
pub struct IdentityStore {
    path: PathBuf,
    legacy_path: Option<PathBuf>,
}

impl IdentityStore {
    /// `path`, et l'ancien emplacement par défaut (ADR-0033) si `path` est celui d'aujourd'hui.
    pub fn new(path: PathBuf) -> Self {
        let legacy_path = (path == Self::default_path()).then(Self::legacy_default_path);
        Self { path, legacy_path }
    }

    pub fn with_legacy(path: PathBuf, legacy_path: PathBuf) -> Self {
        Self { path, legacy_path: Some(legacy_path) }
    }

    pub fn default_path() -> PathBuf {
        #[cfg(windows)]
        return crate::config::program_data("Tafarina").join("identity.dat");
        #[cfg(not(windows))]
        return "/var/lib/tafarina-agent/identity.json".into();
    }

    /// Emplacement de l'identité avant le renommage (ADR-0033).
    pub fn legacy_default_path() -> PathBuf {
        #[cfg(windows)]
        return crate::config::program_data("S-Aloha").join("identity.dat");
        #[cfg(not(windows))]
        return "/var/lib/saloha-agent/identity.json".into();
    }

    /// L'identité gardée. Absente à son emplacement, elle est cherchée à l'ancien (ADR-0033) ; trouvée
    /// là, ou chiffrée sous l'ancienne entropie, elle est réécrite à l'emplacement et sous l'entropie d'aujourd'hui.
    pub fn load(&self) -> Option<AgentIdentity> {
        let (file, moved) = match &self.legacy_path {
            _ if self.path.exists() => (&self.path, false),
            Some(legacy) => (legacy, true),
            None => return None,
        };
        let (bytes, former) = platform::unprotect(fs::read(file).ok()?)?;
        let identity = serde_json::from_slice::<AgentIdentity>(&bytes).ok().filter(AgentIdentity::is_valid)?;
        if moved || former {
            // La reprise ne doit jamais empêcher l'agent de rapporter : sinon, l'ancienne identité continue de servir.
            let _ = self.save(&identity);
        }
        Some(identity)
    }

    pub fn save(&self, identity: &AgentIdentity) -> io::Result<()> {
        if let Some(folder) = self.path.parent() {
            fs::create_dir_all(folder)?;
        }
        let bytes = platform::protect(serde_json::to_vec(identity)?)?;
        let mut temp = self.path.as_os_str().to_owned();
        temp.push(".tmp");
        write_private(Path::new(&temp), &bytes)?;
        fs::rename(&temp, &self.path)
    }

    pub fn delete(&self) -> io::Result<()> {
        match fs::remove_file(&self.path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            result => result,
        }
    }
}

/// Créé d'emblée en 0600 : le secret n'est jamais lisible d'un autre compte, même un instant.
/// Sous Windows, le dossier de l'agent porte les droits et le contenu est chiffré.
fn write_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
    use std::io::Write;
    let _ = fs::remove_file(path);
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

#[cfg(not(windows))]
mod platform {
    pub fn protect(bytes: Vec<u8>) -> std::io::Result<Vec<u8>> {
        Ok(bytes)
    }

    pub fn unprotect(bytes: Vec<u8>) -> Option<(Vec<u8>, bool)> {
        Some((bytes, false))
    }
}

/// DPAPI à la portée de la machine, avec une entropie propre au produit.
#[cfg(windows)]
pub mod platform {
    use std::io;
    use std::ptr::{null, null_mut};
    use std::slice;

    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_LOCAL_MACHINE, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
    };

    const ENTROPY: &str = "Tafarina agent d'inventaire";
    /// ADR-0033 : l'identité écrite sous l'ancien nom du produit se relit, pour ne pas réenrôler chaque poste.
    const LEGACY_ENTROPY: &str = "S-Aloha agent d'inventaire";

    pub fn protect(bytes: Vec<u8>) -> io::Result<Vec<u8>> {
        dpapi(&bytes, ENTROPY, true)
    }

    /// Le contenu, et s'il était chiffré sous l'ancienne entropie.
    pub fn unprotect(bytes: Vec<u8>) -> Option<(Vec<u8>, bool)> {
        let current = dpapi(&bytes, ENTROPY, false).map(|data| (data, false));
        current.or_else(|_| dpapi(&bytes, LEGACY_ENTROPY, false).map(|data| (data, true))).ok()
    }

    pub(super) fn dpapi(data: &[u8], entropy: &str, protect: bool) -> io::Result<Vec<u8>> {
        let blob = |bytes: &[u8]| CRYPT_INTEGER_BLOB { cbData: bytes.len() as u32, pbData: bytes.as_ptr().cast_mut() };
        let (input, entropy) = (blob(data), blob(entropy.as_bytes()));
        let mut output = CRYPT_INTEGER_BLOB { cbData: 0, pbData: null_mut() };
        // SAFETY: les deux blobs d'entrée décrivent des tranches vivantes, que DPAPI ne modifie pas ; la
        // sortie, allouée par DPAPI en cas de succès, est copiée puis rendue par LocalFree.
        unsafe {
            let done = if protect {
                let flags = CRYPTPROTECT_UI_FORBIDDEN | CRYPTPROTECT_LOCAL_MACHINE;
                CryptProtectData(&input, null(), &entropy, null(), null(), flags, &mut output)
            } else {
                CryptUnprotectData(&input, null_mut(), &entropy, null(), null(), CRYPTPROTECT_UI_FORBIDDEN, &mut output)
            };
            if done == 0 {
                return Err(io::Error::last_os_error());
            }
            let result = slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
            LocalFree(output.pbData.cast());
            Ok(result)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn identity(agent_id: i64, secret: &str) -> AgentIdentity {
        AgentIdentity { agent_id, secret: secret.into() }
    }

    #[test]
    fn cfg_63_identite_en_0600_et_secret_jamais_affiche() {
        let dir = tempfile::tempdir().unwrap();
        let store = IdentityStore::new(dir.path().join("identity.json"));
        let kept = identity(3, "saa_tres-secret");
        store.save(&kept).unwrap();
        assert_eq!(store.load(), Some(kept.clone()));
        assert_eq!((kept.to_string(), format!("{kept:?}")), ("agent 3".into(), "agent 3".into()));
        #[cfg(unix)]
        assert_eq!(std::os::unix::fs::PermissionsExt::mode(&fs::metadata(&store.path).unwrap().permissions()) & 0o777, 0o600);
        #[cfg(windows)]
        assert!(!String::from_utf8_lossy(&fs::read(&store.path).unwrap()).contains("saa_"));
        fs::write(&store.path, "abîmé").unwrap();
        assert_eq!(store.load(), None);
        store.delete().unwrap();
        store.delete().unwrap();
        assert_eq!(store.load(), None);
    }

    /// Le fichier laissé par l'agent 1.4.0 et les précédents, écrit en .NET.
    #[cfg(unix)]
    #[test]
    fn cfg_63_l_identite_ecrite_par_l_agent_precedent_se_relit() {
        let dir = tempfile::tempdir().unwrap();
        let store = IdentityStore::new(dir.path().join("identity.json"));
        fs::write(&store.path, r#"{"agentId":42,"secret":"saa_abc"}"#).unwrap();
        assert_eq!(store.load(), Some(identity(42, "saa_abc")));
        store.save(&identity(42, "saa_abc")).unwrap();
        assert_eq!(fs::read_to_string(&store.path).unwrap(), r#"{"agentId":42,"secret":"saa_abc"}"#);
    }

    #[test]
    fn cfg_63_l_identite_de_l_ancien_emplacement_est_reprise_puis_reecrite() {
        let dir = tempfile::tempdir().unwrap();
        let (old, new) = (dir.path().join("ancien/identity.json"), dir.path().join("nouveau/identity.json"));
        IdentityStore::new(old.clone()).save(&identity(42, "saa_ancien")).unwrap();

        let store = IdentityStore::with_legacy(new, old.clone());
        assert_eq!(store.load(), Some(identity(42, "saa_ancien")));
        // Réécrite au nouvel emplacement : la lecture suivante ne dépend plus de l'ancien.
        fs::remove_file(old).unwrap();
        assert_eq!(store.load(), Some(identity(42, "saa_ancien")));
    }

    #[test]
    fn cfg_63_l_identite_du_nouvel_emplacement_l_emporte_et_sans_ancienne_rien_n_est_invente() {
        let dir = tempfile::tempdir().unwrap();
        let (old, new) = (dir.path().join("ancien/identity.json"), dir.path().join("nouveau/identity.json"));
        let store = IdentityStore::with_legacy(new.clone(), old.clone());
        assert_eq!(store.load(), None);

        IdentityStore::new(old.clone()).save(&identity(1, "saa_ancienne")).unwrap();
        IdentityStore::new(new.clone()).save(&identity(2, "saa_nouvelle")).unwrap();
        assert_eq!(store.load(), Some(identity(2, "saa_nouvelle")));

        // Une ancienne identité illisible ne donne pas d'identité : l'agent retombe sur l'enrôlement.
        fs::remove_file(new).unwrap();
        fs::write(old, "pas du JSON").unwrap();
        assert_eq!(store.load(), None);
    }

    #[cfg(windows)]
    #[test]
    fn cfg_63_l_identite_chiffree_sous_l_ancienne_entropie_est_reprise_puis_rechiffree() {
        let dir = tempfile::tempdir().unwrap();
        let store = IdentityStore::new(dir.path().join("identity.dat"));
        let json = br#"{"agentId":42,"secret":"saa_abc"}"#;
        fs::write(&store.path, platform::dpapi(json, "S-Aloha agent d'inventaire", true).unwrap()).unwrap();
        assert_eq!(store.load(), Some(identity(42, "saa_abc")));
        assert_eq!(platform::unprotect(fs::read(&store.path).unwrap()), Some((json.to_vec(), false)));
    }
}
