//! The name of every message between the main process and a window.
//!
//! Each constant has the name the original gives it in `IPC`.

macro_rules! channels {
    ($($(#[$meta:meta])* $name:ident = $text:literal;)+) => {
        $($(#[$meta])* #[doc = concat!("`", $text, "`")] pub const $name: &str = $text;)+

        /// Every message, as its constant's name and its text, in the original's order.
        pub const ALL: &[(&str, &str)] = &[$((stringify!($name), $text),)+];
    };
}

/// `session:readyTransient`: a Command Terminal is about to be asked for. 0.74.0 has no such message, so it is not in
/// [`ALL`].
pub const SESSION_READY_TRANSIENT: &str = "session:readyTransient";

/// `git:readyBaseBranch`: a task will probably start soon. 0.74.0 has no such message, so it is not in [`ALL`].
pub const GIT_READY_BASE_BRANCH: &str = "git:readyBaseBranch";

channels! {
    // Projects
    PROJECT_LIST = "project:list";
    PROJECT_CREATE = "project:create";
    PROJECT_DELETE = "project:delete";
    PROJECT_OPEN = "project:open";
    PROJECT_GET_CURRENT = "project:getCurrent";
    PROJECT_OPEN_BY_PATH = "project:openByPath";
    PROJECT_PROBE_PATH = "project:probePath";
    PROJECT_ENSURE_GIT = "project:ensureGit";
    PROJECT_SEARCH_ENTRIES = "project:searchEntries";
    PROJECT_REORDER = "project:reorder";
    PROJECT_SET_GROUP = "project:setGroup";
    PROJECT_RENAME = "project:rename";
    PROJECT_SET_DEFAULT_AGENT = "project:setDefaultAgent";
    PROJECT_SET_DEFAULT_MODEL = "project:setDefaultModel";
    PROJECT_SET_DEFAULT_EFFORT = "project:setDefaultEffort";
    PROJECT_AUTO_OPENED = "project:autoOpened";
    PROJECT_RELOCATE = "project:relocate";
    PROJECT_MOVE_PROGRESS = "project:moveProgress";
    PROJECT_PATH_MISSING = "project:pathMissing";
    PROJECT_LIST_CHANGED = "project:listChanged";
    /// Every project's paused cards, for the project sidebar's paused count.
    PROJECT_PAUSED_TASKS = "project:pausedTasks";
    PROJECT_PAUSED_TASKS_CHANGED = "project:pausedTasksChanged";

    // Project Boards
    PROJECT_BOARDS_LIST = "projectBoards:list";
    /// Every project's boards after a change, to the main window alone.
    PROJECT_BOARDS_CHANGED = "projectBoards:changed";
    PROJECT_BOARDS_CREATE = "projectBoards:create";
    PROJECT_BOARDS_RENAME = "projectBoards:rename";
    PROJECT_BOARDS_REORDER = "projectBoards:reorder";
    PROJECT_BOARDS_DELETE = "projectBoards:delete";

    // Dev-only
    DEV_CREATE_EPHEMERAL_PROJECT = "dev:createEphemeralProject";
    DEV_SEED_GIT_CHANGES = "dev:seedGitChanges";
    DEV_SEED_LARGE_CONVERSATION = "dev:seedLargeConversation";
    DEV_SEED_USAGE_DATA = "dev:seedUsageData";
    DEV_SEED_ARTIFACTS = "dev:seedArtifacts";
    DEV_SIMULATE_LOW_MEMORY = "dev:simulateLowMemory";
    DEV_SEED_KNOWLEDGE_GRAPH = "dev:seedKnowledgeGraph";
    DEV_SEED_KNOWLEDGE_GRAPH_REAL = "dev:seedKnowledgeGraphReal";
    DEV_SEED_KNOWLEDGE_GRAPH_DEMO = "dev:seedKnowledgeGraphDemo";

    // Project Groups
    PROJECT_GROUP_LIST = "projectGroup:list";
    PROJECT_GROUP_CREATE = "projectGroup:create";
    PROJECT_GROUP_UPDATE = "projectGroup:update";
    PROJECT_GROUP_DELETE = "projectGroup:delete";
    PROJECT_GROUP_REORDER = "projectGroup:reorder";
    PROJECT_GROUP_SET_COLLAPSED = "projectGroup:setCollapsed";

    // Tasks
    TASK_LIST = "task:list";
    TASK_CREATE = "task:create";
    TASK_UPDATE = "task:update";
    TASK_DELETE = "task:delete";
    TASK_MOVE = "task:move";
    TASK_LIST_ARCHIVED = "task:list-archived";
    TASK_LIST_ARCHIVED_PREVIEW = "task:list-archived-preview";
    TASK_UNARCHIVE = "task:unarchive";
    TASK_BULK_DELETE = "task:bulk-delete";
    TASK_BULK_DELETE_PROGRESS = "task:bulk-delete-progress";
    TASK_BULK_UNARCHIVE = "task:bulk-unarchive";
    TASK_SWITCH_BRANCH = "task:switchBranch";
    TASK_AUTO_MOVED = "task:autoMoved";
    TASK_CREATED_BY_AGENT = "task:createdByAgent";
    TASK_UPDATED_BY_AGENT = "task:updatedByAgent";
    TASK_DELETED_BY_AGENT = "task:deletedByAgent";
    TASK_SESSION_RESYNC = "task:sessionResync";
    TASK_PR_LINK_CHANGED = "task:prLinkChanged";
    ARTIFACTS_LIST = "artifacts:list";
    ARTIFACTS_URLS = "artifacts:urls";
    ARTIFACTS_DELETE_VERSION = "artifacts:deleteVersion";
    ARTIFACTS_DELETE_PREVIOUS_VERSIONS = "artifacts:deletePreviousVersions";
    ARTIFACTS_DELETE = "artifacts:delete";
    ARTIFACTS_SEND = "artifacts:send";
    ARTIFACTS_WARM_AGENT = "artifacts:warmAgent";
    ARTIFACTS_PUBLISH = "artifacts:publish";
    ARTIFACTS_PUBLISHING = "artifacts:publishing";
    ARTIFACTS_SHOW_PUBLISH_BUTTONS = "artifacts:showPublishButtons";
    ARTIFACTS_PUBLISH_ENDED = "artifacts:publishEnded";
    ARTIFACTS_BUILD_ENDED = "artifacts:buildEnded";
    ARTIFACTS_NEW_CANVAS = "artifacts:newCanvas";
    ARTIFACTS_STILL = "artifacts:still";
    ARTIFACTS_COPY_PICTURE = "artifacts:copy-picture";
    ARTIFACTS_IMPORT_FILE = "artifacts:importFile";
    ARTIFACTS_IMPORT_PROGRESS = "artifacts:importProgress";
    ARTIFACTS_CANCEL_IMPORT = "artifacts:cancelImport";
    ARTIFACTS_SNAPSHOT_ORIGINAL = "artifacts:snapshotOriginal";
    ARTIFACTS_RETAKE_ORIGINAL = "artifacts:retakeOriginal";
    ARTIFACTS_CHANGED = "artifacts:changed";
    ARTIFACTS_LIVE_LINK_GUEST = "artifacts:liveLinkGuest";
    ARTIFACTS_PICK_ELEMENT = "artifacts:pickElement";
    ARTIFACTS_LIVE_LINK_ESCAPE = "artifacts:liveLinkEscape";
    ARTIFACTS_OPEN_SETTINGS = "artifacts:openSettings";
    ARTIFACTS_SETTINGS_REQUESTED = "artifacts:settingsRequested";
    ARTIFACTS_SAVE_DESIGN_GUIDE = "artifacts:saveDesignGuide";
    ARTIFACTS_DESIGN_GUIDE_CHANGED = "artifacts:designGuideChanged";
    TASK_MOVED_BY_MOBILE = "task:movedByMobile";
    TASK_MOVED_BY_AUTOMATION = "task:movedByAutomation";
    TASK_CHANGED_IN_OTHER_WINDOW = "task:changedInOtherWindow";
    WORKFLOW_COMPLETED = "workflow:completed";
    WORKFLOW_STALLED = "workflow:stalled";
    WORKFLOW_REOPEN_NOTICE = "workflow:reopenNotice";
    TASK_SPAWN_BLOCKED = "task:spawnBlocked";
    STOP_SCRIPT_FAILED = "task:stopScriptFailed";
    TASK_SPAWN_WARNING = "task:spawnWarning";
    TASK_AUTO_COMMAND_RESULT = "task:autoCommandResult";
    TASK_CONVERSATION_EXPIRED = "task:conversationExpired";
    TASK_TAKE_CONVERSATION_EXPIRED = "task:takeConversationExpired";
    TASK_SPAWN_PROGRESS = "task:spawnProgress";
    TASK_GET_SPAWN_PROGRESS = "task:getSpawnProgress";
    TASK_UPDATE_FROM_BASE = "task:updateFromBase";
    TASK_SET_RUNTIME_OVERRIDE = "task:setRuntimeOverride";
    TASK_RESOLVE_PR = "task:resolvePr";
    TASK_RESOLVE_ISSUE_LINK = "task:resolveIssueLink";
    TASK_PR_CHECKS = "task:prChecks";
    TASK_PR_SEND_CHECKS = "task:prSendChecks";
    TASK_SEND_BOARD_PROMPT = "task:sendBoardPrompt";
    TASK_CHANGES_COMMENT = "task:changesComment";
    TASK_SET_DETAIL_VIEW_STATE = "task:setDetailViewState";

    // Attachments
    ATTACHMENT_LIST = "attachment:list";
    ATTACHMENT_ADD = "attachment:add";
    ATTACHMENT_REMOVE = "attachment:remove";
    ATTACHMENT_GET_DATA_URL = "attachment:getDataUrl";
    ATTACHMENT_OPEN = "attachment:open";

    // Swimlanes
    SWIMLANE_LIST = "swimlane:list";
    SWIMLANE_CREATE = "swimlane:create";
    SWIMLANE_UPDATE = "swimlane:update";
    SWIMLANE_DELETE = "swimlane:delete";
    SWIMLANE_REORDER = "swimlane:reorder";
    SWIMLANE_UPDATED_BY_AGENT = "swimlane:updatedByAgent";

    // Column automations
    AUTOMATION_LIST = "automation:list";
    AUTOMATION_REPLACE_FOR_COLUMN = "automation:replaceForColumn";
    AUTOMATION_RUNS_FOR_TASK = "automation:runsForTask";
    /// Re-run ONE automation against the task's CURRENT state, writing a fresh run row.
    AUTOMATION_RUN_AGAIN = "automation:runAgain";
    /// Main -> renderer: one automation failed or was interrupted.
    AUTOMATION_RUN_FAILED = "automation:runFailed";
    /// Main -> renderer: runs left `running` by a quit were marked interrupted on project open.
    AUTOMATION_RUNS_INTERRUPTED = "automation:runsInterrupted";

    // Sessions
    SESSION_SPAWN = "session:spawn";
    SESSION_KILL = "session:kill";
    SESSION_RESIZE = "session:resize";
    /// The Reset terminal action: clear stuck terminal modes in place.
    SESSION_RESET_TERMINAL = "session:resetTerminal";
    /// The find bar's history view: an agent's whole conversation as terminal text, and back.
    SESSION_OPEN_HISTORY_VIEW = "session:openHistoryView";
    SESSION_CLOSE_HISTORY_VIEW = "session:closeHistoryView";
    SESSION_LIST = "session:list";
    SESSION_RESOLVE_LINK_PATHS = "session:resolveLinkPaths";
    SESSION_REVEAL_LINK_PATH = "session:revealLinkPath";
    SESSION_COPY_FILE_TO_HOST = "session:copyFileToHost";
    SESSION_GET_SCROLLBACK = "session:getScrollback";
    /// Renderer -> main (send): a renderer asks for its direct port to the pty host, at preload
    /// start.
    PTY_PORT_REQUEST = "pty:portRequest";
    /// Main -> renderer (`webContents.postMessage`, the port in `event.ports`): the renderer's port
    /// to the pty host, again after a host restart.
    PTY_PORT = "pty:port";
    SESSION_PTY_RESIZED = "session:ptyResized";
    SESSION_FIRST_OUTPUT = "session:firstOutput";
    SESSION_GET_FIRST_OUTPUT = "session:getFirstOutput";
    SESSION_EXIT = "session:exit";
    SESSION_USAGE = "session:usage";
    SESSION_GET_USAGE = "session:getUsage";
    SESSION_ACTIVITY = "session:activity";
    SESSION_GET_ACTIVITY = "session:getActivity";
    SESSION_GET_ACTIVITY_REASON = "session:getActivityReason";
    SESSION_GET_ACTIVITY_REASONS = "session:getActivityReasons";
    SESSION_GET_ACTIVITY_STATS = "session:getActivityStats";
    SESSION_EVENT = "session:event";
    SESSION_GET_EVENTS = "session:getEvents";
    SESSION_GET_EVENTS_CACHE = "session:getEventsCache";
    SESSION_MESSAGE_TRAIL = "session:messageTrail";
    SESSION_GET_MESSAGE_TRAILS = "session:getMessageTrails";
    SESSION_STATUS = "session:status";
    SESSION_REMOVED = "session:removed";
    SESSION_QUEUE_SNAPSHOT = "session:queueSnapshot";
    SESSION_QUEUE_CHANGED = "session:queueChanged";
    SESSION_SUSPEND = "session:suspend";
    SESSION_RESUME = "session:resume";
    SESSION_RESUME_ON_OPEN = "session:resumeOnOpen";
    SESSION_RECONCILE = "session:reconcile";
    SESSION_RESET = "session:reset";
    SESSION_IDLE_TIMEOUT = "session:idleTimeout";
    SESSION_GET_SUMMARY = "session:getSummary";
    SESSION_LIST_SUMMARIES = "session:listSummaries";
    SESSION_GET_TASK_REPORT = "session:getTaskReport";
    SESSION_GET_TASK_ROUTE = "session:getTaskRoute";
    SESSION_GET_TASK_LAST_MESSAGE = "session:getTaskLastMessage";
    SESSION_GET_TOOL_BREAKDOWN = "session:getToolBreakdown";
    SESSION_GET_TOOL_RESULT_TOKENS = "session:getToolResultTokens";
    SESSION_SPAWN_TRANSIENT = "session:spawnTransient";
    SESSION_KILL_TRANSIENT = "session:killTransient";
    SESSION_SET_TRANSIENT_BRANCH = "session:setTransientBranch";
    SESSION_RENAME_TRANSIENT = "session:renameTransient";
    SESSION_SEND_BOARD_PROMPT = "session:sendBoardPrompt";
    SESSION_SHELL_START = "session:shellStart";
    COMMAND_TERMINAL_HISTORY_LIST = "commandTerminalHistory:list";
    COMMAND_TERMINAL_HISTORY_RENAME = "commandTerminalHistory:rename";
    COMMAND_TERMINAL_HISTORY_REMOVE = "commandTerminalHistory:remove";
    COMMAND_TERMINAL_HISTORY_SEARCH = "commandTerminalHistory:search";
    COMMAND_TERMINAL_HISTORY_CHANGED = "commandTerminalHistory:changed";
    COMMAND_TERMINAL_RESTORE_WAIT = "commandTerminalRestore:wait";
    SESSION_SET_FOCUSED = "session:setFocused";
    SESSION_SET_MOUNTED = "session:setMounted";
    SESSION_NOTIFY_USER_INTERRUPT = "session:notifyUserInterrupt";
    SESSION_INJECT_SETTINGS = "session:injectSettings";

    // Usage stats
    USAGE_GET_DASHBOARD_STATS = "usage:getDashboardStats";

    // Config
    CONFIG_GET = "config:get";
    CONFIG_GET_GLOBAL = "config:getGlobal";
    CONFIG_SET = "config:set";
    CONFIG_SET_SYNC = "config:setSync";
    CONFIG_GET_PROJECT = "config:getProject";
    CONFIG_SET_PROJECT = "config:setProject";
    CONFIG_GET_PROJECT_BY_PATH = "config:getProjectByPath";
    CONFIG_SET_PROJECT_BY_PATH = "config:setProjectByPath";
    CONFIG_SYNC_DEFAULT_TO_PROJECTS = "config:syncDefaultToProjects";
    CONFIG_CHANGED = "config:changed";
    CONFIG_WRITE_FAILED = "config:writeFailed";

    // Keybindings
    KEYBINDINGS_PROBE_GLOBAL = "keybindings:probeGlobal";

    // Agent
    AGENT_LIST_COMMANDS = "agent:listCommands";
    AGENT_SUMMARIZE = "agent:summarize";

    // Agents
    AGENT_LIST = "agent:list";
    /// Push: an agent in use was read from its CLI, and differs from what the list showed.
    AGENT_LIST_CHANGED = "agent:listChanged";
    AGENT_PROBE_EXECUTION_SERVER = "agent:probeExecutionServer";

    // Handoffs
    HANDOFF_LIST = "handoff:list";

    // Shell
    SHELL_GET_AVAILABLE = "shell:getAvailable";
    SHELL_GET_DEFAULT = "shell:getDefault";

    // Shell utilities
    SHELL_OPEN_PATH = "shell:openPath";
    SHELL_OPEN_EXTERNAL = "shell:openExternal";
    SHELL_SHOW_ITEM_IN_FOLDER = "shell:showItemInFolder";
    SHELL_EXEC = "shell:exec";

    // Git
    GIT_DETECT = "git:detect";
    GIT_LIST_BRANCHES = "git:listBranches";
    GIT_RESOLVE_REF = "git:resolveRef";
    GIT_DIFF_FILES = "git:diffFiles";
    GIT_FILE_CONTENT = "git:fileContent";
    GIT_FILE_IMAGE = "git:fileImage";
    GIT_DIFF_SUBSCRIBE = "git:diffSubscribe";
    GIT_DIFF_UNSUBSCRIBE = "git:diffUnsubscribe";
    GIT_DIFF_CHANGED = "git:diffChanged";
    GIT_CHECK_PENDING_CHANGES = "git:checkPendingChanges";
    GIT_PREFETCH_REMOTES = "git:prefetchRemotes";
    GIT_BRANCH_SUMMARY = "git:branchSummary";
    GIT_WORK_STATE = "git:workState";
    GIT_PR_SIGN_INS_MISSING = "git:prSignInsMissing";
    GIT_WORKTREE_HEAD = "git:worktreeHead";
    GIT_COMMIT_GRAPH = "git:commitGraph";
    GIT_TASK_CHANGES = "git:taskChanges";
    GIT_FILE_HISTORY = "git:fileHistory";
    GIT_BLAME = "git:blame";
    GIT_COMMIT = "git:commit";
    GIT_PUSH = "git:push";
    GIT_PULL_PULL_REQUEST = "git:pullPullRequest";
    GIT_CREATE_PULL_REQUEST = "git:createPullRequest";
    GIT_DRAFT_TEXT = "git:draftText";
    GIT_STAGE_FILES = "git:stageFiles";
    GIT_FILE_SNAPSHOT = "git:fileSnapshot";
    GIT_DISCARD_FILE = "git:discardFile";

    // Dialog
    DIALOG_SELECT_FOLDER = "dialog:selectFolder";
    DIALOG_SELECT_FILE = "dialog:selectFile";

    // Window
    WINDOW_MINIMIZE = "window:minimize";
    WINDOW_MAXIMIZE = "window:maximize";
    WINDOW_CLOSE = "window:close";
    WINDOW_FLASH_FRAME = "window:flashFrame";
    WINDOW_IS_FOCUSED = "window:isFocused";
    WINDOW_CAPTURE_REGION = "window:captureRegion";

    // Pop-out windows
    POPOUT_OPEN = "popOut:open";
    POPOUT_CLOSE = "popOut:close";
    POPOUT_FOCUS = "popOut:focus";
    POPOUT_COMMAND_TERMINAL_REVEAL = "popOut:commandTerminalReveal";
    POPOUT_IS_OPEN = "popOut:isOpen";
    POPOUT_LIST_OPEN = "popOut:listOpen";
    POPOUT_CHANGED = "popOut:changed";
    POPOUT_ADOPT = "popOut:adopt";
    POPOUT_PREWARM = "popOut:prewarm";

    // Analytics
    TRACK_RENDERER_ERROR = "analytics:trackRendererError";
    TRACK_FEATURE_USED = "analytics:trackFeatureUsed";
    ANALYTICS_GET_CLIENT_ID = "analytics:getClientId";

    // App
    APP_GET_VERSION = "app:getVersion";
    APP_RESTART = "app:restart";

    // Notifications
    NOTIFICATION_SHOW = "notification:show";
    NOTIFICATION_CLICKED = "notification:clicked";
    NOTIFICATION_PICK_SOUND = "notification:pickSound";
    NOTIFICATION_READ_SOUND = "notification:readSound";
    NOTIFICATION_PLAY_SOUND = "notification:playSound";

    // Board Config
    BOARD_CONFIG_EXISTS = "boardConfig:exists";
    BOARD_CONFIG_EXPORT = "boardConfig:export";
    BOARD_CONFIG_APPLY = "boardConfig:apply";
    BOARD_CONFIG_CHANGED = "boardConfig:changed";
    BOARD_CONFIG_WARNINGS = "boardConfig:warnings";
    BOARD_CONFIG_GET_LAST_WARNINGS = "boardConfig:getLastWarnings";
    BOARD_CONFIG_GET_BOARD_PROFILES = "boardConfig:getBoardProfiles";
    BOARD_CONFIG_SET_BOARD_PROFILES = "boardConfig:setBoardProfiles";
    BOARD_CONFIG_BOARD_PROFILES_CHANGED = "boardConfig:boardProfilesChanged";
    BOARD_CONFIG_GET_SHORTCUTS = "boardConfig:getShortcuts";
    BOARD_CONFIG_SET_SHORTCUTS = "boardConfig:setShortcuts";
    BOARD_CONFIG_GET_PROMPTS = "boardConfig:getPrompts";
    BOARD_CONFIG_APPLY_PROMPT_CHANGE = "boardConfig:applyPromptChange";
    BOARD_CONFIG_PROMPTS_CHANGED = "boardConfig:promptsChanged";
    BOARD_CONFIG_LOCAL_APPLIED = "boardConfig:localApplied";
    BOARD_CONFIG_SET_DEFAULT_BASE_BRANCH = "boardConfig:setDefaultBaseBranch";
    BOARD_CONFIG_SET_STOP_SCRIPT = "boardConfig:setStopScript";

    // Mobile Bridge, machine-global
    MOBILE_GET_STATUS = "mobile:getStatus";
    MOBILE_START_PAIRING = "mobile:startPairing";
    MOBILE_CANCEL_PAIRING = "mobile:cancelPairing";
    MOBILE_LIST_DEVICES = "mobile:listDevices";
    MOBILE_REVOKE_DEVICE = "mobile:revokeDevice";
    MOBILE_RENAME_DEVICE = "mobile:renameDevice";
    MOBILE_SET_DEVICE_CAPABILITIES = "mobile:setDeviceCapabilities";
    MOBILE_TEST_RELAY = "mobile:testRelay";
    MOBILE_PAIRING_SAS = "mobile:pairingSas";
    MOBILE_PAIRING_CONFIRMED = "mobile:pairingConfirmed";
    MOBILE_PAIRING_ENDED = "mobile:pairingEnded";
    MOBILE_STATE_CHANGED = "mobile:stateChanged";
    MOBILE_GET_TERMINAL_STREAMS = "mobile:getTerminalStreams";
    MOBILE_TERMINAL_STREAMS_CHANGED = "mobile:terminalStreamsChanged";

    // SSH hosts
    SSH_DETECT_CLIENT = "ssh:detectClient";
    SSH_LIST_HOSTS = "ssh:listHosts";
    SSH_PROBE_HOST_KEY = "ssh:probeHostKey";
    SSH_LIST_CONFIG_HOSTS = "ssh:listConfigHosts";
    SSH_ADD_HOST = "ssh:addHost";
    SSH_REMOVE_HOST = "ssh:removeHost";
    SSH_CLEAR_HOST_DATA = "ssh:clearHostData";
    SSH_UPDATE_HOST = "ssh:updateHost";
    SSH_RECONNECT_HOST = "ssh:reconnectHost";
    SSH_HOST_PROGRAM = "ssh:hostProgram";
    SSH_CHECK_KEY_FILE = "ssh:checkKeyFile";
    SSH_PROBE_CHANGED_KEY = "ssh:probeChangedKey";
    SSH_TRUST_NEW_KEY = "ssh:trustNewKey";
    SSH_PROBE_REMOTE_FOLDER = "ssh:probeRemoteFolder";
    SSH_LIST_DIRECTORIES = "ssh:listDirectories";
    SSH_HOSTS_CHANGED = "ssh:hostsChanged";

    // Agent Monitor
    MONITOR_GET_SNAPSHOT = "monitor:getSnapshot";
    MONITOR_CHANGED = "monitor:changed";
    MONITOR_SUBSCRIBE = "monitor:subscribe";
    MONITOR_UNSUBSCRIBE = "monitor:unsubscribe";
    MONITOR_REVEAL_TASK = "monitor:revealTask";
    MONITOR_GET_TASK_DETAIL = "monitor:getTaskDetail";
    MONITOR_PEEK = "monitor:peek";
    MONITOR_SET_PEEK_SUBSCRIBED = "monitor:setPeekSubscribed";

    // Task-detail ownership
    /// Ask main where this task's detail should open.
    DETAIL_REQUEST_OPEN = "detail:requestOpen";
    /// Main tells a surface to mount this task's detail.
    DETAIL_OPEN_HERE = "detail:openHere";
    /// Main tells the PREVIOUS holder to let go, because another surface took it.
    DETAIL_CLOSE_HERE = "detail:closeHere";
    /// A host reports the COMPLETE set of task details it currently has mounted.
    DETAIL_SYNC_OWNED = "detail:syncOwned";
    /// Main tells each renderer which task details are held by a DIFFERENT renderer.
    DETAIL_REMOTE_OWNERS = "detail:remoteOwners";

    // Backlog
    BACKLOG_LIST = "backlog:list";
    BACKLOG_CREATE = "backlog:create";
    BACKLOG_UPDATE = "backlog:update";
    BACKLOG_DELETE = "backlog:delete";
    BACKLOG_REORDER = "backlog:reorder";
    BACKLOG_BULK_DELETE = "backlog:bulk-delete";
    BACKLOG_PROMOTE = "backlog:promote";
    BACKLOG_DEMOTE = "backlog:demote";
    BACKLOG_RENAME_LABEL = "backlog:renameLabel";
    BACKLOG_DELETE_LABEL = "backlog:deleteLabel";
    BACKLOG_REMAP_PRIORITIES = "backlog:remapPriorities";
    BACKLOG_CHANGED_BY_AGENT = "backlog:changedByAgent";
    BACKLOG_LABEL_COLORS_CHANGED = "backlog:labelColorsChanged";

    // Backlog Import
    BACKLOG_IMPORT_CHECK_CLI = "backlog:importCheckCli";
    BACKLOG_IMPORT_GET_CACHED = "backlog:importGetCached";
    BACKLOG_IMPORT_RECONCILE = "backlog:importReconcile";
    BACKLOG_IMPORT_EXECUTE = "backlog:importExecute";
    BACKLOG_IMPORT_SOURCES_LIST = "backlog:importSourcesList";
    BACKLOG_IMPORT_SOURCES_ADD = "backlog:importSourcesAdd";
    BACKLOG_IMPORT_SOURCES_REMOVE = "backlog:importSourcesRemove";
    BACKLOG_IMPORT_SOURCES_UPDATE = "backlog:importSourcesUpdate";

    // Board Auth
    BOARDS_JIRA_AUTH_STATUS = "boards:jira:authStatus";
    BOARDS_JIRA_DETECT_SITE = "boards:jira:detectSite";
    BOARDS_JIRA_CONNECT = "boards:jira:connect";
    BOARDS_JIRA_SIGN_IN = "boards:jira:signIn";
    BOARDS_JIRA_REOPEN_SIGN_IN = "boards:jira:reopenSignIn";
    BOARDS_JIRA_CANCEL_SIGN_IN = "boards:jira:cancelSignIn";

    // Board Auth
    BOARDS_ASANA_AUTH_STATUS = "boards:asana:authStatus";
    BOARDS_ASANA_SET_PAT = "boards:asana:setPat";
    BOARDS_ASANA_CLEAR_CREDENTIAL = "boards:asana:clearCredential";

    // Board Auth
    BOARDS_LINEAR_AUTH_STATUS = "boards:linear:authStatus";
    BOARDS_LINEAR_SET_API_KEY = "boards:linear:setApiKey";
    BOARDS_LINEAR_SIGN_IN = "boards:linear:signIn";
    BOARDS_LINEAR_REOPEN_SIGN_IN = "boards:linear:reopenSignIn";
    BOARDS_LINEAR_CANCEL_SIGN_IN = "boards:linear:cancelSignIn";
    BOARDS_LINEAR_LIST_TEAMS = "boards:linear:listTeams";

    // Board Auth
    BOARDS_TRELLO_AUTH_STATUS = "boards:trello:authStatus";
    BOARDS_TRELLO_CONNECT = "boards:trello:connect";
    BOARDS_TRELLO_OPEN_APPROVAL = "boards:trello:openApproval";
    BOARDS_TRELLO_SIGN_IN = "boards:trello:signIn";
    BOARDS_TRELLO_REOPEN_SIGN_IN = "boards:trello:reopenSignIn";
    BOARDS_TRELLO_CANCEL_SIGN_IN = "boards:trello:cancelSignIn";
    BOARDS_TRELLO_LIST_BOARDS = "boards:trello:listBoards";
    BOARDS_TRELLO_CLEAR_CREDENTIAL = "boards:trello:clearCredential";

    // Board Auth
    BOARDS_GITLAB_AUTH_STATUS = "boards:gitlab:authStatus";
    BOARDS_GITLAB_DETECT_SERVER = "boards:gitlab:detectServer";
    BOARDS_GITLAB_CONNECT_TOKEN = "boards:gitlab:connectToken";
    BOARDS_GITLAB_SIGN_IN = "boards:gitlab:signIn";
    BOARDS_GITLAB_REOPEN_SIGN_IN = "boards:gitlab:reopenSignIn";
    BOARDS_GITLAB_CANCEL_SIGN_IN = "boards:gitlab:cancelSignIn";

    // Board Auth
    BOARDS_BITBUCKET_AUTH_STATUS = "boards:bitbucket:authStatus";
    BOARDS_BITBUCKET_DETECT_SERVER = "boards:bitbucket:detectServer";
    BOARDS_BITBUCKET_CONNECT_TOKEN = "boards:bitbucket:connectToken";
    BOARDS_BITBUCKET_SIGN_IN = "boards:bitbucket:signIn";
    BOARDS_BITBUCKET_REOPEN_SIGN_IN = "boards:bitbucket:reopenSignIn";
    BOARDS_BITBUCKET_CANCEL_SIGN_IN = "boards:bitbucket:cancelSignIn";

    // Backlog Attachments
    BACKLOG_ATTACHMENT_LIST = "backlogAttachment:list";
    BACKLOG_ATTACHMENT_ADD = "backlogAttachment:add";
    BACKLOG_ATTACHMENT_REMOVE = "backlogAttachment:remove";
    BACKLOG_ATTACHMENT_GET_DATA_URL = "backlogAttachment:getDataUrl";
    BACKLOG_ATTACHMENT_OPEN = "backlogAttachment:open";

    // Workflows
    WORKFLOW_LIST = "workflow:list";
    WORKFLOW_LIST_ALL = "workflow:listAll";
    WORKFLOW_LIST_SUPERSESSIONS = "workflow:listSupersessions";
    WORKFLOW_GET = "workflow:get";
    WORKFLOW_CREATE = "workflow:create";
    WORKFLOW_RENAME = "workflow:rename";
    WORKFLOW_SET_TASK_PLAN_APPROVAL = "workflow:setTaskPlanApproval";
    WORKFLOW_DELETE = "workflow:delete";
    WORKFLOW_START = "workflow:start";
    WORKFLOW_PAUSE = "workflow:pause";
    WORKFLOW_RESUME = "workflow:resume";
    WORKFLOW_ADD_TASK = "workflow:addTask";
    WORKFLOW_UPDATE_TASK = "workflow:updateTask";
    WORKFLOW_REMOVE_TASK = "workflow:removeTask";
    WORKFLOW_SET_LINK = "workflow:setLink";
    WORKFLOW_LIST_JOIN_CANDIDATES = "workflow:listJoinCandidates";
    WORKFLOW_ADD_CARD_BLOCKER = "workflow:addCardBlocker";
    WORKFLOW_SET_ROUTE = "workflow:setRoute";
    WORKFLOW_SET_WAIT = "workflow:setWait";
    WORKFLOW_SET_POSITIONS = "workflow:setPositions";
    WORKFLOW_AGENT_OPEN = "workflow:agentOpen";
    WORKFLOW_AGENT_RESUME = "workflow:agentResume";
    WORKFLOW_AGENT_PAUSE = "workflow:agentPause";
    WORKFLOW_CHANGED = "workflow:changed";

    // Clipboard
    CLIPBOARD_READ_IMAGE = "clipboard:readImage";
    CLIPBOARD_SAVE_IMAGE = "clipboard:saveImage";
    CLIPBOARD_READ_SAVED_IMAGE = "clipboard:readSavedImage";
    CLIPBOARD_WRITE_TEXT = "clipboard:writeText";

    // Browser pane
    BROWSER_CAPTURE_SEND = "browser:captureSend";
    BROWSER_ANNOTATIONS_LOAD = "browser:annotationsLoad";
    BROWSER_ANNOTATIONS_SAVE = "browser:annotationsSave";
    BROWSER_ANNOTATIONS_SAVE_CAPTURE = "browser:annotationsSaveCapture";
    BROWSER_ANNOTATIONS_DISCARD = "browser:annotationsDiscard";
    BROWSER_URL_GET = "browser:urlGet";
    BROWSER_URL_SET_TASK = "browser:urlSetTask";
    BROWSER_URL_CLEAR_TASK = "browser:urlClearTask";
    BROWSER_CLEAR_STORAGE = "browser:clearStorage";
    BROWSER_JAR_ENSURE = "browser:jarEnsure";
    BROWSER_ZOOM_CHANGED = "browser:zoomChanged";
    BROWSER_PANE_REGISTER = "browser:paneRegister";
    BROWSER_PANE_UNREGISTER = "browser:paneUnregister";
    BROWSER_PANE_USER_CLOSE = "browser:paneUserClose";
    BROWSER_PANE_VISIBILITY = "browser:paneVisibility";
    BROWSER_PANE_OPEN_REQUEST = "browser:paneOpenRequest";
    BROWSER_PANE_CLOSE_REQUEST = "browser:paneCloseRequest";
    BROWSER_POP_OUT_NAVIGATE = "browser:popOutNavigate";
    BROWSER_NAVIGATE_REQUEST = "browser:navigateRequest";
    BROWSER_AGENT_INPUT = "browser:agentInput";
    BROWSER_AGENT_INPUT_ARMED = "browser:agentInputArmed";
    BROWSER_VIEWPORT_OVERRIDE = "browser:viewportOverride";
    BROWSER_VIEWPORT_CLEAR = "browser:viewportClear";
    BROWSER_PANE_WIDGET_SIZE = "browser:paneWidgetSize";
    BROWSER_VIEWPORT_GET = "browser:viewportGet";
    BROWSER_OFFSCREEN_SURFACES = "browser:offscreenSurfaces";
    BROWSER_OFFSCREEN_SURFACES_GET = "browser:offscreenSurfacesGet";
    BROWSER_CRASHED_SURFACES = "browser:crashedSurfaces";
    BROWSER_CRASHED_SURFACES_GET = "browser:crashedSurfacesGet";
    BROWSER_OFFSCREEN_CLOSE = "browser:offscreenClose";
    BROWSER_COMMAND_TERMINAL_STATE_GET = "browser:commandTerminalStateGet";
    BROWSER_COMMAND_TERMINAL_STATE_SET = "browser:commandTerminalStateSet";
    BROWSER_DOWNLOAD_DONE = "browser:downloadDone";
    BROWSER_USER_KEY_DURING_DRIVE = "browser:userKeyDuringDrive";
    BROWSER_PANE_SHORTCUT = "browser:paneShortcut";
    BROWSER_GUEST_MOUSE_BUTTON = "browser:guestMouseButton";

    // Updater
    UPDATE_GET_STATUS = "updater:getStatus";
    UPDATE_CHECK = "updater:check";
    UPDATE_INSTALL = "updater:install";
    UPDATE_CANCEL_INSTALL = "updater:cancelInstall";
    UPDATE_RELEASE_HISTORY = "updater:releaseHistory";
    UPDATE_STATUS = "updater:status";

    // Leftover processes
    LEFTOVER_PROCESSES_REPORT = "leftoverProcesses:report";
    LEFTOVER_PROCESSES_STOP = "leftoverProcesses:stop";
    LEFTOVER_PROCESSES_STOP_SETTLED = "leftoverProcesses:stopSettled";
    LEFTOVER_PROCESSES_CHECK = "leftoverProcesses:check";

    // Agent accounts
    ACCOUNTS_LIST = "accounts:list";
    ACCOUNTS_START_LOGIN = "accounts:startLogin";
    ACCOUNTS_LOGIN_BACKLOG = "accounts:loginBacklog";
    ACCOUNTS_LOGIN_INPUT = "accounts:loginInput";
    ACCOUNTS_LOGIN_RESIZE = "accounts:loginResize";
    ACCOUNTS_CANCEL_LOGIN = "accounts:cancelLogin";
    ACCOUNTS_LOGIN_OUTPUT = "accounts:loginOutput";
    ACCOUNTS_LOGIN_ENDED = "accounts:loginEnded";
    ACCOUNTS_ADD_KEY_FILE = "accounts:addKeyFile";
    ACCOUNTS_REMOVE = "accounts:remove";
    ACCOUNTS_REORDER = "accounts:reorder";
    ACCOUNTS_SWITCH_TO = "accounts:switchTo";
    ACCOUNTS_REFRESH_USAGE = "accounts:refreshUsage";
    ACCOUNTS_CHECK_PLAN = "accounts:checkPlan";
    ACCOUNTS_CHANGED = "accounts:changed";
    ACCOUNTS_SWITCHED = "accounts:switched";
    ACCOUNTS_ALL_FULL = "accounts:allFull";
    ACCOUNTS_FOLLOWING = "accounts:following";

    // How this launch is rendering, and whether the user still needs telling
    GPU_HEALTH_STATUS = "gpuHealth:status";
    GPU_HEALTH_SET_ACCELERATION = "gpuHealth:setAccelerationAndRestart";

    // The one notice after a crash whose report Sentry accepted
    CRASH_NOTICE_TAKE = "crashNotice:take";
    CRASH_NOTICE_READY = "crashNotice:ready";

    // Display language
    LANGUAGE_GET_INFO = "language:getInfo";
    LANGUAGE_SET_AND_RESTART = "language:setAndRestart";

    // Announcements
    ANNOUNCEMENTS_GET_HISTORY = "announcements:getHistory";
    ANNOUNCEMENTS_MARK_READ = "announcements:markRead";
    ANNOUNCEMENTS_CHANGED = "announcements:changed";

    // MCP server
    MCP_SERVER_CHECK_CONNECTION = "mcpServer:checkConnection";
    MCP_SERVER_CONNECTION_FAILED = "mcpServer:connectionFailed";

    // Search
    SEARCH_EVERYTHING = "search:everything";

    // Conversation viewer
    TRANSCRIPT_GET = "transcript:get";
    TRANSCRIPT_LIST_SESSIONS = "transcript:listSessions";
    TRANSCRIPT_PAGE = "transcript:page";
    TRANSCRIPT_LOCATE = "transcript:locate";
    TRANSCRIPT_TIMELINE = "transcript:timeline";

    // Conversation-memory semantic-layer status
    KNOWLEDGE_GRAPH_STATUS = "knowledgeGraph:status";
    KNOWLEDGE_GRAPH_PREWARM = "knowledgeGraph:prewarm";
    /// Fire-and-forget: a chat's warm answering session is no longer needed.
    KNOWLEDGE_GRAPH_END_CHAT = "knowledgeGraph:graphEndChat";
    KNOWLEDGE_GRAPH_REBUILD_INDEX = "knowledgeGraph:rebuildIndex";
    KNOWLEDGE_GRAPH_REBUILD_PLAN = "knowledgeGraph:rebuildPlan";
    KNOWLEDGE_GRAPH_TASK_SUMMARY = "knowledgeGraph:taskSummary";
    /// Cheap read of the cached Knowledge Graph projection plus its coverage and index counts.
    KNOWLEDGE_GRAPH_SNAPSHOT = "knowledgeGraph:graphSnapshot";
    /// Every project with its indexed conversation count, for the Knowledge Graph's Projects
    /// picker.
    KNOWLEDGE_GRAPH_PROJECTS = "knowledgeGraph:graphProjects";
    /// Ask for a background refresh of one project's projection.
    KNOWLEDGE_GRAPH_REFRESH = "knowledgeGraph:graphRefresh";
    /// Push: a projection pass finished for a project.
    KNOWLEDGE_GRAPH_CHANGED = "knowledgeGraph:graphChanged";
    /// Push: a first build's progress, `(projectId, KnowledgeGraphBuildProgress)`, throttled.
    KNOWLEDGE_GRAPH_BUILD_PROGRESS = "knowledgeGraph:graphBuildProgress";
    KNOWLEDGE_GRAPH_ANSWER = "knowledgeGraph:graphAnswer";
    /// Push: progress on an answer in flight - text as the agent writes it, a tool call as it
    /// starts, and a terminal `done`.
    KNOWLEDGE_GRAPH_ANSWER_STREAM = "knowledgeGraph:graphAnswerStream";

    // Diagnostics
    CRASH_REPORT = "diagnostics:crashReport";

    // Dictation
    TRANSCRIBE_START = "transcribe:start";
    TRANSCRIBE_STOP = "transcribe:stop";
    TRANSCRIBE_CANCEL = "transcribe:cancel";
    TRANSCRIBE_COMMIT = "transcribe:commit";
    TRANSCRIBE_SUBMIT = "transcribe:submit";
    TRANSCRIBE_GET_INFO = "transcribe:getInfo";
    TRANSCRIBE_PARTIAL = "transcribe:partial";
    TRANSCRIBE_FINAL = "transcribe:final";
    TRANSCRIBE_AUDIO_CHUNK = "transcribe:audioChunk";
    TRANSCRIBE_REQUEST_MIC = "transcribe:requestMic";
    TRANSCRIBE_MODEL_PROGRESS = "transcribe:modelProgress";
    TRANSCRIBE_DOWNLOAD_MODEL = "transcribe:downloadModel";
    TRANSCRIBE_LIVE_WRITE = "transcribe:liveWrite";
    TRANSCRIBE_PREWARM = "transcribe:prewarm";
    TRANSCRIBE_HOLD_TRACE = "transcribe:holdTrace";
    TRANSCRIBE_WINDOW_BLUR = "transcribe:windowBlur";
}

/// Starts the error for a registered project whose folder is gone. The window looks for it anywhere in the
/// message, and offers to locate the folder.
pub const PROJECT_PATH_MISSING_PREFIX: &str = "PROJECT_PATH_MISSING:";

/// Starts the error for a project id the index does not hold. The window then reads the project list again.
pub const PROJECT_NOT_FOUND_PREFIX: &str = "PROJECT_NOT_FOUND:";

/// Starts the error for a project that is asked for while it is being deleted. The window says so, and keeps its list.
pub const PROJECT_BEING_DELETED_PREFIX: &str = "PROJECT_BEING_DELETED:";

/// Starts the error for a folder being added that cannot hold `.kangentic`. The window shows its own
/// sentence, and the text after the prefix is for the log.
pub const PROJECT_FOLDER_NOT_WRITABLE_PREFIX: &str = "PROJECT_FOLDER_NOT_WRITABLE:";
