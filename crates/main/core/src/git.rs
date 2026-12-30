//! Git, the worktrees and the pull requests, and the messages about them.

pub mod folder_check;
pub mod pull_requests;
pub mod removed_worktrees;

use std::future::ready;
use std::io;
use std::path::Path;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use futures_util::future::BoxFuture;
use kangentic_agent_commands::MOVE_MESSAGE_MAX_CHARS;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::answer_run_directory::AnswerDirectories;
use kangentic_agent_common::clock::SystemClock;
use kangentic_agent_common::files::SystemFiles;
use kangentic_agent_common::shared::child_env::process_environment;
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_agent_common::utility_process::restart_policy::{
    UtilityRestartPolicy, UtilityRestartPolicyOptions,
};
use kangentic_agent_launch::launch::SummarizeSlots;
use kangentic_analytics::analytics::umami::UmamiProps;
use kangentic_analytics::analytics::usage::{
    AnalyticsFeature, FlagWriter, OnboardingMilestone, UsageAnalytics, UsageEvents,
};
use kangentic_analytics::outside as analytics;
use kangentic_automations::changes_comments::ChangesComments;
use kangentic_automations::{AutomationAgent, BackgroundCalls};
use kangentic_boards_azure_devops::{AzureDevOpsClient, AzureParts};
use kangentic_boards_bitbucket::{BitbucketAccounts, bitbucket_accounts};
use kangentic_boards_github_issues::{GitHubClient, GitHubParts};
use kangentic_boards_gitlab::{GitLabAccounts, gitlab_accounts};
use kangentic_boards_shared::outside::{self as boards, SystemHttp};
use kangentic_boards_shared::programs::Programs;
use kangentic_boards_shared::shared::secrets::SecretVault;
use kangentic_boards_shared::shared::service_parts::ServiceParts;
use kangentic_config::outside::OpenReads;
use kangentic_database::SystemStamps;
use kangentic_git_core::diff_watcher::DiffWatcher;
use kangentic_git_core::diff_watcher::folder_watches::SystemFolderWatches;
use kangentic_git_core::git_detector::GitDetector;
use kangentic_git_core::line_count::line_count_client::{
    LineCountChild, LineCountEvent, StartedLineCountWorker, line_count_policy_options,
};
use kangentic_git_core::line_count::line_count_worker::{LineCountRequest, LineCountWorker};
use kangentic_git_core::spawn_with_abort::ShellLaunch;
use kangentic_git_core::zombie_reaper::ZombieReaper;
use kangentic_git_core::{Git, GitParts};
use kangentic_git_worktrees::disk::{DiskError, WorktreeDisk};
use kangentic_git_worktrees::spare_worktree::SpareWorktreePool;
use kangentic_git_worktrees::worktree_copy::worktree_copy_client::{
    StartedWorktreeCopyWorker, WorktreeCopyChild, WorktreeCopyClient, WorktreeCopyEvent,
    worktree_copy_policy_options,
};
use kangentic_git_worktrees::worktree_copy::worktree_copy_worker::{
    WorktreeCopyAnswer, WorktreeCopyMessage, answer_copy_message,
};
use kangentic_git_worktrees::worktrees::{AppFiles, Worktrees, WorktreesParts};
use kangentic_ipc_helpers::background_call_sink::BackgroundCallSink;
use kangentic_ipc_helpers::spare_worktrees::worktree_folders_of;
use kangentic_ipc_session_handlers::sessions::parts::SessionCounts;
use kangentic_ipc_session_handlers::system::git::{AppProjectGit, GitMessages};
use kangentic_ipc_session_handlers::task_parts::TaskCounts;
use kangentic_ipc_task_handlers::directory_move::FolderRenames;
use kangentic_ipc_task_handlers::git_actions::{AppTargetActions, GitActionMessages};
use kangentic_ipc_task_handlers::git_diff::{AppCheckouts, GitDiffMessages, GitDiffParts};
use kangentic_pr::adapters::azure_devops::{AzureDevOpsConnector, AzureDevOpsConnectorParts};
use kangentic_pr::adapters::bitbucket::{BitbucketConnector, BitbucketConnectorParts};
use kangentic_pr::adapters::github::{GitHubConnector, GitHubConnectorParts};
use kangentic_pr::adapters::gitlab::{GitLabConnector, GitLabConnectorParts};
use kangentic_pr::agent_delivery::AgentDelivery;
use kangentic_pr::git_actions::action_target::{GitActions, GitActionsParts};
use kangentic_pr::git_actions::actions::GitActionsReporter;
use kangentic_pr::git_actions::draft_text::DraftWriter;
use kangentic_pr::linking::{PrLinks, PrLinksParts};
use kangentic_pr::registry::{Platforms, PullRequestRegistry, WorktreePullRequests};
use kangentic_pr::report::PrReporter;
use kangentic_pty_lifecycle::spawn::shell_launch::{ShellLaunchTarget, resolve_shell_launch};
use kangentic_retrieval_index::calls::RetrievalCalls;
use kangentic_run_guard::TestBox;
use kangentic_shared_domain::missing_file::is_not_found;
use kangentic_shared_types::ipc;
use serde_json::{Value, json};
use tokio::sync::mpsc;

