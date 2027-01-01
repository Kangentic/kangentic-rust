//! `off-main-cli.ts` and `off-main-spawn.ts`: starting a program in the process that hosts the terminals,
//! because starting one holds the thread it is started from. Without that host it starts here.

use std::sync::{Arc, RwLock};

use crate::Platform;
use crate::process::{Child, ChildHandle, CliStopMode, Processes, Signal, SpawnOptions};
use crate::shared::child_env::without_own_process_variables;
use crate::shared::child_tree_stop::{ChildTreeStopOptions, ChildTrees};
use crate::utility_process::off_main_exec::OffMainExecutor;
use crate::utility_process::off_main_pty::OffMainPtySpawner;

/// `OffMainCliSpawner`: starts a program in the host.
pub type OffMainCliSpawner = Arc<dyn Fn(&str, &[String], &SpawnOptions) -> Child + Send + Sync>;

/// `describeSpawnCaller` of `src/main/diagnostics/spawn-caller.ts`, which only a development build has.
pub type DescribeSpawnCaller = Arc<dyn Fn() -> Option<String> + Send + Sync>;

/// Where programs are started. The app has one.
pub struct OffMain {
    processes: Arc<dyn Processes>,
    trees: ChildTrees,
    describe_caller: Option<DescribeSpawnCaller>,
    cli_spawner: RwLock<Option<OffMainCliSpawner>>,
    pub(super) executor: RwLock<Option<OffMainExecutor>>,
    pub(super) pty_spawner: RwLock<Option<OffMainPtySpawner>>,
}

impl OffMain {
    /// One that starts everything here until a host is set.
    #[must_use]
    pub fn new(
        processes: Arc<dyn Processes>,
        platform: Platform,
        describe_caller: Option<DescribeSpawnCaller>,
    ) -> Self {
        Self {
            trees: ChildTrees::new(Arc::clone(&processes), platform),
            processes,
            describe_caller,
            cli_spawner: RwLock::new(None),
            executor: RwLock::new(None),
            pty_spawner: RwLock::new(None),
        }
    }

    /// The processes of this computer, for what starts here.
    #[must_use]
    pub fn processes(&self) -> &Arc<dyn Processes> {
        &self.processes
    }

    /// Ends what [`Self::processes`] started.
    #[must_use]
    pub const fn trees(&self) -> &ChildTrees {
        &self.trees
    }

    pub(super) fn caller(&self) -> Option<String> {
        self.describe_caller
            .as_ref()
            .and_then(|describe| describe())
    }

    /// `setOffMainCliSpawner(spawner)`
    pub fn set_cli_spawner(&self, spawner: Option<OffMainCliSpawner>) {
        *crate::write(&self.cli_spawner) = spawner;
    }

    /// `spawnOffMainCli(command, args, options)`: `None` when there is no host.
    #[must_use]
    pub fn spawn_off_main_cli(
        &self,
        command: &str,
        args: &[String],
        options: &SpawnOptions,
    ) -> Option<Child> {
        let spawner = crate::read(&self.cli_spawner).clone()?;
        let mut options = SpawnOptions {
            env: without_own_process_variables(&options.env),
            ..options.clone()
        };
        if let Some(caller) = self.caller() {
            options.caller = Some(caller);
        }
        Some(spawner(command, args, &options))
    }

    /// `spawnOffMain(command, args, options)`: in the host, or else here.
    #[must_use]
    pub fn spawn_off_main(
        &self,
        command: &str,
        args: &[String],
        options: &SpawnOptions,
    ) -> OffMainChild {
        let options = SpawnOptions {
            env: without_own_process_variables(&options.env),
            ..options.clone()
        };
        let child = self
            .spawn_off_main_cli(command, args, &options)
            .unwrap_or_else(|| self.processes.spawn(command, args, &options));
        OffMainChild {
            stopper: ChildStopper {
                handle: Arc::clone(&child.handle),
                trees: self.trees.clone(),
                leads_group: options.detached,
            },
            child,
        }
    }
}

/// `stopHostedCli(child, mode)`
pub fn stop_hosted_cli(child: &dyn ChildHandle, mode: CliStopMode) {
    if child.is_hosted() {
        child.stop_tree(mode);
    } else {
        child.kill(Signal::Terminate);
    }
}

/// `OffMainChild`
pub struct OffMainChild {
    /// The program.
    pub child: Child,
    /// Ends it, from wherever its events are not.
    pub stopper: ChildStopper,
}

