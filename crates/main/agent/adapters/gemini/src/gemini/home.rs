//! `gemini-home.ts`, and the folders of `session-history-parser.ts` under it.

use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::cli_target::{CliPlace, host_path_for_target};
use kangentic_agent_common::shared::child_env::variable;
use kangentic_shared_domain::js;

use crate::Machine;

const HOME_VARIABLE: &str = "GEMINI_CLI_HOME";

/// `geminiHomeDir(place)`: the folder Gemini keeps its files in, as this computer reaches it.
#[must_use]
pub fn gemini_home_directory(machine: &Machine, place: Option<&CliPlace>) -> String {
    let platform = machine.platform;
    let parent = match place {
        Some(CliPlace::Ssh(place)) => place.local_home.clone(),
        Some(CliPlace::Wsl(distro)) => {
            let set = distro
                .facts
                .env
                .get(HOME_VARIABLE)
                .map(|home| js::trim(home));
            match set.filter(|home| home.starts_with('/')) {
                Some(home) => host_path_for_target(home, place, platform),
                None => distro.facts.home_unc.clone(),
            }
        }
        None => {
            let environment = (machine.environment)();
            let set = variable(&environment, HOME_VARIABLE, platform).map(js::trim);
            match set.filter(|home| platform.is_absolute(home)) {
                Some(home) => home.to_owned(),
                None => machine.home.clone(),
            }
        }
    };
    platform.join(&[&parent, ".gemini"])
}

/// `computeGeminiProjectDirName(cwd)`: how Gemini names a project's folder. A second project of the same name gets
/// another one, which only its registry tells.
#[must_use]
pub fn gemini_project_directory_name(cwd: &str, platform: Platform) -> String {
    platform.basename(&platform.normalize(cwd)).to_lowercase()
}

/// `geminiChatsDir(cwd, place)`
#[must_use]
pub fn gemini_chats_directory(machine: &Machine, cwd: &str, place: Option<&CliPlace>) -> String {
    let platform = machine.platform;
    let home = gemini_home_directory(machine, place);
    let project = gemini_project_directory_name(cwd, platform);
    platform.join(&[&home, "tmp", &project, "chats"])
}
