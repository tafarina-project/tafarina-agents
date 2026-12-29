//! Agent d'inventaire de Tafarina (CFG-63, ADR-0034).
//!
//! ```text
//! tafarina-agent [run]      service : un rapport au démarrage, puis à l'intervalle du périmètre
//! tafarina-agent once       un cycle (enrôlement au besoin, un rapport), pour vérifier l'installation
//! tafarina-agent inventory  affiche le rapport qui serait envoyé, sans rien envoyer
//! tafarina-agent version
//! ```
//!
//! Options : `--config <fichier>` (sinon `TAFARINA_AGENT_CONFIG`, sinon l'emplacement par défaut),
//! `--identity <fichier>` (sinon `TAFARINA_AGENT_IDENTITY`).

use std::ffi::OsString;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use tafarina_agent::config::AgentConfig;
use tafarina_agent::identity::IdentityStore;
use tafarina_agent::journal::Console;
use tafarina_agent::service::AgentPaths;
use tafarina_agent::{inventory, report, service};

fn main() -> ExitCode {
    let (mut command, mut config, mut identity) = (None, None, None);
    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--config") => config = args.next(),
            Some("--identity") => identity = args.next(),
            Some(option) if option.starts_with("--") => {}
            _ => command = command.or(Some(arg)),
        }
    }
    let command = command.map_or("run".into(), |c| c.to_string_lossy().into_owned());
    let paths = || paths(config, identity);

    match command.as_str() {
        "version" => println!("{}", report::version()),
        "inventory" => match serde_json::to_string_pretty(&inventory::collect()) {
            Ok(json) => println!("{json}"),
            Err(e) => {
                eprintln!("Rapport impossible à écrire : {e}");
                return ExitCode::FAILURE;
            }
        },
        "once" => {
            let mut runner = paths().runner(Arc::new(Console::detect()));
            let mut cycle = runner.run();
            if !cycle.reported && cycle.next == Duration::ZERO {
                cycle = runner.run();
            }
            if !cycle.reported {
                return ExitCode::FAILURE;
            }
        }
        "run" => service::run(paths()),
        _ => {
            eprintln!("Commande inconnue : {command}. Attendu : run, once, inventory ou version.");
            return ExitCode::from(2);
        }
    }
    ExitCode::SUCCESS
}

fn paths(config: Option<OsString>, identity: Option<OsString>) -> AgentPaths {
    // ADR-0033 : l'ancienne variable (SALOHA_AGENT_…) reste lue quand la nouvelle est absente.
    let choose = |option: Option<OsString>, variable: &str, legacy: &str| {
        let environment = |name| std::env::var_os(name).filter(|value| !value.is_empty());
        option.or_else(|| environment(variable)).or_else(|| environment(legacy)).map(PathBuf::from)
    };
    let mut config = choose(config, "TAFARINA_AGENT_CONFIG", "SALOHA_AGENT_CONFIG").unwrap_or_else(AgentConfig::default_path);
    // Un agent mis à jour sans son installateur garde sa configuration à l'ancien emplacement (ADR-0033).
    let legacy = AgentConfig::legacy_default_path();
    if config == AgentConfig::default_path() && !config.exists() && legacy.exists() {
        config = legacy;
    }
    let identity =
        choose(identity, "TAFARINA_AGENT_IDENTITY", "SALOHA_AGENT_IDENTITY").unwrap_or_else(IdentityStore::default_path);
    AgentPaths { config, identity }
}
