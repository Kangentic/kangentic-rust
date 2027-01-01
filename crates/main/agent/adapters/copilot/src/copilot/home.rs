//! Copilot's own folder.

use kangentic_agent_common::agent::cli::cli_target::{CliPlace, host_path_for_target};
use kangentic_shared_domain::js;

use crate::Machine;

const FOLDER: &str = ".copilot";
const HOME_VARIABLE: &str = "COPILOT_HOME";

/// `copilotHomeDir(place)`
#[must_use]
pub fn copilot_home_directory(machine: &Machine, place: Option<&CliPlace>) -> String {
    let platform = machine.platform;
    match place {
        Some(CliPlace::Ssh(host)) => platform.join(&[&host.local_home, FOLDER]),
        Some(CliPlace::Wsl(distro)) => {
            let set = distro
                .facts
                .env
                .get(HOME_VARIABLE)
                .map(|folder| js::trim(folder));
            match set.filter(|folder| folder.starts_with('/')) {
                Some(folder) => host_path_for_target(folder, place, platform),
                None => platform.join(&[&distro.facts.home_unc, FOLDER]),
            }
        }
        None => {
            let set = machine.variable(HOME_VARIABLE);
            set.filter(|folder| platform.is_absolute(folder))
                .unwrap_or_else(|| platform.join(&[&machine.home, FOLDER]))
        }
    }
}