use super::agent::may_start::MayStart;
use super::agent::starting::Starting;
use super::agent::tools::files_of;
use super::desk::Desk;
use super::git::pull_requests::PullRequestMessages;
use super::outside::{Log, SilentTelemetry};
use super::pty::spawn_helper::spawn_helper;
use super::shared::{Facts, OnTheDesk, Shared};

/// What talks to the services that hold pull requests and issues. The pull requests and the imports share it.
pub struct ServiceClients {
    pub services: ServiceParts,
    pub github: Arc<GitHubClient>,
    pub azure_devops: Arc<AzureDevOpsClient>,
    pub gitlab: GitLabAccounts,
    pub bitbucket: BitbucketAccounts,
    pub reports: Arc<PrReporter>,
}

/// Git and the platforms of its remotes, made once for the whole app.
pub struct GitSide {
    pub worktrees: Worktrees,
    /// The worktrees made ahead of time. A start, a project and the end ask the same ones.
    pub spares: SpareWorktreePool,
    pub pull_requests: Arc<PullRequestRegistry>,
    pub links: PrLinks,
    pub clients: ServiceClients,
    /// Says who holds a folder. What it may end is refused by `programs.rs`.
    pub reaper: Arc<ZombieReaper>,
    /// Copies files into new worktrees. The end stops it.
    pub copies: Arc<WorktreeCopyClient>,
    /// Watches the checkouts whose changes a window shows.
    pub watcher: DiffWatcher,
    /// The same for the phones. The link closes all of its watches when it ends, so it has its own.
    pub watcher_of_phones: Arc<DiffWatcher>,
    pub usage: Arc<dyn UsageEvents>,
    /// What counts who uses which part. It is one for the whole app, because each part counts once.
    pub usage_of_parts: Arc<UsageAnalytics>,
    /// Starts what the core lets start, for every part that asks.
    pub off_main: Arc<OffMain>,
    /// The core's own folder for short-lived files.
    pub temp_directory: String,
}

impl ServiceClients {
    /// Reads the sign-ins, which say which servers are GitLab's or Bitbucket's. Nobody waits for it.
    pub fn warm(&self) {
        let (gitlab, bitbucket) = (self.gitlab.clone(), self.bitbucket.clone());
        tokio::task::spawn_local(async move { tokio::join!(gitlab.warm(), bitbucket.warm()) });
    }
}

/// The agent that Settings names for short texts: a commit's message, a task's name. None is installed here.
#[derive(Clone)]
pub struct Writers {
    pub agent: Rc<AutomationAgent>,
    folders: Rc<AnswerDirectories>,
    /// Writes down the runs that the app makes by itself.
    pub calls: BackgroundCalls,
    /// How many names it may give in an hour, of tasks and of terminals together.
    pub slots: Arc<SummarizeSlots>,
}

/// What answers the messages about git.
pub struct GitHandlers {
    pub project: Rc<GitMessages>,
    pub diffs: Rc<GitDiffMessages>,
    pub actions: Rc<GitActionMessages>,
    pub pull_requests: Rc<PullRequestMessages>,
}

fn restart_policy(options: UtilityRestartPolicyOptions) -> UtilityRestartPolicy {
    UtilityRestartPolicy::new(options, Arc::new(SilentTelemetry), Arc::default())
}

