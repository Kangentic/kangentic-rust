//! `paths.ts`: where Kilo keeps its own files.

use kangentic_agent_common::Platform;
use kangentic_agent_common::shared::child_env::{Environment, variable};
use kangentic_agents_opencode_goose::opencode::open_code_data_home;
use kangentic_shared_domain::js;

/// Kilo's files, for the environment and the home folder of one moment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KiloPaths {
    /// `kiloDataDirectory()`
    pub data_directory: String,
    /// `kiloDbPath()`: `KILO_DB` can name another file, in the data folder unless it is a whole path.
    pub database: String,
    /// `kiloAuthPath()`
    pub logins: String,
}

impl KiloPaths {
    #[must_use]
    pub fn new(environment: &Environment, platform: Platform, home: &str) -> Self {
        let data_home = open_code_data_home(environment, platform, home);
        let data_directory = platform.join(&[&data_home, "kilo"]);
        let own = variable(environment, "KILO_DB", platform).map(js::trim);
        let database = match own.filter(|own| !own.is_empty() && *own != ":memory:") {
            Some(own) if platform.is_absolute(own) => own.to_owned(),
            own => platform.join(&[&data_directory, own.unwrap_or("kilo.db")]),
        };
        Self {
            database,
            logins: platform.join(&[&data_directory, "auth.json"]),
            data_directory,
        }
    }
}
