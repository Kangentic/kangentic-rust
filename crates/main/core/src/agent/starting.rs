//! Which programs the core may start, decided once. In the test container it may start any, and sees the home folder and
//! the variables there. In a preview it is what `kangentic-agent-preview-limits` lets through. Everywhere else it is Git alone
//! (`OnlyGit`), and the agents see an empty computer.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use kangentic_agent_claude::claude::launch::cheap_start;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::cli_target::ReadEnvironment;
use kangentic_agent_common::agent::cli::which::{ProgramLookup, look_up_on_path};
use kangentic_agent_common::elsewhere::Elsewhere;
use kangentic_agent_common::files::SystemFiles;
use kangentic_agent_common::process::{Processes, SystemProcesses};
use kangentic_agent_common::shared::child_env::{Environment, process_environment};
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_run_guard::RunGuard;

use super::agents::home_folder;
use super::may_start::MayStart;
use crate::developer::Developer;
use crate::paths::plain;
use crate::startup::app_program::previewed_worktree;
use kangentic_agent_preview_limits::agents::{PreviewAgents, mock_agent};
use kangentic_agent_preview_limits::programs::PreviewPrograms;
use kangentic_git_worktrees::git::only_git::OnlyGit;

/// See the module. A copy is the same one.
#[derive(Clone)]
pub struct Starting {
    /// There only where agents and terminals start.
    pub may_start: Option<MayStart>,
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
    /// The folder below which they may be trusted. `None` leaves the agent's own file to them whole.
    pub trusted_only_below: Option<String>,
}

impl SeenByAgents {
    /// An empty computer.
    fn nothing(home: String) -> Self {
        Self {
            home,
            environment: Arc::new(Environment::default),
            look_up: Arc::new(|_| Box::pin(async { Vec::new() })),
            trusted_only_below: None,
        }
    }

    /// What there is in a preview. The mock agent is named in the settings, so nobody looks for it.
    fn in_preview(guard: &RunGuard, agents: PreviewAgents, home: String) -> io::Result<Self> {
        if agents == PreviewAgents::Mock {
            let own = home.clone();
            return Ok(Self {
                environment: Arc::new(move || at_home(process_environment(), &own)),
                ..Self::nothing(home)
            });
        }
        let environment: ReadEnvironment = Arc::new(process_environment);
        let on_path = look_up_on_path(
            Arc::new(SystemFiles),
            Arc::clone(&environment),
            Platform::current(),
        );
        Ok(Self {
            home: user_home()?,
            environment,
            look_up: Arc::new(move |name| {
                if name == cheap_start::PROGRAM {
                    on_path(name)
                } else {
                    Box::pin(async { Vec::new() })
                }
            }),
            trusted_only_below: Some(plain(guard.data_dir()).display().to_string()),
        })
    }
}

/// The user's folders, all in this one.
fn at_home(mut environment: Environment, home: &str) -> Environment {
    let of_user = [
        "HOME",
        "USERPROFILE",
        "HOMEDRIVE",
        "HOMEPATH",
        "APPDATA",
        "LOCALAPPDATA",
    ];
    environment.retain(|name, _| !of_user.iter().any(|known| known.eq_ignore_ascii_case(name)));
    let app_data = Path::new(home).join("AppData");
    for (name, folder) in [
        ("HOME", PathBuf::from(home)),
        ("USERPROFILE", PathBuf::from(home)),
        ("APPDATA", app_data.join("Roaming")),
        ("LOCALAPPDATA", app_data.join("Local")),
    ] {
        environment.insert(name.to_owned(), folder.display().to_string());
    }
    environment
}

/// `os.homedir()`
pub fn user_home() -> io::Result<String> {
    let home = std::env::home_dir().ok_or_else(|| io::Error::other("there is no home folder"))?;
    Ok(home.display().to_string())
}

/// What the process with the terminals starts programs with in a preview, where the core has them all started by it.
pub fn programs_of_host(
    guard: &RunGuard,
    agents: PreviewAgents,
    data_folder: &Path,
    previewed: Option<String>,
) -> Arc<dyn Processes> {
    let git = OnlyGit::new(
        guard.clone(),
        texts_of(data_folder),
        Arc::new(SystemProcesses),
    );
    in_job(
        git.previews(previewed),
        agents,
        guard,
        Arc::new(SystemProcesses),
    )
}

fn in_job(
    git: OnlyGit,
    agents: PreviewAgents,
    guard: &RunGuard,
    start: Arc<dyn Processes>,
) -> Arc<dyn Processes> {
    Arc::new(PreviewPrograms {
        git: git.may_be_ended(),
        agents,
        mock: mock_agent(guard.data_dir()),
        start,
    })
}