impl GitSide {
    pub fn new(desk: &Desk, shared: &Shared, starting: &Starting) -> io::Result<Self> {
        let platform = Platform::current();
        let data_folder = Path::new(desk.databases.paths().config_dir());
        let Starting {
            off_main,
            look_up,
            temp_directory,
            may_start,
            ..
        } = starting.clone();
        let files = Arc::new(SystemFiles);
        let clock = Arc::new(SystemClock);
        let git = Git::new(GitParts {
            off_main: Arc::clone(&off_main),
            files: files.clone(),
            platform,
            environment: Arc::new(process_environment),
            current_directory: Arc::new(|| None),
            look_up: Arc::clone(&look_up),
            clock: clock.clone(),
            reports: Arc::new(Log),
            start_line_count_worker: Arc::new(|| Ok(start_line_counts())),
            line_count_policy: restart_policy(line_count_policy_options()),
            resolve_shell_launch: Arc::new(move |command: &str| {
                let launch = resolve_shell_launch(
                    ShellLaunchTarget::Command(command),
                    platform,
                    spawn_helper,
                );
                ShellLaunch {
                    file: launch.file,
                    args: launch.args,
                    shell: launch.shell,
                }
            }),
        });

        git.set_remote_git_resolver(Some(desk.hosts.git()));

        let reaper = Arc::new(ZombieReaper::new(&git, std::process::id()));
        let watcher = DiffWatcher::new(git.clone(), Arc::new(SystemFolderWatches));
        let watcher_of_phones =
            Arc::new(DiffWatcher::new(git.clone(), Arc::new(SystemFolderWatches)));
        let disk: Arc<dyn WorktreeDisk> = files.clone();
        // The two know each other: a worktree asks for the state of its pull request, and a platform for remotes.
        let of_worktrees = Arc::new(WorktreePullRequests::default());
        let of_copies = Arc::clone(&disk);
        let copies = Arc::new(WorktreeCopyClient::new(
            Arc::new(move || Ok(start_copies(Arc::clone(&of_copies), platform))),
            restart_policy(worktree_copy_policy_options()),
            Arc::clone(&disk),
            platform,
        ));
        let worktrees = Worktrees::new(WorktreesParts {
            git: git.clone(),
            disk: Arc::clone(&disk),
            pull_requests: of_worktrees.clone(),
            directory_moves: Arc::new(FolderRenames {
                disk: Arc::clone(&disk),
            }),
            app_files: Arc::new(StateFiles {
                writer: desk.writer.clone(),
                open_reads: desk.open_reads.clone(),
            }),
            processes: reaper.clone(),
            telemetry: Arc::new(SilentTelemetry),
            copy_client: copies.clone(),
            worktree_folders_of,
        });
        worktrees.set_remote_worktree_resolver(Some(desk.hosts.worktrees()));
        // Windows tells a watcher of a folder that is gone about it without an end.
        let watchers = [Arc::new(watcher.clone()), Arc::clone(&watcher_of_phones)];
        worktrees.set_worktree_removing_listener(Some(Arc::new(move |path| {
            for watcher in &watchers {
                watcher.release_under(&path);
            }
            Box::pin(ready(Ok(())))
        })));

        let http = Arc::new(SystemHttp::new().map_err(io::Error::other)?);
        let secret_files = Arc::new(SecretsOnDisk {
            writer: desk.writer.clone(),
        });
        let services = ServiceParts {
            http: http.clone(),
            clock: Arc::new(boards::SystemClock),
            vault: Arc::new(SecretVault::new(secret_store(
                secret_files.clone(),
                data_folder,
                may_start.and_then(MayStart::in_test_box),
            ))),
            files: secret_files,
            config_folder: data_folder.to_owned(),
        };
        let (gitlab, bitbucket) = (gitlab_accounts(&services), bitbucket_accounts(&services));
        let commands = Arc::new(Programs::new(Arc::clone(&off_main), look_up));
        let reports = Arc::new(PrReporter::new(Arc::new(Log)));
        let remotes = Arc::new(worktrees.clone());
        let github = Arc::new(GitHubClient::new(GitHubParts {
            commands: commands.clone(),
            http: http.clone(),
            clock: services.clock.clone(),
            reports: reports.clone(),
        }));
        let azure_devops = Arc::new(AzureDevOpsClient::new(AzureParts {
            commands,
            http,
            clock: services.clock.clone(),
            reports: reports.clone(),
        }));
        let platforms = Platforms {
            github: GitHubConnector::new(GitHubConnectorParts {
                client: Arc::clone(&github),
                git: git.clone(),
                remotes: remotes.clone(),
                clock: clock.clone(),
                files: files.clone(),
                temp_directory: temp_directory.clone(),
            }),
            azure_devops: AzureDevOpsConnector::new(AzureDevOpsConnectorParts {
                client: Arc::clone(&azure_devops),
                remotes: remotes.clone(),
                files,
                temp_directory: temp_directory.clone(),
            }),
            gitlab: GitLabConnector::new(GitLabConnectorParts {
                accounts: gitlab.clone(),
                git: git.clone(),
                remotes: remotes.clone(),
                clock: clock.clone(),
                reports: reports.clone(),
            }),
            bitbucket: BitbucketConnector::new(BitbucketConnectorParts {
                accounts: bitbucket.clone(),
                git: git.clone(),
                remotes: remotes.clone(),
                clock: clock.clone(),
                reports: reports.clone(),
            }),
        };
        let pull_requests = Arc::new(PullRequestRegistry::new(
            platforms,
            remotes.clone(),
            Arc::clone(&reports),
        ));
        of_worktrees.bind(&pull_requests);

        let usage_of_parts = Arc::new(UsageAnalytics::new(
            Arc::new(NoUsage),
            Arc::new(analytics::SystemClock),
            Arc::new(analytics::SystemFiles),
            Box::new(NoUsage),
        ));
        let (projects, board_files) = (shared.projects.clone(), desk.board_files.clone());
        let links = PrLinks::new(PrLinksParts {
            registry: Arc::clone(&pull_requests),
            remotes,
            git,
            clock,
            databases: Arc::new(shared.projects.clone()),
            projects: Arc::new(shared.projects.clone()),
            project_context: Arc::new(move |project_id| projects.context(project_id)),
            settings: Arc::new(shared.settings.clone()),
            board_default_base_branch: Arc::new(move |path| {
                board_files.default_base_branch_for_path(Path::new(path))
            }),
            sessions: Arc::clone(&shared.agents.of_links),
            announcements: Arc::new(shared.announcements.clone()),
            locks: Arc::new(shared.locks.clone()),
            usage: Arc::clone(&usage_of_parts),
            reports: Arc::clone(&reports),
        });
        Ok(Self {
            spares: SpareWorktreePool::new(worktrees.clone()),
            worktrees,
            pull_requests,
            links,
            clients: ServiceClients {
                services,
                github,
                azure_devops,
                gitlab,
                bitbucket,
                reports,
            },
            reaper,
            copies,
            watcher,
            watcher_of_phones,
            usage: Arc::new(NoUsage),
            usage_of_parts,
            off_main,
            temp_directory,
        })
    }

