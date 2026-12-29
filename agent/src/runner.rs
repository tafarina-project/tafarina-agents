use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use crate::api::{AgentApi, Failure};
use crate::config::AgentConfig;
use crate::identity::IdentityStore;
use crate::journal::Journal;
use crate::report::{EnrollRequest, Report, version};
use crate::schedule::{MAX_RETRY, Schedule};

/// Issue d'un cycle : rapport déposé, ou pas, et délai avant le suivant.
#[derive(Debug, PartialEq)]
pub struct Cycle {
    pub reported: bool,
    pub next: Duration,
}

impl Cycle {
    fn retry(next: Duration) -> Self {
        Self { reported: false, next }
    }
}

/// Un cycle de l'agent (CFG-59 à CFG-61, CFG-63) : lire la configuration, s'enrôler avec le jeton
/// s'il n'a pas encore d'identité (puis effacer le jeton du fichier), relever l'inventaire et le
/// déposer. Le journal ne contient jamais ni le jeton ni le secret.
pub struct AgentRunner {
    config_path: PathBuf,
    identities: IdentityStore,
    collect: fn() -> Report,
    schedule: Schedule,
    journal: Arc<dyn Journal>,
}

impl AgentRunner {
    pub fn new(config_path: PathBuf, identities: IdentityStore, collect: fn() -> Report, journal: Arc<dyn Journal>) -> Self {
        Self { config_path, identities, collect, schedule: Schedule::default(), journal }
    }

    pub fn run(&mut self) -> Cycle {
        // Relues à chaque cycle : une adresse ou une autorité remplacée sert sans redémarrer le service.
        let prepared = AgentConfig::load(&self.config_path).and_then(|config| Ok((AgentApi::new(&config)?, config)));
        let (api, config) = match prepared {
            Ok(prepared) => prepared,
            Err(reason) => {
                self.journal.error(&format!("Configuration : {reason}"));
                return Cycle::retry(MAX_RETRY);
            }
        };
        let report = (self.collect)();

        let identity = match self.identities.load() {
            Some(identity) => identity,
            None => {
                let Some(token) = &config.enrollment_token else {
                    self.journal.error(&format!(
                        "Ni identité d'agent ni jeton d'enrôlement : ajouter « enrollmentToken » à {}.",
                        self.config_path.display()
                    ));
                    return Cycle::retry(MAX_RETRY);
                };
                let request = EnrollRequest {
                    token,
                    hostname: &report.hostname,
                    operating_system: report.operating_system.as_deref(),
                    agent_version: version(),
                };
                match api.enroll(&request) {
                    Ok(identity) => {
                        self.keep(&config, &identity);
                        identity
                    }
                    Err(Failure::Refused) => {
                        self.journal.error("Jeton d'enrôlement refusé (expiré, révoqué ou épuisé) : en fournir un nouveau.");
                        return Cycle::retry(MAX_RETRY);
                    }
                    Err(failure) => return self.failed(failure, "Enrôlement"),
                }
            }
        };

        match api.report(&identity, &report) {
            Ok(interval_hours) => {
                let next = self.schedule.after_success(interval_hours);
                self.journal.info(&format!(
                    "Rapport déposé ({} logiciels, {} services) ; prochain dans {:.1} h.",
                    report.software.len(),
                    report.services.len(),
                    next.as_secs_f64() / 3600.0
                ));
                Cycle { reported: true, next }
            }
            Err(Failure::Refused) => {
                if let Err(e) = self.identities.delete() {
                    self.journal.error(&format!("Identité d'agent refusée, mais impossible à effacer ({e})."));
                    return Cycle::retry(MAX_RETRY);
                }
                let (follow_up, next) = match config.enrollment_token {
                    None => ("Fournir un nouveau jeton d'enrôlement.", MAX_RETRY),
                    Some(_) => ("Nouvel enrôlement avec le jeton de la configuration.", Duration::ZERO),
                };
                self.journal.error(&format!("Identité d'agent refusée (révoquée, ou réenrôlée ailleurs) : effacée. {follow_up}"));
                Cycle::retry(next)
            }
            Err(failure) => self.failed(failure, "Rapport"),
        }
    }

    /// Garde l'identité neuve, puis efface le jeton : dans cet ordre, une écriture impossible laisse
    /// de quoi s'enrôler de nouveau.
    fn keep(&self, config: &AgentConfig, identity: &crate::identity::AgentIdentity) {
        let server = &config.server;
        if let Err(e) = self.identities.save(identity) {
            self.journal
                .error(&format!("Enrôlé auprès de {server} : {identity}, mais son identité n'a pas pu être écrite ({e})."));
        } else if let Err(e) = AgentConfig::erase_token(&self.config_path) {
            self.journal
                .error(&format!("Enrôlé auprès de {server} : {identity}. Jeton d'enrôlement impossible à effacer ({e})."));
        } else {
            self.journal.info(&format!("Enrôlé auprès de {server} : {identity}. Jeton d'enrôlement effacé de la configuration."));
        }
    }

    fn failed(&mut self, failure: Failure, step: &str) -> Cycle {
        let minutes = |delay: Duration| (delay.as_secs_f64() / 60.0).round();
        let next = match failure {
            Failure::TooMany(after) => {
                let next = self.schedule.after_too_many(after);
                self.journal.warning(&format!("{step} : trop tôt selon Tafarina ; nouvel essai dans {} min.", minutes(next)));
                next
            }
            Failure::Rejected(status, message) => {
                let message = message.as_deref().unwrap_or("sans motif");
                self.journal.error(&format!("{step} refusé (HTTP {status}) : {message}"));
                self.schedule.interval()
            }
            Failure::Refused => self.schedule.after_failure(),
            Failure::Failed(reason) => {
                let next = self.schedule.after_failure();
                self.journal.warning(&format!("{step} impossible ({reason}) ; nouvel essai dans {} min.", minutes(next)));
                next
            }
        };
        Cycle::retry(next)
    }
}
