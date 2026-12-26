//! Which programs the core may start, decided once. In the test container it may start any, and sees the home folder and
//! the variables there. Everywhere else it is Git alone (`programs.rs`), and the agents see an empty computer.

use std::io;
use std::path::Path;
use std::sync::Arc;

use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli_target::ReadEnvironment;
use kangentic_agent_common::agent::which::{ProgramLookup, look_up_on_path};
use kangentic_agent_common::files::SystemFiles;
use kangentic_agent_common::process::SystemProcesses;
use kangentic_agent_common::shared::child_env::{Environment, process_environment};
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_run_guard::{RunGuard, TestBox};

use super::agents::home_folder;
use super::app_program::facts;
use super::developer::Developer;
use super::elsewhere::Elsewhere;
use super::programs::OnlyGit;

/// See the module. A copy is the same one.
#[derive(Clone)]
pub struct Starting {
    /// There only in the test container.
    pub in_box: Option<TestBox>,
    /// Starts what the core lets start, for every part that asks.
    pub off_main: Arc<OffMain>,
    /// Starts the user's login shell, and nothing else.
    pub login_shell: Option<Arc<OffMain>>,
    pub look_up: ProgramLookup,
    /// The core's own folder for short-lived files.
    pub temp_directory: String,
    /// What the agents see of this computer.
    pub agents: SeenByAgents,
}

#[derive(Clone)]
pub struct SeenByAgents {
    pub home: String,
    pub environment: ReadEnvironment,
    pub look_up: ProgramLookup,
}

impl Starting {
    pub fn new(guard: &RunGuard, data_folder: &Path) -> io::Result<Self> {
        let platform = Platform::current();
        // A folder of the core's own, because Git is let at no other file outside the test projects.
        let texts = data_folder.join("temp");
        std::fs::create_dir_all(&texts)?;
        let temp_directory = texts.display().to_string();
        let in_box = TestBox::here().ok();
        if in_box.is_some() {
            let environment: ReadEnvironment = Arc::new(process_environment);
            let look_up = look_up_on_path(Arc::new(SystemFiles), Arc::clone(&environment), platform);
            let home = std::env::home_dir().ok_or_else(|| io::Error::other("there is no home folder"))?;
            return Ok(Self {
                in_box,
                off_main: Arc::new(OffMain::new(
                    Developer::times_starts(Arc::new(SystemProcesses)),
                    platform,
                    None,
                )),
                login_shell: Some(Arc::new(OffMain::new(
                    Developer::times_starts(Arc::new(SystemProcesses)),
                    platform,
                    None,
                ))),
                look_up: Arc::clone(&look_up),
                temp_directory,
                agents: SeenByAgents {
                    home: home.display().to_string(),
                    environment,
                    look_up,
                },
            });
        }
        let facts = facts();
        let previewed = facts.launch.named_folder().filter(|_| facts.is_preview());
        let processes = Developer::times_starts(Arc::new(SystemProcesses));
        let programs = OnlyGit::new(guard.clone(), texts, processes);
        let programs = Arc::new(programs.previews(previewed.map(str::to_owned)));
        let look_up = only_git(&programs);
        let home = home_folder(data_folder);
        std::fs::create_dir_all(&home)?;
        Ok(Self {
            in_box,
            off_main: Arc::new(OffMain::new(Arc::new(Elsewhere(programs)), platform, None)),
            login_shell: None,
            look_up,
            temp_directory,
            agents: SeenByAgents {
                home,
                environment: Arc::new(Environment::default),
                look_up: Arc::new(|_| Box::pin(async { Vec::new() })),
            },
        })
    }
}

/// Finds Git and nothing else. So `gh` and `az` count as not installed, and nobody tries to start them.
fn only_git(programs: &OnlyGit) -> ProgramLookup {
    let git = programs.git().map(|git| git.display().to_string());
    Arc::new(move |name| {
        let found: Vec<String> = git.clone().filter(|_| name == "git").into_iter().collect();
        Box::pin(async move { found })
    })
}