    /// `index` asks the search worker, which keeps what a diff was about.
    pub fn handlers(
        &self,
        desk: &Desk,
        shared: &Shared,
        writers: &Writers,
        index: Arc<dyn RetrievalCalls>,
    ) -> GitHandlers {
        let project = Rc::new(GitMessages {
            repos: shared.repos(),
            git: Rc::new(AppProjectGit {
                detector: Rc::new(GitDetector::new(self.worktrees.git().clone())),
                worktrees: self.worktrees.clone(),
            }),
            reports: shared.reports.clone(),
        });

        let pushes = desk.pushes.clone();
        let diffs = Rc::new(GitDiffMessages::new(GitDiffParts {
            checkouts: Rc::new(AppCheckouts {
                worktrees: self.worktrees.clone(),
                pull_requests: Arc::clone(&self.pull_requests),
                disk: Arc::new(SystemFiles),
            }),
            repos: shared.repos(),
            settings: Rc::new(shared.settings.clone()),
            index,
            timers: Rc::clone(&desk.timers),
            background: Rc::new(OnTheDesk),
            reports: shared.reports.clone(),
            watch: GitDiffParts::watching(self.watcher.clone()),
            tell_changed: Arc::new(move |folder| {
                pushes.send_on(ipc::GIT_DIFF_CHANGED, &[json!(folder)])
            }),
        }));

        let actions = self.actions(shared, writers);
        let pull_requests = PullRequestMessages {
            links: self.links.clone(),
            agents: actions.agents.clone(),
            comments: ChangesComments {
                held: Rc::clone(&shared.messaging.held),
                host: Rc::clone(&shared.agents.captures),
                paths: Platform::current(),
            },
            files: files_of(desk),
            repos: shared.repos(),
            announcer: shared.announcer(),
            variables: Rc::clone(&shared.agents.variables),
        };
        let actions = Rc::new(GitActionMessages {
            actions: Rc::new(actions),
            announcer: shared.announcer(),
        });
        GitHandlers {
            project,
            diffs,
            actions,
            pull_requests: Rc::new(pull_requests),
        }
    }