/// A folder of the core's own, because Git is let at no other file outside the test projects.
fn texts_of(data_folder: &Path) -> PathBuf {
    data_folder.join("temp")
}

impl Starting {
    /// Whether SSH hosts and phones are reached. A preview reaches neither.
    pub fn reaches_others(&self) -> bool {
        self.may_start.and_then(MayStart::in_test_box).is_some()
    }

    pub fn new(guard: &RunGuard, data_folder: &Path) -> io::Result<Self> {
        let platform = Platform::current();
        let texts = texts_of(data_folder);
        std::fs::create_dir_all(&texts)?;
        let temp_directory = texts.display().to_string();
        let may_start = MayStart::of_core(guard);
        if let Some(MayStart::InTestBox(_)) = may_start {
            let environment: ReadEnvironment = Arc::new(process_environment);
            let look_up =
                look_up_on_path(Arc::new(SystemFiles), Arc::clone(&environment), platform);
            return Ok(Self {
                may_start,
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
                    home: user_home()?,
                    environment,
                    look_up,
                    trusted_only_below: None,
                },
            });
        }
        let processes = Developer::times_starts(Arc::new(SystemProcesses));
        let git = OnlyGit::new(guard.clone(), texts, Arc::clone(&processes));
        let git = git.previews(previewed_worktree());
        let look_up = only_git(&git);
        let home = home_folder(data_folder);
        std::fs::create_dir_all(&home)?;
        let (programs, agents) = match may_start {
            Some(MayStart::InPreview(_, agents)) => (
                in_job(git, agents, guard, processes),
                SeenByAgents::in_preview(guard, agents, home)?,
            ),
            _ => (
                Arc::new(git) as Arc<dyn Processes>,
                SeenByAgents::nothing(home),
            ),
        };
        Ok(Self {
            may_start,
            off_main: Arc::new(OffMain::new(Arc::new(Elsewhere(programs)), platform, None)),
            login_shell: None,
            look_up,
            temp_directory,
            agents,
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

#[cfg(test)]
mod tests {
    use kangentic_agent_common::process::{ChildEvent, SpawnOptions};

    use super::*;

    /// Every Claude of the user has the same `.claude.json` open.
    // runs-here: It asks for two programs that are answered without a look at the path, and starts none.
    #[tokio::test]
    async fn a_real_agent_is_trusted_below_the_data_of_the_preview_only() {
        let folder = tempfile::tempdir().unwrap();
        let guard = RunGuard::new(&folder.path().join("data")).unwrap();
        let see = |agents| SeenByAgents::in_preview(&guard, agents, "own".to_owned()).unwrap();
        let real = see(PreviewAgents::Real);
        let data = plain(guard.data_dir()).display().to_string();
        assert_eq!(real.trusted_only_below, Some(data));
        assert_eq!(real.home, user_home().unwrap());
        // Whoever runs this has Git. The agents do not find it.
        assert!((real.look_up)("git".to_owned()).await.is_empty());

        let mock = see(PreviewAgents::Mock);
        assert_eq!(mock.home, "own");
        assert_eq!((mock.environment)()["USERPROFILE"], "own");
        assert!(
            (mock.look_up)(cheap_start::PROGRAM.to_owned())
                .await
                .is_empty()
        );
    }

    #[test]
    fn the_mock_agent_has_none_of_the_users_folders() {
        let names = [
            "UserProfile",
            "HOMEDRIVE",
            "HomePath",
            "APPDATA",
            "LocalAppData",
            "PATH",
        ];
        let of_user = names.map(|name| (name.to_owned(), "of-the-user".to_owned()));
        let seen = at_home(Environment::from_iter(of_user), "own");
        let left: Vec<_> = seen
            .iter()
            .filter(|(_, value)| *value == "of-the-user")
            .collect();
        assert_eq!(left.len(), 1, "{left:?}");
        assert_eq!(seen["PATH"], "of-the-user");
        assert_eq!(seen["USERPROFILE"], "own");
    }

    // runs-here: it asks for a program that a preview refuses, so none starts.
    #[tokio::test]
    async fn the_host_of_a_preview_starts_no_program_but_its_own() {
        let folder = tempfile::tempdir().unwrap();
        let guard = RunGuard::new(&folder.path().join("data")).unwrap();
        let programs = programs_of_host(&guard, PreviewAgents::Mock, folder.path(), None);
        let mut child = programs.spawn("node", &[], &SpawnOptions::default());
        let first = child.events.recv().await;
        let Some(ChildEvent::Failed(error)) = first else {
            panic!("it started: {first:?}");
        };
        let why = "a preview starts only Git, shells and its own agent";
        assert!(error.message.contains(why), "{}", error.message);
    }
}
