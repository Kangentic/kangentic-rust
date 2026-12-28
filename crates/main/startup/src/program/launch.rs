//! How the app was started.

use jiff::Timestamp;
use kangentic_agent_common::Platform;
use kangentic_config::config::Values;

use crate::relaunch::dev_restart_file_from;
use crate::start::{BACKGROUND_LAUNCH_ARG, DeveloperFlagKey, default_developer_flag};

/// What the arguments of the program say.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LaunchArguments {
    /// `--cwd=`: the folder to open. An empty one is still given.
    pub folder: Option<String>,
    /// `--user-data-dir=`: where the browser engine keeps its data. The app's own data is not there.
    pub browser_data_folder: Option<String>,
    /// `--ephemeral`: a preview, whose project goes with it.
    pub is_ephemeral: bool,
    /// The window opens behind the others. Read in a build for developers only.
    pub in_background: bool,
    /// Read in a build for developers only.
    pub dev_restart_file: Option<String>,
}

impl LaunchArguments {
    /// The first of two equal arguments counts.
    #[must_use]
    pub fn parse(arguments: &[String]) -> Self {
        let value_of = |name: &str| {
            let mut values = arguments
                .iter()
                .filter_map(|argument| argument.strip_prefix(name));
            values.next().map(str::to_owned)
        };
        let has = |name: &str| arguments.iter().any(|argument| argument == name);
        Self {
            folder: value_of("--cwd="),
            browser_data_folder: value_of("--user-data-dir="),
            is_ephemeral: has("--ephemeral"),
            in_background: has(BACKGROUND_LAUNCH_ARG),
            dev_restart_file: dev_restart_file_from(arguments.iter().map(String::as_str))
                .map(str::to_owned),
        }
    }

    /// The folder, unless it is empty.
    #[must_use]
    pub fn named_folder(&self) -> Option<&str> {
        self.folder.as_deref().filter(|folder| !folder.is_empty())
    }
}

/// What does not change while the app runs.
#[derive(Debug, Clone)]
#[expect(clippy::struct_excessive_bools, reason = "each is a fact of its own")]
pub struct ProgramFacts {
    pub platform: Platform,
    /// `process.arch`, such as `x64`.
    pub arch: String,
    pub version: String,
    pub is_packaged: bool,
    /// `__KANGENTIC_DEV__`: a build for developers.
    pub is_dev: bool,
    /// `NODE_ENV` is `test`.
    pub is_test: bool,
    pub launch: LaunchArguments,
    /// Before the app wrote anything.
    pub settings_file_existed: bool,
    pub global_database_existed: bool,
    pub started_at: Timestamp,
}

impl ProgramFacts {
    /// A preview of a build for developers.
    #[must_use]
    pub const fn is_preview(&self) -> bool {
        self.is_dev && self.launch.is_ephemeral
    }

    /// `safeReadDeveloperFlag(key)`: a switch under `developer` in the settings.
    #[must_use]
    pub fn developer_flag(&self, settings: &Values, key: DeveloperFlagKey) -> bool {
        match settings
            .get("developer")
            .and_then(|flags| flags.get(key.as_str()))
        {
            Some(stored) => stored == true,
            None => default_developer_flag(key, self.is_dev, self.launch.is_ephemeral),
        }
    }
}