    /// Made once, like the rest.
    pub fn writers(&self, desk: &Desk, shared: &Shared) -> Writers {
        let agents = &shared.agents;
        let folders = Rc::new(AnswerDirectories::new(
            Arc::new(SystemFiles),
            Arc::new(SystemClock),
            Platform::current(),
            None,
            self.temp_directory.clone(),
        ));
        let records = BackgroundCallSink {
            repos: shared.repos(),
            reports: shared.reports.clone(),
        };
        let calls = BackgroundCalls::new(
            Rc::new(records),
            Rc::new(OnTheDesk),
            Rc::new(SystemStamps),
            Rc::clone(&desk.timers),
        );
        let agent = AutomationAgent::new(
            Rc::clone(&agents.answerers),
            Rc::clone(&agents.background_accounts),
            folders.clone(),
            calls.clone(),
        );
        Writers {
            agent: Rc::new(agent),
            folders,
            calls,
            slots: Arc::new(SummarizeSlots::new()),
        }
    }

    fn actions(&self, shared: &Shared, writers: &Writers) -> AppTargetActions {
        let settings = shared.settings.clone();
        let actions = GitActions::new(GitActionsParts {
            links: self.links.clone(),
            sessions: Arc::clone(&shared.agents.of_git_actions),
            default_base_branch: Arc::new(move |path| settings.default_base_branch(path)),
            worktrees: self.worktrees.clone(),
            temp_directory: self.temp_directory.clone(),
            reports: Arc::new(GitActionsReporter::new(Arc::new(Log))),
            longest_message: MOVE_MESSAGE_MAX_CHARS,
        });
        let (agents, background) = (&shared.agents, Rc::new(OnTheDesk));
        let Writers {
            agent,
            folders,
            calls,
            ..
        } = writers.clone();
        AppTargetActions {
            drafts: Rc::new(DraftWriter::new(actions.clone(), agent, folders, calls)),
            actions,
            agents: AgentDelivery {
                messages: Rc::clone(&shared.messaging.messages),
                held: Rc::clone(&shared.messaging.held),
                sessions: Rc::clone(&agents.typing),
                terminal: Rc::clone(&agents.paste),
                paste_verifier_of: Rc::new(|_| None),
                paste_errors: Rc::clone(&agents.paste_errors),
                background,
                error_facts: Rc::new(Facts),
            },
        }
    }
}

/// The worker that counts lines, on the threads of the core and not in a process of its own.
struct CountsHere {
    worker: LineCountWorker,
    events: mpsc::UnboundedSender<LineCountEvent>,
}

fn start_line_counts() -> StartedLineCountWorker {
    let (events, receiver) = mpsc::unbounded_channel();
    let answers = events.clone();
    let post = Arc::new(move |reply| {
        // Fails when nobody waits for a count any more.
        let _ = answers.send(LineCountEvent::Message(reply));
    });
    StartedLineCountWorker {
        child: Arc::new(CountsHere {
            worker: LineCountWorker::new(Arc::new(SystemFiles), post),
            events,
        }),
        events: receiver,
        stderr: None,
    }
}

impl LineCountChild for CountsHere {
    fn post(&self, request: LineCountRequest) {
        if self.worker.receive(request).is_break() {
            self.kill();
        }
    }