/// `stop` and `hosted` of an [`OffMainChild`].
#[derive(Clone)]
pub struct ChildStopper {
    handle: Arc<dyn ChildHandle>,
    trees: ChildTrees,
    leads_group: bool,
}

impl ChildStopper {
    /// The program it ends.
    #[must_use]
    pub fn handle(&self) -> &Arc<dyn ChildHandle> {
        &self.handle
    }

    /// Whether the host runs it.
    #[must_use]
    pub fn is_hosted(&self) -> bool {
        self.handle.is_hosted()
    }

    /// `stop(mode)`. Has to be called inside a tokio runtime.
    pub fn stop(&self, mode: CliStopMode) {
        if self.is_hosted() {
            self.handle.stop_tree(mode);
            return;
        }
        let options = ChildTreeStopOptions::leading_group(self.leads_group);
        match mode {
            CliStopMode::Process => {
                self.handle.kill(Signal::Terminate);
            }
            CliStopMode::TreeNow => self.trees.kill_child_tree_now(&*self.handle, options),
            CliStopMode::Tree => self.trees.stop_child_tree(&self.handle, options),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lock;
    use crate::process::SignalTarget;
    use crate::process::fake::{Asked, FakeChild, FakeProcesses};
    use crate::shared::child_env::Environment;
    use std::sync::Mutex;

    fn options() -> SpawnOptions {
        SpawnOptions {
            env: Environment::from_iter([
                ("A".to_owned(), "1".to_owned()),
                ("CHROME_CRASHPAD_PIPE_NAME".to_owned(), "x".to_owned()),
            ]),
            detached: true,
            ..SpawnOptions::default()
        }
    }

    #[test]
    fn starts_here_without_a_host_and_without_the_crash_pipe() {
        let processes = Arc::new(FakeProcesses::default());
        let off_main = OffMain::new(processes.clone(), Platform::Linux, None);
        assert!(
            off_main
                .spawn_off_main_cli("git", &[], &options())
                .is_none()
        );
        let run = off_main.spawn_off_main("git", &["status".to_owned()], &options());
        assert_eq!(processes.lines(), ["git status"]);
        let started = processes.last();
        assert_eq!(started.options.env.keys().collect::<Vec<_>>(), ["A"]);
        assert!(!run.stopper.is_hosted());
        run.stopper.stop(CliStopMode::Process);
        run.stopper.stop(CliStopMode::TreeNow);
        assert_eq!(started.asked(), [Asked::Kill(Signal::Terminate)]);
        assert_eq!(
            processes.signals(),
            [(SignalTarget::Group(4321), Some(Signal::Kill))]
        );
    }

    #[test]
    fn starts_and_stops_in_the_host() {
        let processes = Arc::new(FakeProcesses::default());
        let caller: DescribeSpawnCaller = Arc::new(|| Some("git-status".to_owned()));
        let off_main = OffMain::new(processes.clone(), Platform::Windows, Some(caller));
        let hosted = Arc::new(Mutex::new(Vec::new()));
        let in_host = Arc::clone(&hosted);
        off_main.set_cli_spawner(Some(Arc::new(move |command, args, options| {
            let (fake, child) = FakeChild::start(command, args, options, None, true);
            lock(&in_host).push(fake);
            child
        })));
        let run = off_main.spawn_off_main("git", &[], &options());
        run.stopper.stop(CliStopMode::Tree);
        stop_hosted_cli(&*run.child.handle, CliStopMode::TreeNow);
        let started = lock(&hosted).pop().unwrap();
        assert_eq!(
            started.asked(),
            [
                Asked::StopTree(CliStopMode::Tree),
                Asked::StopTree(CliStopMode::TreeNow)
            ]
        );
        assert_eq!(started.options.caller.as_deref(), Some("git-status"));
        assert_eq!(started.options.env.len(), 1);
        assert!(run.stopper.is_hosted() && processes.started().is_empty());
    }

    #[test]
    fn asks_a_program_of_this_computer_to_end_without_a_host() {
        let processes = Arc::new(FakeProcesses::default());
        let off_main = OffMain::new(processes.clone(), Platform::Linux, None);
        let run = off_main.spawn_off_main("git", &[], &options());
        stop_hosted_cli(&*run.child.handle, CliStopMode::Tree);
        assert_eq!(processes.last().asked(), [Asked::Kill(Signal::Terminate)]);
    }
}
