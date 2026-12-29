/// Gravité d'une ligne du journal.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Level {
    Info,
    Warning,
    Error,
}

/// Journal de l'agent : jamais le jeton ni le secret, ni le contenu d'une requête (CFG-63).
pub trait Journal: Send + Sync {
    fn write(&self, level: Level, message: &str);

    fn info(&self, message: &str) {
        self.write(Level::Info, message);
    }
    fn warning(&self, message: &str) {
        self.write(Level::Warning, message);
    }
    fn error(&self, message: &str) {
        self.write(Level::Error, message);
    }
}

/// Sortie standard : lue par une personne, ou par journald, à qui le préfixe `<n>` donne la gravité.
pub struct Console {
    systemd: bool,
}

impl Console {
    /// `systemd` pose `JOURNAL_STREAM` quand la sortie du service va à journald.
    pub fn detect() -> Self {
        Self { systemd: std::env::var_os("JOURNAL_STREAM").is_some() }
    }
}

impl Journal for Console {
    fn write(&self, level: Level, message: &str) {
        use std::io::Write;
        let prefix = match (self.systemd, level) {
            (true, Level::Info) => "<6>",
            (true, Level::Warning) => "<4>",
            (true, Level::Error) => "<3>",
            (false, Level::Info) => "info : ",
            (false, Level::Warning) => "avertissement : ",
            (false, Level::Error) => "erreur : ",
        };
        // Une sortie fermée ne doit pas arrêter l'agent.
        let _ = writeln!(std::io::stdout(), "{prefix}{message}");
    }
}

/// Journal des événements de Windows (Application, source `tafarina-agent` créée par l'installation).
#[cfg(windows)]
pub struct EventLog(windows_sys::Win32::Foundation::HANDLE);

// SAFETY: ReportEventW accepte d'être appelée de plusieurs fils avec le même descripteur.
#[cfg(windows)]
unsafe impl Send for EventLog {}
// SAFETY: idem.
#[cfg(windows)]
unsafe impl Sync for EventLog {}

#[cfg(windows)]
impl EventLog {
    pub fn open() -> Self {
        let source: Vec<u16> = "tafarina-agent\0".encode_utf16().collect();
        // SAFETY: `source` est une chaîne UTF-16 terminée par un zéro, vivante pendant l'appel.
        Self(unsafe { windows_sys::Win32::System::EventLog::RegisterEventSourceW(std::ptr::null(), source.as_ptr()) })
    }
}

#[cfg(windows)]
impl Journal for EventLog {
    fn write(&self, level: Level, message: &str) {
        use windows_sys::Win32::System::EventLog::*;
        if self.0.is_null() {
            return;
        }
        let kind = match level {
            Level::Info => EVENTLOG_INFORMATION_TYPE,
            Level::Warning => EVENTLOG_WARNING_TYPE,
            Level::Error => EVENTLOG_ERROR_TYPE,
        };
        let text: Vec<u16> = message.replace('\0', " ").encode_utf16().chain([0]).collect();
        let strings = [text.as_ptr()];
        // SAFETY: le descripteur est ouvert ; `strings` porte une chaîne UTF-16 terminée par un zéro, vivante pendant l'appel.
        unsafe { ReportEventW(self.0, kind, 0, 0, std::ptr::null_mut(), 1, 0, strings.as_ptr(), std::ptr::null()) };
    }
}