    fn kill(&self) {
        let _ = self.events.send(LineCountEvent::Exit(Some(0)));
    }
}

/// The worker that copies files into a worktree, on a thread of the core that may block.
struct CopiesHere {
    disk: Arc<dyn WorktreeDisk>,
    platform: Platform,
    copies: Arc<Copies>,
}

/// Which copies run. An ended worker says so once none writes any more, as the end of a process does.
struct Copies {
    events: mpsc::UnboundedSender<WorktreeCopyEvent>,
    running: Mutex<usize>,
    /// Changes only while `running` is held.
    is_ended: AtomicBool,
}

impl Copies {
    fn running(&self) -> MutexGuard<'_, usize> {
        // A number cannot be left half written.
        self.running.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn is_ended(&self) -> bool {
        self.is_ended.load(Ordering::SeqCst)
    }

    fn copied(&self, answer: Option<WorktreeCopyAnswer>) {
        let mut running = self.running();
        *running -= 1;
        // Each fails when nobody waits for the copy any more.
        if !self.is_ended() {
            if let Some(answer) = answer {
                let _ = self.events.send(WorktreeCopyEvent::Message(answer));
            }
        } else if *running == 0 {
            let _ = self.events.send(WorktreeCopyEvent::Exit(Some(0)));
        }
    }

    fn end(&self) {
        let running = self.running();
        if !self.is_ended.swap(true, Ordering::SeqCst) && *running == 0 {
            let _ = self.events.send(WorktreeCopyEvent::Exit(Some(0)));
        }
    }
}

fn start_copies(disk: Arc<dyn WorktreeDisk>, platform: Platform) -> StartedWorktreeCopyWorker {
    let (events, receiver) = mpsc::unbounded_channel();
    StartedWorktreeCopyWorker {
        child: Arc::new(CopiesHere {
            disk,
            platform,
            copies: Arc::new(Copies {
                events,
                running: Mutex::default(),
                is_ended: AtomicBool::default(),
            }),
        }),
        events: receiver,
        stderr: None,
    }
}

impl WorktreeCopyChild for CopiesHere {
    fn post(&self, message: WorktreeCopyMessage) {
        let (disk, platform, copies) = (
            Arc::clone(&self.disk),
            self.platform,
            Arc::clone(&self.copies),
        );
        *copies.running() += 1;
        tokio::task::spawn_blocking(move || {
            let message = json!(message);
            copies.copied(answer_copy_message(&*disk, platform, &message, &|| {
                copies.is_ended()
            }));
        });
    }

    fn kill(&self) {
        self.copies.end();
    }
}

/// The files of the app that a worktree reads and writes.
struct StateFiles {
    writer: Arc<dyn kangentic_config::outside::SafeWrite>,
    open_reads: Arc<dyn OpenReads>,
}

impl AppFiles for StateFiles {
    fn read_file_tracked<'a>(&'a self, path: &'a str) -> BoxFuture<'a, Result<String, DiskError>> {
        Box::pin(async move {
            let text = self.open_reads.read_tracked(Path::new(path)).await;
            text.map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
                .map_err(|error| DiskError::new(&error, "open", path))
        })
    }

    fn open_read_blocking_rename<'a>(&'a self, path: &'a str) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            if let Some(closed) = self.open_reads.blocking_rename(Path::new(path)) {
                closed.await;
            }
        })
    }

    fn safe_write_json(&self, path: &str, value: &Value, source: &'static str) -> bool {
        self.writer.write_json(Path::new(path), value, source)
    }
}

/// The files of the saved sign-ins, in the port's own data folder.
struct SecretsOnDisk {
    writer: Arc<dyn kangentic_config::outside::SafeWrite>,
}

/// The names a failed write of a sign-in is told under.
const SECRET_SOURCES: [&str; 7] = [
    "asana_credential",
    "bitbucket_credential",
    "gitlab_credential",
    "jira_credential",
    "linear_credential",
    "mobile_bridge_identity",
    "trello_credential",
];

impl boards::SecretFiles for SecretsOnDisk {
    fn exists(&self, path: &Path) -> bool {
        path.exists()
    }

    fn read(&self, path: &Path) -> io::Result<String> {
        std::fs::read_to_string(path)
    }

