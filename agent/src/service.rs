//! Service de l'agent (service Windows sous `LocalService`, unité systemd sous un compte système
//! dédié) : un cycle au démarrage, puis au rythme du calendrier (CFG-61).

use std::path::PathBuf;
use std::sync::Arc;

use crate::identity::IdentityStore;
use crate::inventory;
use crate::journal::Journal;
use crate::report::version;
use crate::runner::AgentRunner;
use crate::schedule::Deadline;

#[derive(Clone)]
pub struct AgentPaths {
    pub config: PathBuf,
    pub identity: PathBuf,
}

impl AgentPaths {
    pub fn runner(&self, journal: Arc<dyn Journal>) -> AgentRunner {
        AgentRunner::new(self.config.clone(), IdentityStore::new(self.identity.clone()), inventory::collect, journal)
    }
}

/// Les cycles, sans fin : le gestionnaire de services arrête le processus. Identité et configuration
/// s'écrivent à côté puis se renomment : un arrêt au milieu d'un cycle ne les abîme pas.
fn work(paths: &AgentPaths, journal: Arc<dyn Journal>) -> ! {
    journal.info(&format!("Agent d'inventaire Tafarina {} : configuration {}.", version(), paths.config.display()));
    let mut runner = paths.runner(journal);
    loop {
        let deadline = Deadline::after(runner.run().next);
        while let Some(wait) = deadline.next_wait() {
            std::thread::sleep(wait);
        }
    }
}

#[cfg(not(windows))]
pub fn run(paths: AgentPaths) -> ! {
    #[cfg(target_os = "linux")]
    notify_ready();
    work(&paths, Arc::new(crate::journal::Console::detect()))
}

/// Dit à systemd que le service est démarré (unité `Type=notify`).
#[cfg(target_os = "linux")]
fn notify_ready() {
    use std::os::linux::net::SocketAddrExt;
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::net::{SocketAddr, UnixDatagram};
    let Some(path) = std::env::var_os("NOTIFY_SOCKET") else { return };
    let address = match path.as_bytes() {
        [b'@', name @ ..] => SocketAddr::from_abstract_name(name),
        _ => SocketAddr::from_pathname(&path),
    };
    if let (Ok(address), Ok(socket)) = (address, UnixDatagram::unbound()) {
        let _ = socket.send_to_addr(b"READY=1", &address);
    }
}

#[cfg(windows)]
pub use windows::run;

#[cfg(windows)]
mod windows {
    use std::ffi::OsString;
    use std::sync::{Arc, OnceLock, mpsc};
    use std::time::Duration;

    use windows_service::service::{
        ServiceControl, ServiceControlAccept, ServiceExitCode, ServiceState, ServiceStatus, ServiceType,
    };
    use windows_service::service_control_handler::{self, ServiceControlHandlerResult};
    use windows_service::{define_windows_service, service_dispatcher};

    use super::{AgentPaths, work};
    use crate::journal::{Console, EventLog, Journal};

    const NAME: &str = "TafarinaAgent";
    static PATHS: OnceLock<AgentPaths> = OnceLock::new();

    define_windows_service!(ffi_service_main, service_main);

    /// Service Windows ; lancé à la main, l'agent tourne dans la console.
    pub fn run(paths: AgentPaths) {
        let paths = PATHS.get_or_init(|| paths);
        if service_dispatcher::start(NAME, ffi_service_main).is_err() {
            work(paths, Arc::new(Console::detect()));
        }
    }

    fn service_main(_: Vec<OsString>) {
        let journal: Arc<dyn Journal> = Arc::new(EventLog::open());
        if let Err(e) = serve(journal.clone()) {
            journal.error(&format!("Service interrompu : {e}"));
            // Sans avoir dit « arrêté », le service est relancé par le gestionnaire (reprise sur échec).
            std::process::exit(1);
        }
    }

    fn serve(journal: Arc<dyn Journal>) -> windows_service::Result<()> {
        let (stop, stopped) = mpsc::channel();
        let handle = service_control_handler::register(NAME, move |control| match control {
            ServiceControl::Stop | ServiceControl::Shutdown => {
                let _ = stop.send(());
                ServiceControlHandlerResult::NoError
            }
            ServiceControl::Interrogate => ServiceControlHandlerResult::NoError,
            _ => ServiceControlHandlerResult::NotImplemented,
        })?;
        let status = |current_state, controls_accepted| ServiceStatus {
            service_type: ServiceType::OWN_PROCESS,
            current_state,
            controls_accepted,
            exit_code: ServiceExitCode::Win32(0),
            checkpoint: 0,
            wait_hint: Duration::ZERO,
            process_id: None,
        };
        handle.set_service_status(status(ServiceState::Running, ServiceControlAccept::STOP | ServiceControlAccept::SHUTDOWN))?;
        if let Some(paths) = PATHS.get() {
            std::thread::spawn(move || work(paths, journal));
        }
        let _ = stopped.recv();
        handle.set_service_status(status(ServiceState::Stopped, ServiceControlAccept::empty()))
    }
}
