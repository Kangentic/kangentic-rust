//! The messages about tasks: made, changed, deleted, brought back, and given another branch.
//!
//! A task gets its worktree and its branch here as in the original. No agent starts in it.

use std::rc::Rc;
use std::sync::Arc;

use kangentic_agent_common::Platform;
use kangentic_agent_common::files::SystemFiles;
use kangentic_app_messages::board::ProfilesOfBoardFiles;
use kangentic_app_messages_sessions::task_archive::TaskArchiveMessages;
use kangentic_app_messages_sessions::task_branch::TaskBranchMessages;
use kangentic_app_messages_sessions::task_crud::TaskCrudMessages;
use kangentic_app_messages_sessions::task_parts::{AppTaskStarts, TaskStarts};
use kangentic_app_services::task_git::TaskGit;
use kangentic_app_services::task_git::notices::SpawnNotices;
use kangentic_diagnostics::artifacts::domain_report::ArtifactDomainReports;
use kangentic_shared_types::ipc;
use kangentic_transitions::spawn_progress::SpawnProgress;
use serde_json::json;

use super::desk::Desk;
use super::git::{GitSide, NoUsage};
use super::issue_links::IssueHost;
use super::outside::Log;
use super::parts::Sides;
use super::shared::{OnTheDesk, Running, Shared};
use super::tasks::PlainMoves;

/// The three parts that answer.
pub struct TaskSide {
    pub crud: Rc<TaskCrudMessages>,
    pub archive: Rc<TaskArchiveMessages>,
    pub branch: Rc<TaskBranchMessages>,
    pub moves: PlainMoves,
    /// What a task waits for while its worktree is made.
    pub progress: Rc<SpawnProgress>,
}

/// Where a task's agent works, once for the whole app. No worktree is made ahead of time.
pub fn task_git(desk: &Desk, shared: &Shared, git: &GitSide) -> TaskGit {
    let pushes = desk.pushes.clone();
    let progress = SpawnProgress::new(
        Rc::clone(&desk.timers),
        Rc::new(move |task_id: &str, label: Option<&str>| {
            pushes.send_on(ipc::TASK_SPAWN_PROGRESS, &[json!(task_id), json!(label)]);
        }),
    );
    let notices = SpawnNotices {
        state: Rc::new(Running),
        window: Rc::new(shared.window.clone()),
        open: Rc::new(shared.projects.open.clone()),
        launches: Rc::new(Log),
        timers: Rc::clone(&desk.timers),
        expired: Rc::clone(&shared.expired),
        warned: std::cell::RefCell::default(),
    };
    TaskGit {
        repos: shared.repos(),
        settings: Rc::new(shared.settings.clone()),
        profiles: Rc::new(ProfilesOfBoardFiles(Rc::new(desk.board_files.clone()))),
        sessions: Rc::new(shared.agents.clone()),
        worktrees: Rc::new(git.worktrees.clone()),
        spares: None,
        files: Arc::new(SystemFiles),
        platform: Platform::current(),
        progress,
        notices: Rc::new(notices),
        messages: Rc::new(Rc::clone(&shared.messaging.held)),
        timers: Rc::clone(&desk.timers),
        background: Rc::new(OnTheDesk),
        reports: shared.reports.clone(),
        locale: Rc::new(kangentic_i18n::language),
    }
}

impl TaskSide {
    pub fn new(desk: &Rc<Desk>, shared: &Shared, sides: &Sides<'_>) -> Self {
        let Sides {
            git,
            board,
            workflows,
            ..
        } = sides;
        let task_git = board.task_git.clone();
        let (progress, notices) = (Rc::clone(&task_git.progress), Rc::clone(&task_git.notices));
        let profiles = Rc::clone(&task_git.profiles);
        let moves = PlainMoves::new(desk, shared, &git.links, &board.artifacts, &profiles);
        let starts: Rc<dyn TaskStarts> = Rc::new(AppTaskStarts {
            git: task_git,
            spawns: None,
        });
        let agents = Rc::new(shared.agents.clone());
        let locks = Rc::new(shared.locks.clone());
        let window = Rc::new(shared.window.clone());
        let worktrees = Rc::new(git.worktrees.clone());
        let crud = TaskCrudMessages {
            repos: shared.repos(),
            files: Arc::new(SystemFiles),
            timers: Rc::clone(&desk.timers),
            background: Rc::new(OnTheDesk),
            reports: shared.reports.clone(),
            announcer: shared.announcer(),
            locks: locks.clone(),
            window: window.clone(),
            page: window,
            profiles: Rc::clone(&profiles),
            starts: Rc::clone(&starts),
            progress: Rc::clone(&progress),
            notices: Rc::clone(&notices),
            launches: Rc::new(Log),
            counts: Rc::new(NoUsage),
            sessions: agents.clone(),
            agents: agents.clone(),
            workflows: Rc::clone(&workflows.workflows) as _,
            renames: worktrees.clone(),
            issue_links: Rc::new(IssueHost::new(git, board)),
            pull_requests: Rc::new(git.links.clone()),
            artifacts: Rc::new(ArtifactDomainReports::new(Arc::new(Log), |_| false)),
            ends: Rc::clone(&board.deletion) as _,
            asked: Rc::new(desk.configs.clone()),
        };
        let archive = TaskArchiveMessages {
            repos: shared.repos(),
            reports: shared.reports.clone(),
            announcer: shared.announcer(),
            locks: locks.clone(),
            profiles,
            starts: Rc::clone(&starts),
            progress,
            notices,
            agents: agents.clone(),
            workflows: Rc::clone(&workflows.workflows) as _,
            ends: Rc::clone(&board.deletion) as _,
            held: Rc::clone(&shared.messaging.held) as _,
        };
        let branch = TaskBranchMessages {
            repos: shared.repos(),
            platform: Platform::current(),
            files: Arc::new(SystemFiles),
            // The core's own folder, because Git is let at no other outside the test projects.
            temp_folder: git.temp_directory.clone(),
            git: worktrees,
            sessions: agents,
            starts,
            locks,
            reports: shared.reports.clone(),
            announcer: shared.announcer(),
        };
        Self {
            crud: Rc::new(crud),
            archive: Rc::new(archive),
            branch: Rc::new(branch),
            moves,
            progress: Rc::clone(&board.task_git.progress),
        }
    }
}