    fn write_json(&self, path: &Path, value: &Value, source: &str) -> bool {
        let known = SECRET_SOURCES.into_iter().find(|known| *known == source);
        self.writer
            .write_json(path, value, known.unwrap_or("credential"))
    }

    fn copy(&self, from: &Path, to: &Path) -> io::Result<()> {
        std::fs::copy(from, to).map(drop)
    }

    fn remove(&self, path: &Path) -> io::Result<()> {
        match std::fs::remove_file(path) {
            Err(error) if !is_not_found(&error) => Err(error),
            _ => Ok(()),
        }
    }
}

#[cfg(windows)]
fn secret_store(
    files: Arc<dyn boards::SecretFiles>,
    data_folder: &Path,
    _: Option<TestBox>,
) -> Arc<dyn boards::SecretStore> {
    use kangentic_boards_shared::windows_secret_store::WindowsSecretStore;
    Arc::new(WindowsSecretStore::new(files, data_folder))
}

/// Under the port's own name, so it never meets the password of the installed Kangentic.
#[cfg(not(windows))]
fn secret_store(
    _files: Arc<dyn boards::SecretFiles>,
    _data_folder: &Path,
    in_box: Option<TestBox>,
) -> Arc<dyn boards::SecretStore> {
    use kangentic_boards_shared::keyring_secret_store::{KeyringSecretStore, SystemKeyring};

    use super::boards::box_secrets::BoxSecrets;

    if let Some(in_box) = in_box {
        return Arc::new(BoxSecrets::new(in_box));
    }

    let keyring = SystemKeyring(crate::shipped::PRODUCT);
    Arc::new(KeyringSecretStore::new(Arc::new(keyring)))
}

/// The port counts no use of anything.
pub struct NoUsage;

impl UsageEvents for NoUsage {
    fn track_event(&self, _name: &str, _props: Option<UmamiProps>) {}

    fn client_id(&self) -> Option<String> {
        None
    }
}

impl TaskCounts for NoUsage {
    fn event(&self, _name: &str, _props: UmamiProps) {}

    fn milestone(&self, _step: OnboardingMilestone) {}
}

impl SessionCounts for NoUsage {
    fn feature(&self, _feature: AnalyticsFeature) {}
}

impl FlagWriter for NoUsage {
    fn write(&self, _path: std::path::PathBuf, _text: String) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    fn failed_copy() -> Option<WorktreeCopyAnswer> {
        let message = "the disk is full".to_owned();
        Some(WorktreeCopyAnswer::Failed {
            message,
            over_limit: false,
        })
    }

    #[test]
    fn a_saved_sign_in_is_removed_and_one_that_is_gone_is_fine() {
        use boards::SecretFiles as _;

        struct NoWrites;
        impl kangentic_config::outside::SafeWrite for NoWrites {
            fn write_json(&self, _: &Path, _: &Value, _: &'static str) -> bool {
                false
            }
        }
        let folder = tempfile::tempdir().unwrap();
        let secrets = SecretsOnDisk {
            writer: Arc::new(NoWrites),
        };
        let file = folder.path().join("token.json");
        std::fs::write(&file, "{}").unwrap();
        secrets.remove(&file).unwrap();
        assert!(!secrets.exists(&file));
        secrets.remove(&file).unwrap();
        // What cannot be removed is said, because the sign-in is still there.
        assert!(secrets.remove(folder.path()).is_err());
    }

    /// The end of the original's worker is the end of a process, after which nothing is written.
    #[test]
    fn copies_have_ended_once_none_writes_any_more() {
        let (events, mut heard) = mpsc::unbounded_channel();
        let copies = Copies {
            events,
            running: Mutex::new(3),
            is_ended: AtomicBool::default(),
        };
        copies.copied(failed_copy());
        assert!(matches!(
            heard.try_recv(),
            Ok(WorktreeCopyEvent::Message(_))
        ));
        copies.end();
        copies.end();
        copies.copied(failed_copy());
        assert!(heard.try_recv().is_err(), "one still writes");
        copies.copied(failed_copy());
        assert!(matches!(
            heard.try_recv(),
            Ok(WorktreeCopyEvent::Exit(Some(0)))
        ));
        assert!(heard.try_recv().is_err());
    }
}
