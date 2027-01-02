//! Every message, by the part of the app it belongs to.

use indexmap::IndexMap;
use kangentic_shared_types::*;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::pty_port::ScrollbackReply;

super::messages! {
    /// Only a build with the tools for developers asks and answers these. They are written here for every build, because a
    /// switch in this crate would compile all that use it twice.
    pub mod dev ("dev") {
        calls {
            Invoke CreateEphemeralProject "createEphemeralProject" = DEV_CREATE_EPHEMERAL_PROJECT {} -> Project;
            Invoke SeedGitChanges "seedGitChanges" = DEV_SEED_GIT_CHANGES {
                target_paths: Vec<String>,
            } -> DevSeedGitChangesResult;
            Invoke SeedLargeConversation "seedLargeConversation" = DEV_SEED_LARGE_CONVERSATION {
                count: Number,
            } -> DevSeedLargeConversationResult;
            Invoke SeedUsageData "seedUsageData" = DEV_SEED_USAGE_DATA {
                days: Number,
            } -> DevSeedUsageDataResult;
            Invoke SeedArtifacts "seedArtifacts" = DEV_SEED_ARTIFACTS {
                project_id: String, task_id: String,
            } -> DevSeedArtifactsResult;
            Invoke SimulateLowMemory "simulateLowMemory" = DEV_SIMULATE_LOW_MEMORY { on: bool } -> ();
            Invoke SeedKnowledgeGraph "seedKnowledgeGraph" = DEV_SEED_KNOWLEDGE_GRAPH {
                options: DevSeedKnowledgeGraphOptions,
            } -> DevSeedKnowledgeGraphResult;
            Invoke SeedKnowledgeGraphReal "seedKnowledgeGraphReal" = DEV_SEED_KNOWLEDGE_GRAPH_REAL {
                options: DevSeedKnowledgeGraphRealOptions,
            } -> DevSeedKnowledgeGraphRealResult;
            Invoke SeedKnowledgeGraphDemo "seedKnowledgeGraphDemo" = DEV_SEED_KNOWLEDGE_GRAPH_DEMO {
                plan: DevSeedKnowledgeGraphDemoPlan,
            } -> DevSeedKnowledgeGraphDemoResult;
        }
    }

    pub mod projects ("projects") {
        calls {
            Invoke List "list" = PROJECT_LIST {} -> Vec<Project>;
            Invoke Create "create" = PROJECT_CREATE { input: ProjectCreateInput } -> Project;
            Invoke Delete "delete" = PROJECT_DELETE { id: String } -> ProjectDeleteResult;
            Invoke Open "open" = PROJECT_OPEN { id: String } -> ();
            Invoke GetCurrent "getCurrent" = PROJECT_GET_CURRENT {} -> Option<Project>;
            Invoke OpenByPath "openByPath" = PROJECT_OPEN_BY_PATH {
                path: String, overrides: Option<ProjectOpenByPathOverrides>,
            } -> Project;
            Invoke ProbePath "probePath" = PROJECT_PROBE_PATH { path: String } -> ProjectPathProbe;
            Invoke EnsureGit "ensureGit" = PROJECT_ENSURE_GIT { path: String } -> ProjectEnsureGitResult;
            Invoke SearchEntries "searchEntries" = PROJECT_SEARCH_ENTRIES {
                input: ProjectSearchEntriesInput,
            } -> ProjectSearchEntriesResult;
            Invoke Rename "rename" = PROJECT_RENAME { id: String, name: String } -> Project;
            Invoke SetDefaultAgent "setDefaultAgent" = PROJECT_SET_DEFAULT_AGENT {
                id: String, agent_name: String,
            } -> Project;
            Invoke SetDefaultModel "setDefaultModel" = PROJECT_SET_DEFAULT_MODEL {
                id: String, model: Option<String>,
            } -> Project;
            Invoke SetDefaultEffort "setDefaultEffort" = PROJECT_SET_DEFAULT_EFFORT {
                id: String, effort: Option<String>,
            } -> Project;
            Invoke Reorder "reorder" = PROJECT_REORDER { ids: Vec<String> } -> ();
            Invoke SetGroup "setGroup" = PROJECT_SET_GROUP {
                project_id: String, group_id: Option<String>,
            } -> ();
            Invoke Relocate "relocate" = PROJECT_RELOCATE {
                id: String, new_path: String, options: Option<ProjectRelocateOptions>,
            } -> ProjectRelocateResult;
            Invoke PausedTasks "pausedTasks" = PROJECT_PAUSED_TASKS {} -> PausedTasksByProject;
        }
        pushes {
            OnMoveProgress "onMoveProgress" = PROJECT_MOVE_PROGRESS { progress: ProjectMoveProgress };
            OnAutoOpened "onAutoOpened" = PROJECT_AUTO_OPENED { project: Project };
            OnPathMissing "onPathMissing" = PROJECT_PATH_MISSING { project: Project };
            OnListChanged "onListChanged" = PROJECT_LIST_CHANGED {};
            OnPausedTasksChanged "onPausedTasksChanged" = PROJECT_PAUSED_TASKS_CHANGED {
                paused_tasks: PausedTasksByProject,
            };
        }
    }

    pub mod project_boards ("projectBoards") {
        calls {
            Invoke List "list" = PROJECT_BOARDS_LIST {} -> BoardsByProject;
            Invoke Create "create" = PROJECT_BOARDS_CREATE {
                project_id: String, input: ProjectBoardCreateInput,
            } -> CreatedProjectBoard;
            Invoke Rename "rename" = PROJECT_BOARDS_RENAME {
                project_id: String, board_id: String, name: String,
            } -> RenamedProjectBoard;
            Invoke Reorder "reorder" = PROJECT_BOARDS_REORDER {
                project_id: String, board_ids: Vec<String>,
            } -> ReorderedProjectBoards;
            Invoke Delete "delete" = PROJECT_BOARDS_DELETE {
                project_id: String, board_id: String,
            } -> ProjectBoardDeleteResult;
        }
        pushes {
            OnChanged "onChanged" = PROJECT_BOARDS_CHANGED { boards: BoardsByProject };
        }
    }

    pub mod project_groups ("projectGroups") {
        calls {
            Invoke List "list" = PROJECT_GROUP_LIST {} -> Vec<ProjectGroup>;
            Invoke Create "create" = PROJECT_GROUP_CREATE { input: ProjectGroupCreateInput } -> ProjectGroup;
            Invoke Update "update" = PROJECT_GROUP_UPDATE { id: String, name: String } -> ProjectGroup;
            Invoke Delete "delete" = PROJECT_GROUP_DELETE { id: String } -> ();
            Invoke Reorder "reorder" = PROJECT_GROUP_REORDER { ids: Vec<String> } -> ();
            Invoke SetCollapsed "setCollapsed" = PROJECT_GROUP_SET_COLLAPSED {
                id: String, collapsed: bool,
            } -> ();
        }
    }

    pub mod tasks ("tasks") {
        calls {
            Invoke List "list" = TASK_LIST { swimlane_id: Option<String> } -> Vec<Task>;
            Invoke Create "create" = TASK_CREATE {
                input: TaskCreateInput, project_id: Option<String>,
            } -> Task;
            Invoke Update "update" = TASK_UPDATE {
                input: TaskUpdateInput, project_id: Option<String>,
            } -> Task;
            Invoke Delete "delete" = TASK_DELETE { id: String, project_id: Option<String> } -> ();
            Invoke Move "move" = TASK_MOVE { input: TaskMoveInput, project_id: Option<String> } -> ();
            Invoke ListArchived "listArchived" = TASK_LIST_ARCHIVED {} -> Vec<Task>;
            Invoke ListArchivedPreview "listArchivedPreview" = TASK_LIST_ARCHIVED_PREVIEW {
                limit: Number,
            } -> BoardArchivedPreview;
            Invoke Unarchive "unarchive" = TASK_UNARCHIVE {
                input: TaskUnarchiveInput, project_id: Option<String>,
            } -> Task;
            Invoke BulkDelete "bulkDelete" = TASK_BULK_DELETE {
                ids: Vec<String>, project_id: Option<String>,
            } -> TaskBulkDeleteResult;
            Invoke BulkUnarchive "bulkUnarchive" = TASK_BULK_UNARCHIVE {
                ids: Vec<String>, target_swimlane_id: String, project_id: Option<String>,
            } -> ();
            Invoke SwitchBranch "switchBranch" = TASK_SWITCH_BRANCH {
                input: TaskSwitchBranchInput, project_id: Option<String>,
            } -> Task;
            Invoke UpdateFromBase "updateFromBase" = TASK_UPDATE_FROM_BASE {
                input: TaskUpdateFromBaseInput, project_id: Option<String>,
            } -> TaskUpdateFromBaseResult;
            Invoke SetRuntimeOverride "setRuntimeOverride" = TASK_SET_RUNTIME_OVERRIDE {
                input: TaskSetRuntimeOverrideInput, project_id: Option<String>,
            } -> TaskSetRuntimeOverrideResult;
            Invoke ResolvePr "resolvePr" = TASK_RESOLVE_PR {
                task_id: String, project_id: Option<String>,
            } -> TaskResolvePrResult;
            Invoke ResolveIssueLink "resolveIssueLink" = TASK_RESOLVE_ISSUE_LINK {
                text: String, project_id: Option<String>, task_id: Option<String>,
            } -> ResolveIssueLinkResult;
            Invoke ListPrChecks "listPrChecks" = TASK_PR_CHECKS {
                task_id: String, project_id: Option<String>,
            } -> Option<PRChecks>;
            Invoke SendPrChecks "sendPrChecks" = TASK_PR_SEND_CHECKS {
                task_id: String, project_id: Option<String>,
            } -> PrChecksSendResult;
            Invoke SendChangesComment "sendChangesComment" = TASK_CHANGES_COMMENT {
                task_id: String, input: ChangesCommentInput, project_id: Option<String>,
            } -> ChangesCommentResult;
            Invoke SendBoardPrompt "sendBoardPrompt" = TASK_SEND_BOARD_PROMPT {
                task_id: String, prompt_id: String, project_id: Option<String>,
            } -> BoardPromptSendResult;
            Invoke SetDetailViewState "setDetailViewState" = TASK_SET_DETAIL_VIEW_STATE {
                task_id: String, state: Option<TaskDetailViewState>, project_id: Option<String>,
            } -> ();
            Invoke TakeConversationExpired "takeConversationExpired" = TASK_TAKE_CONVERSATION_EXPIRED {
                project_id: String,
            } -> Vec<ConversationExpiredNotice>;
            Invoke GetSpawnProgress "getSpawnProgress" = TASK_GET_SPAWN_PROGRESS {} -> IndexMap<String, String>;
        }
        pushes {
            OnAutoMoved "onAutoMoved" = TASK_AUTO_MOVED {
                task_id: String, target_swimlane_id: String, task_title: String, project_id: Option<String>,
            };
            OnSpawnBlocked "onSpawnBlocked" = TASK_SPAWN_BLOCKED {
                task_id: String, task_title: String, message: String, project_id: Option<String>,
            };
            OnStopScriptFailed "onStopScriptFailed" = STOP_SCRIPT_FAILED { event: StopScriptFailedEvent };
            OnSpawnWarning "onSpawnWarning" = TASK_SPAWN_WARNING {
                task_id: String, message: String, project_id: Option<String>, kind: Option<SpawnWarningKind>,
            };
            OnAutoCommandResult "onAutoCommandResult" = TASK_AUTO_COMMAND_RESULT {
                result: AutoCommandResultNotice,
            };
            OnConversationExpired "onConversationExpired" = TASK_CONVERSATION_EXPIRED {
                notice: ConversationExpiredNotice,
            };
            OnCreatedByAgent "onCreatedByAgent" = TASK_CREATED_BY_AGENT {
                task_id: String, task_title: String, column_name: String, project_id: Option<String>,
            };
            OnUpdatedByAgent "onUpdatedByAgent" = TASK_UPDATED_BY_AGENT {
                task_id: String, task_title: String, project_id: Option<String>,
            };
            OnDeletedByAgent "onDeletedByAgent" = TASK_DELETED_BY_AGENT {
                task_id: String, task_title: String, project_id: Option<String>,
            };
            OnSessionResync "onSessionResync" = TASK_SESSION_RESYNC { project_id: Option<String> };
            OnPrLinkChanged "onPrLinkChanged" = TASK_PR_LINK_CHANGED { project_id: Option<String> };
            OnMovedByMobile "onMovedByMobile" = TASK_MOVED_BY_MOBILE { project_id: Option<String> };
            OnMovedByAutomation "onMovedByAutomation" = TASK_MOVED_BY_AUTOMATION {
                project_id: Option<String>,
            };
            OnChangedInOtherWindow "onChangedInOtherWindow" = TASK_CHANGED_IN_OTHER_WINDOW {
                project_id: Option<String>,
            };
            OnWorkflowCompleted "onWorkflowCompleted" = WORKFLOW_COMPLETED { event: WorkflowCompletedEvent };
            OnWorkflowStalled "onWorkflowStalled" = WORKFLOW_STALLED { event: WorkflowStalledEvent };
            OnWorkflowReopenNotice "onWorkflowReopenNotice" = WORKFLOW_REOPEN_NOTICE {
                event: WorkflowReopenNoticeEvent,
            };
            OnSpawnProgress "onSpawnProgress" = TASK_SPAWN_PROGRESS {
                task_id: String, label: Option<String>,
            };
            OnBulkDeleteProgress "onBulkDeleteProgress" = TASK_BULK_DELETE_PROGRESS {
                progress: TaskBulkDeleteProgress,
            };
        }
    }

    pub mod local_artifacts ("localArtifacts") {
        calls {
            Invoke List "list" = ARTIFACTS_LIST { task_id: String, project_id: String } -> Vec<LocalArtifact>;
            Invoke Urls "urls" = ARTIFACTS_URLS {
                task_id: String, artifact_id: String, project_id: String,
            } -> LocalArtifactUrls;
            Invoke DeleteVersion "deleteVersion" = ARTIFACTS_DELETE_VERSION {
                task_id: String, artifact_id: String, version: Number, project_id: String,
            } -> ();
            Invoke DeletePreviousVersions "deletePreviousVersions" = ARTIFACTS_DELETE_PREVIOUS_VERSIONS {
                task_id: String, artifact_id: String, version: Number, project_id: String,
            } -> ();
            Invoke Delete "delete" = ARTIFACTS_DELETE {
                task_id: String, artifact_id: String, project_id: String,
            } -> ();
            Invoke NewCanvas "newCanvas" = ARTIFACTS_NEW_CANVAS {
                task_id: String, project_id: String,
            } -> LocalArtifact;
            Invoke Still "still" = ARTIFACTS_STILL {
                task_id: String, artifact_id: String, project_id: String, version: Option<ViewerVersionRef>,
            } -> Option<String>;
            Invoke CopyPicture "copyPicture" = ARTIFACTS_COPY_PICTURE {
                task_id: String, artifact_id: String, project_id: String, version: ViewerVersionRef,
                board: Number, crop: Option<LocalArtifactsCopyPictureCrop>,
            } -> bool;
            Invoke Send "send" = ARTIFACTS_SEND {
                task_id: String, input: ArtifactSendInput, project_id: String,
            } -> ArtifactSendResult;
            Invoke WarmAgent "warmAgent" = ARTIFACTS_WARM_AGENT { task_id: String, project_id: String } -> ();
            Invoke Publish "publish" = ARTIFACTS_PUBLISH {
                task_id: String, artifact_id: String, version: Number, project_id: String,
            } -> ();
            Invoke Publishing "publishing" = ARTIFACTS_PUBLISHING {
                task_id: String, project_id: String,
            } -> Vec<ArtifactPublishing>;
            Invoke ShowPublishButtons "showPublishButtons" = ARTIFACTS_SHOW_PUBLISH_BUTTONS {
                keys: Vec<String>,
            } -> ();
            Invoke ImportFile "importFile" = ARTIFACTS_IMPORT_FILE {
                task_id: String, input: ArtifactImportFileInput, project_id: String,
            } -> LocalArtifact;
            Invoke CancelImport "cancelImport" = ARTIFACTS_CANCEL_IMPORT {
                import_id: String, project_id: String,
            } -> ();
            Invoke SnapshotOriginal "snapshotOriginal" = ARTIFACTS_SNAPSHOT_ORIGINAL {
                task_id: String, url: String, project_id: String,
            } -> ArtifactLinkCopy;
            Invoke RetakeOriginal "retakeOriginal" = ARTIFACTS_RETAKE_ORIGINAL {
                task_id: String, artifact_id: String, project_id: String,
            } -> LocalArtifact;
            Invoke MarkLiveLinkGuest "markLiveLinkGuest" = ARTIFACTS_LIVE_LINK_GUEST {
                web_contents_id: Number,
            } -> ();
            Invoke PickElement "pickElement" = ARTIFACTS_PICK_ELEMENT {
                web_contents_id: Number, frame_url: String, x: Number, y: Number, width: Option<Number>,
                height: Option<Number>,
            } -> Option<ArtifactPickedElement>;
            Invoke OpenSettings "openSettings" = ARTIFACTS_OPEN_SETTINGS {} -> ();
            Invoke SaveDesignGuide "saveDesignGuide" = ARTIFACTS_SAVE_DESIGN_GUIDE {
                edit: DesignGuideEdit,
            } -> ConfigSetResult;
        }
        pushes {
            OnPublishEnded "onPublishEnded" = ARTIFACTS_PUBLISH_ENDED { event: ArtifactPublishEndedEvent };
            OnBuildEnded "onBuildEnded" = ARTIFACTS_BUILD_ENDED { event: ArtifactBuildEndedEvent };
            OnImportProgress "onImportProgress" = ARTIFACTS_IMPORT_PROGRESS {
                progress: ArtifactImportProgress,
            };
            OnLiveLinkEscape "onLiveLinkEscape" = ARTIFACTS_LIVE_LINK_ESCAPE { web_contents_id: Number };
            OnChanged "onChanged" = ARTIFACTS_CHANGED { event: LocalArtifactsChangedEvent };
            OnSettingsRequested "onSettingsRequested" = ARTIFACTS_SETTINGS_REQUESTED {};
            OnDesignGuideChanged "onDesignGuideChanged" = ARTIFACTS_DESIGN_GUIDE_CHANGED {
                event: DesignGuideChangedEvent,
            };
        }
    }

    pub mod attachments ("attachments") {
        calls {
            Invoke List "list" = ATTACHMENT_LIST { task_id: String } -> Vec<TaskAttachment>;
            Invoke Add "add" = ATTACHMENT_ADD { input: AttachmentsAddInput } -> TaskAttachment;
            Invoke Remove "remove" = ATTACHMENT_REMOVE { id: String } -> ();
            Invoke GetDataUrl "getDataUrl" = ATTACHMENT_GET_DATA_URL { id: String } -> String;
            Invoke Open "open" = ATTACHMENT_OPEN { id: String } -> String;
        }
    }

    pub mod swimlanes ("swimlanes") {
        calls {
            Invoke List "list" = SWIMLANE_LIST { project_id: Option<String> } -> Vec<Swimlane>;
            Invoke Create "create" = SWIMLANE_CREATE {
                input: SwimlaneCreateInput, project_id: Option<String>,
            } -> Swimlane;
            Invoke Update "update" = SWIMLANE_UPDATE {
                input: SwimlaneUpdateInput, project_id: Option<String>,
            } -> Swimlane;
            Invoke Delete "delete" = SWIMLANE_DELETE { id: String, project_id: Option<String> } -> ();
            Invoke Reorder "reorder" = SWIMLANE_REORDER {
                ids: Vec<String>, project_id: Option<String>,
            } -> ();
        }
        pushes {
            OnUpdatedByAgent "onUpdatedByAgent" = SWIMLANE_UPDATED_BY_AGENT {
                swimlane_id: String, swimlane_name: String, project_id: Option<String>,
            };
        }
    }

    pub mod automations ("automations") {
        calls {
            Invoke List "list" = AUTOMATION_LIST { project_id: Option<String> } -> Vec<ColumnAutomation>;
            Invoke ReplaceForColumn "replaceForColumn" = AUTOMATION_REPLACE_FOR_COLUMN {
                swimlane_id: String, rows: Vec<AutomationWriteInput>, project_id: Option<String>,
            } -> Vec<ColumnAutomation>;
            Invoke RunsForTask "runsForTask" = AUTOMATION_RUNS_FOR_TASK {
                task_id: String, project_id: Option<String>,
            } -> Vec<AutomationRun>;
            Invoke RunAgain "runAgain" = AUTOMATION_RUN_AGAIN {
                automation_id: String, task_id: String, project_id: Option<String>,
            } -> AutomationRunAgainResult;
        }
        pushes {
            OnRunFailed "onRunFailed" = AUTOMATION_RUN_FAILED { notice: AutomationRunFailure };
            OnRunsInterrupted "onRunsInterrupted" = AUTOMATION_RUNS_INTERRUPTED {
                summary: AutomationInterruptedSummary,
            };
        }
    }

    pub mod sessions ("sessions") {
        calls {
            Invoke Spawn "spawn" = SESSION_SPAWN {
                input: SessionsSpawnInput, project_id: Option<String>,
            } -> Session;
            Invoke Kill "kill" = SESSION_KILL { session_id: String } -> ();
            Invoke Suspend "suspend" = SESSION_SUSPEND { task_id: String, project_id: Option<String> } -> ();
            Invoke Resume "resume" = SESSION_RESUME {
                task_id: String, resume_prompt: Option<String>, project_id: Option<String>,
            } -> Option<Session>;
            Invoke ResumeOnOpen "resumeOnOpen" = SESSION_RESUME_ON_OPEN {
                task_id: String, project_id: Option<String>,
            } -> ();
            Invoke Reconcile "reconcile" = SESSION_RECONCILE {
                task_id: String, project_id: Option<String>,
            } -> Option<Session>;
            Invoke Reset "reset" = SESSION_RESET { task_id: String, project_id: Option<String> } -> ();
            Invoke Resize "resize" = SESSION_RESIZE {
                session_id: String, cols: Number, rows: Number,
            } -> SessionResizeResult;
            Invoke ResetTerminal "resetTerminal" = SESSION_RESET_TERMINAL { session_id: String } -> ();
            Invoke OpenHistoryView "openHistoryView" = SESSION_OPEN_HISTORY_VIEW {
                session_id: String,
            } -> HistoryViewOpenResult;
            Invoke CloseHistoryView "closeHistoryView" = SESSION_CLOSE_HISTORY_VIEW {
                session_id: String,
            } -> ();
            Invoke List "list" = SESSION_LIST {} -> Vec<Session>;
            Invoke ResolveLinkPaths "resolveLinkPaths" = SESSION_RESOLVE_LINK_PATHS {
                session_id: String, printed_paths: Vec<String>,
            } -> Vec<bool>;
            Invoke CopyFileToHost "copyFileToHost" = SESSION_COPY_FILE_TO_HOST {
                session_id: String, local_path: String,
            } -> Option<HostFile>;
            Invoke RevealLinkPath "revealLinkPath" = SESSION_REVEAL_LINK_PATH {
                session_id: String, printed_path: String,
            } -> bool;
            /// A window asks under a number, which the answer on its line to the terminals carries too
            /// ([`pty_port`](crate::pty_port)).
            Invoke GetScrollback "getScrollback" = SESSION_GET_SCROLLBACK {
                session_id: String, request_id: Option<u32>,
            } -> ScrollbackReply;
            Invoke GetFirstOutput "getFirstOutput" = SESSION_GET_FIRST_OUTPUT {} -> IndexMap<String, bool>;
            Invoke GetUsage "getUsage" = SESSION_GET_USAGE {
                project_id: Option<String>,
            } -> IndexMap<String, SessionUsage>;
            Invoke GetQueueSnapshot "getQueueSnapshot" = SESSION_QUEUE_SNAPSHOT {} -> QueueSnapshot;
            Invoke GetActivity "getActivity" = SESSION_GET_ACTIVITY {
                project_id: Option<String>,
            } -> IndexMap<String, ActivityState>;
            Invoke GetMessageTrails "getMessageTrails" = SESSION_GET_MESSAGE_TRAILS {} -> IndexMap<String, Vec<AssistantMessageTrailEntry>>;
            Invoke GetActivityReason "getActivityReason" = SESSION_GET_ACTIVITY_REASON {
                session_id: String,
            } -> Option<ActivityReason>;
            Invoke GetActivityReasons "getActivityReasons" = SESSION_GET_ACTIVITY_REASONS {
                project_id: Option<String>,
            } -> IndexMap<String, ActivityReason>;
            Invoke GetActivityStats "getActivityStats" = SESSION_GET_ACTIVITY_STATS {
                session_id: String,
            } -> Option<ActivityStatsSnapshot>;
            Invoke GetEvents "getEvents" = SESSION_GET_EVENTS { session_id: String } -> Vec<SessionEvent>;
            Invoke GetEventsCache "getEventsCache" = SESSION_GET_EVENTS_CACHE {
                project_id: Option<String>,
            } -> IndexMap<String, Vec<SessionEvent>>;
            Invoke GetSummary "getSummary" = SESSION_GET_SUMMARY {
                task_id: String,
            } -> Option<SessionSummary>;
            Invoke ListSummaries "listSummaries" = SESSION_LIST_SUMMARIES {} -> IndexMap<String, SessionSummary>;
            Invoke GetTaskReport "getTaskReport" = SESSION_GET_TASK_REPORT {
                project_id: String, task_id: String,
            } -> TaskReport;
            Invoke GetTaskRoute "getTaskRoute" = SESSION_GET_TASK_ROUTE {
                project_id: String, task_id: String,
            } -> Vec<TaskReportRouteColumn>;
            Invoke GetTaskLastMessage "getTaskLastMessage" = SESSION_GET_TASK_LAST_MESSAGE {
                project_id: String, task_id: String,
            } -> Option<TaskLastMessage>;
            Invoke GetToolBreakdown "getToolBreakdown" = SESSION_GET_TOOL_BREAKDOWN {
                session_id: String,
            } -> Vec<PerToolStat>;
            Invoke GetToolResultTokens "getToolResultTokens" = SESSION_GET_TOOL_RESULT_TOKENS {
                session_id: String,
            } -> Option<IndexMap<String, Number>>;
            Invoke SpawnTransient "spawnTransient" = SESSION_SPAWN_TRANSIENT {
                input: SpawnTransientSessionInput,
            } -> SpawnTransientSessionResult;
            Invoke KillTransient "killTransient" = SESSION_KILL_TRANSIENT {
                session_id: String, options: Option<SessionsKillTransientOptions>,
            } -> ();
            Invoke SetTransientBranch "setTransientBranch" = SESSION_SET_TRANSIENT_BRANCH {
                session_id: String, branch: String,
            } -> ();
            Invoke RenameTransient "renameTransient" = SESSION_RENAME_TRANSIENT {
                session_id: String, name: Option<String>,
            } -> bool;
            Invoke SendBoardPrompt "sendBoardPrompt" = SESSION_SEND_BOARD_PROMPT {
                session_id: String, prompt_id: String,
            } -> BoardPromptSendResult;
            Invoke StartShell "startShell" = SESSION_SHELL_START {
                project_id: String, owner: ShellPaneOwner,
            } -> Session;
            Invoke ListCommandTerminalHistory "listCommandTerminalHistory" = COMMAND_TERMINAL_HISTORY_LIST {
                project_id: String,
            } -> Vec<CommandTerminalHistoryEntry>;
            Invoke RenameCommandTerminalHistory "renameCommandTerminalHistory" = COMMAND_TERMINAL_HISTORY_RENAME {
                project_id: String, agent_session_id: String, name: Option<String>,
            } -> bool;
            Invoke RemoveCommandTerminalHistory "removeCommandTerminalHistory" = COMMAND_TERMINAL_HISTORY_REMOVE {
                project_id: String, agent_session_id: String,
            } -> bool;
            Invoke SearchCommandTerminalHistory "searchCommandTerminalHistory" = COMMAND_TERMINAL_HISTORY_SEARCH {
                project_id: String, query: String,
            } -> CommandTerminalHistorySearchResult;
            Invoke WaitForCommandTerminalRestore "waitForCommandTerminalRestore" = COMMAND_TERMINAL_RESTORE_WAIT {
                project_id: String,
            } -> bool;
            Invoke SetFocused "setFocused" = SESSION_SET_FOCUSED { session_ids: Vec<String> } -> ();
            Invoke SetMounted "setMounted" = SESSION_SET_MOUNTED { session_ids: Vec<String> } -> ();
            Invoke NotifyUserInterrupt "notifyUserInterrupt" = SESSION_NOTIFY_USER_INTERRUPT {
                session_id: String,
            } -> ();
            Invoke InjectSettings "injectSettings" = SESSION_INJECT_SETTINGS {
                input: SessionInjectSettingsInput,
            } -> SessionInjectSettingsResult;
        }
        pushes {
            OnPtyResized "onPtyResized" = SESSION_PTY_RESIZED {
                session_id: String, cols: Number, rows: Number, origin: PtyResizeOrigin,
            };
            OnFirstOutput "onFirstOutput" = SESSION_FIRST_OUTPUT {
                session_id: String, project_id: Option<String>,
            };
            OnExit "onExit" = SESSION_EXIT {
                session_id: String, exit_code: Number, project_id: Option<String>, intentional: Option<bool>,
            };
            OnStatus "onStatus" = SESSION_STATUS {
                session_id: String, session: Session, project_id: Option<String>,
            };
            OnRemoved "onRemoved" = SESSION_REMOVED {
                session_id: String, session: Session, project_id: Option<String>,
            };
            OnQueueChanged "onQueueChanged" = SESSION_QUEUE_CHANGED { snapshot: QueueSnapshot };
            OnUsage "onUsage" = SESSION_USAGE {
                session_id: String, data: SessionUsage, project_id: Option<String>,
            };
            OnActivity "onActivity" = SESSION_ACTIVITY {
                session_id: String, state: ActivityState, reason: ActivityReason, project_id: Option<String>,
                task_id: Option<String>,
            };
            OnMessageTrail "onMessageTrail" = SESSION_MESSAGE_TRAIL {
                session_id: String, entries: Vec<AssistantMessageTrailEntry>, project_id: Option<String>,
            };
            OnEvent "onEvent" = SESSION_EVENT {
                session_id: String, event: SessionEvent, project_id: Option<String>,
            };
            OnIdleTimeout "onIdleTimeout" = SESSION_IDLE_TIMEOUT {
                session_id: String, task_id: String, timeout_minutes: Number, project_id: Option<String>,
            };
            OnCommandTerminalHistoryChanged "onCommandTerminalHistoryChanged" = COMMAND_TERMINAL_HISTORY_CHANGED {
                project_id: String,
            };
        }
    }

    pub mod usage ("usage") {
        calls {
            Invoke GetDashboardStats "getDashboardStats" = USAGE_GET_DASHBOARD_STATS {
                scope: UsageStatsScope, period: UsageTimePeriod, drill: Option<UsageDayDrill>,
                custom_window: Option<UsageCustomWindow>,
            } -> UsageDashboardStats;
        }
    }

    pub mod dictation ("dictation") {
        calls {
            Invoke Start "start" = TRANSCRIBE_START {
                options: DictationStartOptions,
            } -> DictationStartOutcome;
            Invoke Stop "stop" = TRANSCRIBE_STOP {
                dictation_session_id: String, expected_frames: Option<Number>,
            } -> String;
            Invoke Cancel "cancel" = TRANSCRIBE_CANCEL { dictation_session_id: String } -> ();
            Invoke Commit "commit" = TRANSCRIBE_COMMIT { session_id: String, text: String } -> bool;
            Invoke Submit "submit" = TRANSCRIBE_SUBMIT {
                session_id: String, text: String, erase_count: Number,
            } -> bool;
            Invoke GetInfo "getInfo" = TRANSCRIBE_GET_INFO { config: DictationConfig } -> DictationInfo;
            Send SendAudioChunk "sendAudioChunk" = TRANSCRIBE_AUDIO_CHUNK {
                chunk: DictationAudioChunk,
            } -> ();
            Invoke RequestMic "requestMic" = TRANSCRIBE_REQUEST_MIC {} -> DictationMicPermission;
            Invoke DownloadModel "downloadModel" = TRANSCRIBE_DOWNLOAD_MODEL {
                config: DictationConfig,
            } -> ();
            Send LiveWrite "liveWrite" = TRANSCRIBE_LIVE_WRITE { session_id: String, payload: String } -> ();
            Send Prewarm "prewarm" = TRANSCRIBE_PREWARM { config: Option<DictationConfig> } -> ();
            Send HoldTrace "holdTrace" = TRANSCRIBE_HOLD_TRACE { trace: DictationHoldTrace } -> ();
        }
        pushes {
            OnPartial "onPartial" = TRANSCRIBE_PARTIAL { dictation_session_id: String, text: String };
            OnFinal "onFinal" = TRANSCRIBE_FINAL { dictation_session_id: String, text: String };
            OnModelProgress "onModelProgress" = TRANSCRIBE_MODEL_PROGRESS {
                progress: DictationModelProgress,
            };
            OnWindowBlur "onWindowBlur" = TRANSCRIBE_WINDOW_BLUR {};
        }
    }

    pub mod config ("config") {
        calls {
            Invoke Get "get" = CONFIG_GET { project_id: Option<String> } -> AppConfig;
            Invoke GetGlobal "getGlobal" = CONFIG_GET_GLOBAL {} -> AppConfig;
            Invoke Set "set" = CONFIG_SET { config: ConfigPatch } -> ConfigSetResult;
            /// The one call a window waits for as it closes.
            SendSync SetSync "setSync" = CONFIG_SET_SYNC { config: ConfigPatch } -> ();
            Invoke GetProjectOverrides "getProjectOverrides" = CONFIG_GET_PROJECT {} -> Option<ConfigPatch>;
            Invoke SetProjectOverrides "setProjectOverrides" = CONFIG_SET_PROJECT {
                overrides: ConfigPatch,
            } -> ConfigSetResult;
            Invoke GetProjectOverridesByPath "getProjectOverridesByPath" = CONFIG_GET_PROJECT_BY_PATH {
                project_path: String,
            } -> Option<ConfigPatch>;
            Invoke SetProjectOverridesByPath "setProjectOverridesByPath" = CONFIG_SET_PROJECT_BY_PATH {
                project_path: String, overrides: ConfigPatch,
            } -> ConfigSetResult;
            Invoke SyncDefaultToProjects "syncDefaultToProjects" = CONFIG_SYNC_DEFAULT_TO_PROJECTS {
                partial: ConfigPatch,
            } -> Number;
        }
        pushes {
            OnChanged "onChanged" = CONFIG_CHANGED {};
            OnWriteFailed "onWriteFailed" = CONFIG_WRITE_FAILED { message: String };
        }
    }

    pub mod leftover_processes ("leftoverProcesses") {
        calls {
            Invoke Stop "stop" = LEFTOVER_PROCESSES_STOP { process_id: String } -> LeftoverStopOutcome;
            Invoke Check "check" = LEFTOVER_PROCESSES_CHECK { process_ids: Vec<String> } -> Vec<String>;
        }
        pushes {
            OnReport "onReport" = LEFTOVER_PROCESSES_REPORT { report: LeftoverProcessReport };
            OnStopSettled "onStopSettled" = LEFTOVER_PROCESSES_STOP_SETTLED { settled: LeftoverStopSettled };
        }
    }

    pub mod accounts ("accounts") {
        calls {
            Invoke List "list" = ACCOUNTS_LIST {} -> AgentAccountsList;
            Invoke StartLogin "startLogin" = ACCOUNTS_START_LOGIN {
                request: AgentAccountLoginRequest,
            } -> AgentAccountLoginStart;
            Invoke LoginBacklog "loginBacklog" = ACCOUNTS_LOGIN_BACKLOG { login_id: String } -> String;
            Send LoginInput "loginInput" = ACCOUNTS_LOGIN_INPUT { login_id: String, data: Secret } -> ();
            Send LoginResize "loginResize" = ACCOUNTS_LOGIN_RESIZE {
                login_id: String, cols: Number, rows: Number,
            } -> ();
            Invoke CancelLogin "cancelLogin" = ACCOUNTS_CANCEL_LOGIN { login_id: String } -> ();
            Invoke AddKeyFile "addKeyFile" = ACCOUNTS_ADD_KEY_FILE {
                agent: String,
            } -> Option<AgentAccountKeyFileResult>;
            Invoke Remove "remove" = ACCOUNTS_REMOVE { account_id: String } -> bool;
            Invoke Reorder "reorder" = ACCOUNTS_REORDER { agent: String, ordered_ids: Vec<String> } -> ();
            Invoke SwitchTo "switchTo" = ACCOUNTS_SWITCH_TO {
                account_id: String,
            } -> AgentAccountSwitchResult;
            Invoke RefreshUsage "refreshUsage" = ACCOUNTS_REFRESH_USAGE {} -> ();
            Invoke CheckPlan "checkPlan" = ACCOUNTS_CHECK_PLAN {
                account_id: String,
            } -> AgentAccountPlanCheckResult;
        }
        pushes {
            OnLoginOutput "onLoginOutput" = ACCOUNTS_LOGIN_OUTPUT { login_id: String, data: String };
            OnLoginEnded "onLoginEnded" = ACCOUNTS_LOGIN_ENDED { ended: AgentAccountLoginEnded };
            OnChanged "onChanged" = ACCOUNTS_CHANGED {};
            OnSwitched "onSwitched" = ACCOUNTS_SWITCHED { switched: AgentAccountSwitched };
            OnAllFull "onAllFull" = ACCOUNTS_ALL_FULL { all_full: AgentAccountsAllFull };
            OnFollowing "onFollowing" = ACCOUNTS_FOLLOWING { following: AgentAccountsFollowing };
        }
    }

    pub mod keybindings ("keybindings") {
        calls {
            Invoke ProbeGlobal "probeGlobal" = KEYBINDINGS_PROBE_GLOBAL {
                combos: Vec<String>,
            } -> IndexMap<String, KeybindingsProbeGlobalResultValue>;
        }
    }

    pub mod agent ("agent") {
        calls {
            Invoke ListCommands "listCommands" = AGENT_LIST_COMMANDS {
                cwd: Option<String>,
            } -> Vec<AgentCommand>;
            Invoke Summarize "summarize" = AGENT_SUMMARIZE {
                input: AgentSummarizeInput,
            } -> AgentSummarizeResult;
        }
    }

    pub mod agents ("agents") {
        calls {
            Invoke List "list" = AGENT_LIST {
                force_refresh: Option<bool>, project_path: Option<String>,
            } -> Vec<AgentDetectionInfo>;
            Invoke ProbeExecutionServer "probeExecutionServer" = AGENT_PROBE_EXECUTION_SERVER {
                agent_name: String,
            } -> RemoteServerStatus;
        }
        pushes {
            OnListChanged "onListChanged" = AGENT_LIST_CHANGED {};
        }
    }

    pub mod handoffs ("handoffs") {
        calls {
            Invoke List "list" = HANDOFF_LIST { task_id: String } -> Vec<HandoffRecord>;
        }
    }

    pub mod shell ("shell") {
        calls {
            Invoke GetAvailable "getAvailable" = SHELL_GET_AVAILABLE {} -> Vec<ShellGetAvailableResultItem>;
            Invoke GetDefault "getDefault" = SHELL_GET_DEFAULT {} -> String;
            Invoke OpenPath "openPath" = SHELL_OPEN_PATH { dir_path: String } -> String;
            Invoke OpenExternal "openExternal" = SHELL_OPEN_EXTERNAL { url: String } -> ();
            Invoke ShowItemInFolder "showItemInFolder" = SHELL_SHOW_ITEM_IN_FOLDER {
                full_path: String,
            } -> ();
            Invoke Exec "exec" = SHELL_EXEC { command: String, cwd: String } -> ShellExecResult;
        }
    }

    pub mod git ("git") {
        calls {
            Invoke Detect "detect" = GIT_DETECT { force_refresh: Option<bool> } -> GitDetectResult;
            Invoke ListBranches "listBranches" = GIT_LIST_BRANCHES {
                project_id: Option<String>,
            } -> Vec<GitBranchChoice>;
            Invoke ResolveRef "resolveRef" = GIT_RESOLVE_REF {
                r#ref: String, project_id: Option<String>, options: Option<GitResolveRefOptions>,
            } -> GitResolveRefResult;
            Invoke DiffFiles "diffFiles" = GIT_DIFF_FILES { input: GitDiffFilesInput } -> GitDiffFilesResult;
            Invoke FileContent "fileContent" = GIT_FILE_CONTENT {
                input: GitFileContentInput,
            } -> GitFileContentResult;
            Invoke FileImage "fileImage" = GIT_FILE_IMAGE {
                input: GitFileImageInput,
            } -> GitImageContentResult;
            Send SubscribeDiff "subscribeDiff" = GIT_DIFF_SUBSCRIBE { worktree_path: String } -> ();
            Send UnsubscribeDiff "unsubscribeDiff" = GIT_DIFF_UNSUBSCRIBE { worktree_path: String } -> ();
            Invoke Commit "commit" = GIT_COMMIT {
                target: GitActionTarget, input: GitCommitInput, project_id: Option<String>,
            } -> GitActionResult;
            Invoke Push "push" = GIT_PUSH {
                target: GitActionTarget, project_id: Option<String>,
            } -> GitActionResult;
            Invoke PullPullRequest "pullPullRequest" = GIT_PULL_PULL_REQUEST {
                target: GitActionTarget, project_id: Option<String>,
            } -> GitActionResult;
            Invoke CreatePullRequest "createPullRequest" = GIT_CREATE_PULL_REQUEST {
                target: GitActionTarget, input: GitCreatePullRequestInput, project_id: Option<String>,
            } -> GitActionResult;
            Invoke DraftText "draftText" = GIT_DRAFT_TEXT {
                target: GitActionTarget, input: GitDraftInput, project_id: Option<String>,
            } -> GitDraftResult;
            Invoke StageFiles "stageFiles" = GIT_STAGE_FILES {
                target: GitActionTarget, input: GitStageFilesInput, project_id: Option<String>,
            } -> ();
            Invoke FileSnapshot "fileSnapshot" = GIT_FILE_SNAPSHOT {
                target: GitActionTarget, path: String, project_id: Option<String>,
            } -> GitFileSnapshot;
            Invoke DiscardFile "discardFile" = GIT_DISCARD_FILE {
                target: GitActionTarget, input: GitDiscardFileInput, project_id: Option<String>,
            } -> ();
            Invoke CheckPendingChanges "checkPendingChanges" = GIT_CHECK_PENDING_CHANGES {
                input: GitPendingChangesInput,
            } -> GitPendingChangesResult;
            Invoke PrefetchRemotes "prefetchRemotes" = GIT_PREFETCH_REMOTES { check_path: String } -> ();
            Invoke BranchSummary "branchSummary" = GIT_BRANCH_SUMMARY {
                input: GitBranchSummaryInput,
            } -> GitBranchSummaryResult;
            Invoke WorkState "workState" = GIT_WORK_STATE {
                input: GitWorkStateInput,
            } -> Option<GitWorkState>;
            Invoke PrSignInsMissing "prSignInsMissing" = GIT_PR_SIGN_INS_MISSING {
                pr_urls: Vec<String>,
            } -> IndexMap<String, String>;
            Invoke WorktreeHead "worktreeHead" = GIT_WORKTREE_HEAD {
                input: GitWorktreeHeadInput,
            } -> GitWorktreeHeadResult;
            Invoke CommitGraph "commitGraph" = GIT_COMMIT_GRAPH {
                input: GitCommitGraphInput,
            } -> GitCommitGraphResult;
            Invoke TaskChanges "taskChanges" = GIT_TASK_CHANGES {
                input: GitTaskChangesInput,
            } -> GitTaskChangesResult;
            Invoke FileHistory "fileHistory" = GIT_FILE_HISTORY {
                input: GitFileHistoryInput,
            } -> GitFileHistoryResult;
            Invoke Blame "blame" = GIT_BLAME { input: GitBlameInput } -> GitBlameResult;
        }
        pushes {
            OnDiffChanged "onDiffChanged" = GIT_DIFF_CHANGED { worktree_path: String };
        }
    }

    pub mod dialog ("dialog") {
        calls {
            Invoke SelectFolder "selectFolder" = DIALOG_SELECT_FOLDER {
                options: Option<SelectFolderOptions>,
            } -> Option<String>;
            Invoke SelectFile "selectFile" = DIALOG_SELECT_FILE {
                options: Option<SelectFileOptions>,
            } -> Option<String>;
        }
    }

    pub mod notifications ("notifications") {
        calls {
            Send Show "show" = NOTIFICATION_SHOW { input: NotificationInput } -> ();
            Invoke PickSound "pickSound" = NOTIFICATION_PICK_SOUND {
                event_key: NotificationEventKey,
            } -> CustomSoundPick;
            Invoke ReadSound "readSound" = NOTIFICATION_READ_SOUND {
                event_key: NotificationEventKey,
            } -> Option<Bytes>;
        }
        pushes {
            OnClicked "onClicked" = NOTIFICATION_CLICKED { project_id: String, task_id: String };
            OnPlaySound "onPlaySound" = NOTIFICATION_PLAY_SOUND { event_key: NotificationEventKey };
        }
    }

    pub mod window ("window") {
        calls {
            Send Minimize "minimize" = WINDOW_MINIMIZE {} -> ();
            Send Maximize "maximize" = WINDOW_MAXIMIZE {} -> ();
            Send Close "close" = WINDOW_CLOSE {} -> ();
            Send FlashFrame "flashFrame" = WINDOW_FLASH_FRAME { flash: bool } -> ();
            Invoke IsFocused "isFocused" = WINDOW_IS_FOCUSED {} -> bool;
            Invoke CaptureRegion "captureRegion" = WINDOW_CAPTURE_REGION {
                rect: WindowCaptureRegionRect,
            } -> Option<String>;
        }
    }

    pub mod pop_out ("popOut") {
        calls {
            Invoke Open "open" = POPOUT_OPEN { descriptor: PopOutDescriptor, seed: Option<Value> } -> bool;
            Invoke Close "close" = POPOUT_CLOSE { descriptor: PopOutDescriptor } -> ();
            Invoke Focus "focus" = POPOUT_FOCUS { descriptor: PopOutDescriptor } -> bool;
            Invoke IsOpen "isOpen" = POPOUT_IS_OPEN { descriptor: PopOutDescriptor } -> bool;
            Invoke ListOpen "listOpen" = POPOUT_LIST_OPEN {} -> Vec<String>;
            Invoke AwaitAdoption "awaitAdoption" = POPOUT_ADOPT {} -> Option<PopOutAdoption>;
            Invoke SetPrewarmDemand "setPrewarmDemand" = POPOUT_PREWARM {
                kind: PopOutKind, wanted: bool,
            } -> ();
        }
        pushes {
            /// The detached Command Terminal keeps it until it listens
            /// ([`BufferedPush`](crate::buffered_push::BufferedPush)).
            OnCommandTerminalReveal "onCommandTerminalReveal" = POPOUT_COMMAND_TERMINAL_REVEAL {
                session: Session,
            };
            OnChanged "onChanged" = POPOUT_CHANGED { open_instance_keys: Vec<String> };
        }
    }

    pub mod analytics ("analytics") {
        calls {
            Send TrackRendererError "trackRendererError" = TRACK_RENDERER_ERROR {
                message: String, context: Option<RendererErrorContext>,
            } -> ();
            Send TrackFeatureUsed "trackFeatureUsed" = TRACK_FEATURE_USED { feature: String } -> ();
            Invoke GetClientId "getClientId" = ANALYTICS_GET_CLIENT_ID {} -> Option<String>;
        }
    }

    pub mod app ("app") {
        calls {
            Invoke GetVersion "getVersion" = APP_GET_VERSION {} -> String;
            Invoke Restart "restart" = APP_RESTART {} -> ();
        }
    }

    pub mod updater ("updater") {
        calls {
            Invoke GetStatus "getStatus" = UPDATE_GET_STATUS {} -> UpdateStatus;
            /// A caller that names no reason means `Manual`.
            Invoke CheckForUpdate "checkForUpdate" = UPDATE_CHECK {
                reason: UpdaterCheckForUpdateReason,
            } -> ();
            Invoke InstallUpdate "installUpdate" = UPDATE_INSTALL {} -> UpdateInstallAnswer;
            Invoke CancelInstall "cancelInstall" = UPDATE_CANCEL_INSTALL {} -> ();
            Invoke GetReleaseHistory "getReleaseHistory" = UPDATE_RELEASE_HISTORY {} -> ReleaseHistoryResult;
        }
        pushes {
            OnStatus "onStatus" = UPDATE_STATUS { status: UpdateStatus };
        }
    }

    pub mod gpu_health ("gpuHealth") {
        calls {
            Invoke ReadStatus "readStatus" = GPU_HEALTH_STATUS {} -> GpuGraphicsStatus;
            Invoke SetAccelerationAndRestart "setAccelerationAndRestart" = GPU_HEALTH_SET_ACCELERATION {
                enabled: bool,
            } -> ();
        }
    }

    pub mod crash_notice ("crashNotice") {
        calls {
            Invoke Take "take" = CRASH_NOTICE_TAKE {} -> Option<CrashNotice>;
        }
        pushes {
            OnReady "onReady" = CRASH_NOTICE_READY {};
        }
    }

    pub mod language ("language") {
        calls {
            Invoke GetInfo "getInfo" = LANGUAGE_GET_INFO {} -> LanguageInfo;
            Invoke SetLanguageAndRestart "setLanguageAndRestart" = LANGUAGE_SET_AND_RESTART {
                locale: AppLocale,
            } -> ();
        }
    }

    pub mod announcements ("announcements") {
        calls {
            Invoke GetHistory "getHistory" = ANNOUNCEMENTS_GET_HISTORY {} -> Vec<AnnouncementArchiveEntry>;
            Invoke MarkRead "markRead" = ANNOUNCEMENTS_MARK_READ { announcement_id: String } -> ();
        }
        pushes {
            OnChanged "onChanged" = ANNOUNCEMENTS_CHANGED { payload: AnnouncementsChangedPayload };
        }
    }

    pub mod mcp_server ("mcpServer") {
        calls {
            Invoke CheckConnection "checkConnection" = MCP_SERVER_CHECK_CONNECTION {
                options: Option<McpServerCheckConnectionOptions>,
            } -> McpConnectionCheck;
        }
        pushes {
            OnConnectionFailed "onConnectionFailed" = MCP_SERVER_CONNECTION_FAILED {
                payload: McpConnectionFailure,
            };
        }
    }

    pub mod backlog_attachments ("backlogAttachments") {
        calls {
            Invoke List "list" = BACKLOG_ATTACHMENT_LIST {
                backlog_task_id: String,
            } -> Vec<BacklogAttachment>;
            Invoke Add "add" = BACKLOG_ATTACHMENT_ADD {
                input: BacklogAttachmentsAddInput,
            } -> BacklogAttachment;
            Invoke Remove "remove" = BACKLOG_ATTACHMENT_REMOVE { id: String } -> ();
            Invoke GetDataUrl "getDataUrl" = BACKLOG_ATTACHMENT_GET_DATA_URL { id: String } -> String;
            Invoke Open "open" = BACKLOG_ATTACHMENT_OPEN { id: String } -> String;
        }
    }

    pub mod backlog ("backlog") {
        calls {
            Invoke List "list" = BACKLOG_LIST {} -> Vec<BacklogTask>;
            Invoke Create "create" = BACKLOG_CREATE { input: BacklogTaskCreateInput } -> BacklogTask;
            Invoke Update "update" = BACKLOG_UPDATE { input: BacklogTaskUpdateInput } -> BacklogTask;
            Invoke Delete "delete" = BACKLOG_DELETE { id: String } -> ();
            Invoke Reorder "reorder" = BACKLOG_REORDER { ids: Vec<String>, moved_id: Option<String> } -> ();
            Invoke BulkDelete "bulkDelete" = BACKLOG_BULK_DELETE { ids: Vec<String> } -> ();
            Invoke Promote "promote" = BACKLOG_PROMOTE { input: BacklogPromoteInput } -> Vec<Task>;
            Invoke Demote "demote" = BACKLOG_DEMOTE {
                input: BacklogDemoteInput, project_id: Option<String>,
            } -> BacklogTask;
            Invoke RenameLabel "renameLabel" = BACKLOG_RENAME_LABEL {
                old_name: String, new_name: String,
            } -> Number;
            Invoke DeleteLabel "deleteLabel" = BACKLOG_DELETE_LABEL { name: String } -> Number;
            Invoke RemapPriorities "remapPriorities" = BACKLOG_REMAP_PRIORITIES {
                mapping: IndexMap<i64, Number>,
            } -> Number;
            Invoke ImportCheckCli "importCheckCli" = BACKLOG_IMPORT_CHECK_CLI {
                source: ExternalSource, repository: Option<String>,
            } -> ImportCheckCliResult;
            Invoke ImportGetCached "importGetCached" = BACKLOG_IMPORT_GET_CACHED {
                input: ImportCacheQuery,
            } -> ImportCachedResult;
            Invoke ImportReconcile "importReconcile" = BACKLOG_IMPORT_RECONCILE {
                input: ImportReconcileInput,
            } -> ImportReconcileResult;
            Invoke ImportExecute "importExecute" = BACKLOG_IMPORT_EXECUTE {
                input: ImportExecuteInput,
            } -> ImportExecuteResult;
            Invoke ImportSourcesList "importSourcesList" = BACKLOG_IMPORT_SOURCES_LIST {} -> Vec<ImportSource>;
            Invoke ImportSourcesAdd "importSourcesAdd" = BACKLOG_IMPORT_SOURCES_ADD {
                input: BacklogImportSourcesAddInput,
            } -> ImportSource;
            Invoke ImportSourcesUpdate "importSourcesUpdate" = BACKLOG_IMPORT_SOURCES_UPDATE {
                input: BacklogImportSourcesUpdateInput,
            } -> ImportSource;
            Invoke ImportSourcesRemove "importSourcesRemove" = BACKLOG_IMPORT_SOURCES_REMOVE {
                id: String,
            } -> ();
        }
        pushes {
            OnChangedByAgent "onChangedByAgent" = BACKLOG_CHANGED_BY_AGENT { project_id: Option<String> };
            OnLabelColorsChanged "onLabelColorsChanged" = BACKLOG_LABEL_COLORS_CHANGED {};
        }
    }

    pub mod backlog_jira ("backlog.jira") {
        calls {
            Invoke AuthStatus "authStatus" = BOARDS_JIRA_AUTH_STATUS {
                target: Option<String>,
            } -> JiraAuthStatus;
            Invoke DetectSite "detectSite" = BOARDS_JIRA_DETECT_SITE {
                site_or_url: String,
            } -> JiraDetectSiteResult;
            Invoke Connect "connect" = BOARDS_JIRA_CONNECT { input: JiraConnectInput } -> JiraConnectResult;
            Invoke SignIn "signIn" = BOARDS_JIRA_SIGN_IN { input: JiraSignInInput } -> JiraSignInResult;
            Invoke ReopenSignIn "reopenSignIn" = BOARDS_JIRA_REOPEN_SIGN_IN {} -> ();
            Invoke CancelSignIn "cancelSignIn" = BOARDS_JIRA_CANCEL_SIGN_IN {} -> ();
        }
    }

    pub mod backlog_asana ("backlog.asana") {
        calls {
            Invoke AuthStatus "authStatus" = BOARDS_ASANA_AUTH_STATUS {} -> AsanaAuthStatus;
            Invoke SetPat "setPat" = BOARDS_ASANA_SET_PAT { input: AsanaSetPatInput } -> AsanaSetPatResult;
            Invoke ClearCredential "clearCredential" = BOARDS_ASANA_CLEAR_CREDENTIAL {} -> ();
        }
    }

    pub mod backlog_linear ("backlog.linear") {
        calls {
            Invoke AuthStatus "authStatus" = BOARDS_LINEAR_AUTH_STATUS {} -> LinearAuthStatus;
            Invoke SetApiKey "setApiKey" = BOARDS_LINEAR_SET_API_KEY {
                input: LinearSetApiKeyInput,
            } -> LinearConnectResult;
            Invoke SignIn "signIn" = BOARDS_LINEAR_SIGN_IN {} -> LinearConnectResult;
            Invoke ReopenSignIn "reopenSignIn" = BOARDS_LINEAR_REOPEN_SIGN_IN {} -> ();
            Invoke CancelSignIn "cancelSignIn" = BOARDS_LINEAR_CANCEL_SIGN_IN {} -> ();
            Invoke ListTeams "listTeams" = BOARDS_LINEAR_LIST_TEAMS {} -> LinearListTeamsResult;
        }
    }

    pub mod backlog_trello ("backlog.trello") {
        calls {
            Invoke AuthStatus "authStatus" = BOARDS_TRELLO_AUTH_STATUS {} -> TrelloAuthStatus;
            Invoke Connect "connect" = BOARDS_TRELLO_CONNECT {
                input: TrelloConnectInput,
            } -> TrelloConnectResult;
            Invoke OpenApproval "openApproval" = BOARDS_TRELLO_OPEN_APPROVAL {
                input: TrelloOpenApprovalInput,
            } -> ();
            Invoke SignIn "signIn" = BOARDS_TRELLO_SIGN_IN {} -> TrelloSignInResult;
            Invoke ReopenSignIn "reopenSignIn" = BOARDS_TRELLO_REOPEN_SIGN_IN {} -> ();
            Invoke CancelSignIn "cancelSignIn" = BOARDS_TRELLO_CANCEL_SIGN_IN {} -> ();
            Invoke ListBoards "listBoards" = BOARDS_TRELLO_LIST_BOARDS {} -> TrelloListBoardsResult;
            Invoke ClearCredential "clearCredential" = BOARDS_TRELLO_CLEAR_CREDENTIAL {} -> ();
        }
    }

    pub mod backlog_gitlab ("backlog.gitlab") {
        calls {
            Invoke AuthStatus "authStatus" = BOARDS_GITLAB_AUTH_STATUS {
                target: Option<String>,
            } -> GitLabAuthStatus;
            Invoke DetectServer "detectServer" = BOARDS_GITLAB_DETECT_SERVER {
                site_or_url: String,
            } -> GitLabDetectServerResult;
            Invoke ConnectToken "connectToken" = BOARDS_GITLAB_CONNECT_TOKEN {
                input: GitLabConnectTokenInput,
            } -> GitLabConnectResult;
            Invoke SignIn "signIn" = BOARDS_GITLAB_SIGN_IN { site: String } -> GitLabConnectResult;
            Invoke ReopenSignIn "reopenSignIn" = BOARDS_GITLAB_REOPEN_SIGN_IN {} -> ();
            Invoke CancelSignIn "cancelSignIn" = BOARDS_GITLAB_CANCEL_SIGN_IN {} -> ();
        }
    }

    pub mod backlog_bitbucket ("backlog.bitbucket") {
        calls {
            Invoke AuthStatus "authStatus" = BOARDS_BITBUCKET_AUTH_STATUS {
                target: Option<String>,
            } -> BitbucketAuthStatus;
            Invoke DetectServer "detectServer" = BOARDS_BITBUCKET_DETECT_SERVER {
                site_or_url: String,
            } -> BitbucketDetectServerResult;
            Invoke ConnectToken "connectToken" = BOARDS_BITBUCKET_CONNECT_TOKEN {
                input: BitbucketConnectTokenInput,
            } -> BitbucketConnectResult;
            Invoke SignIn "signIn" = BOARDS_BITBUCKET_SIGN_IN {} -> BitbucketConnectResult;
            Invoke ReopenSignIn "reopenSignIn" = BOARDS_BITBUCKET_REOPEN_SIGN_IN {} -> ();
            Invoke CancelSignIn "cancelSignIn" = BOARDS_BITBUCKET_CANCEL_SIGN_IN {} -> ();
        }
    }

    pub mod workflows ("workflows") {
        calls {
            Invoke List "list" = WORKFLOW_LIST { project_id: String } -> Vec<WorkflowSummary>;
            Invoke ListAll "listAll" = WORKFLOW_LIST_ALL {} -> Vec<WorkflowListEntry>;
            Invoke ListSupersessions "listSupersessions" = WORKFLOW_LIST_SUPERSESSIONS {
                project_id: String,
            } -> Vec<WorkflowSupersession>;
            Invoke Get "get" = WORKFLOW_GET { project_id: String, workflow_id: String } -> WorkflowDetail;
            Invoke Create "create" = WORKFLOW_CREATE {
                project_id: String, source_task_id: Option<String>,
            } -> Workflow;
            Invoke Rename "rename" = WORKFLOW_RENAME {
                project_id: String, workflow_id: String, title: String,
            } -> Workflow;
            Invoke SetTaskPlanApproval "setTaskPlanApproval" = WORKFLOW_SET_TASK_PLAN_APPROVAL {
                project_id: String, workflow_id: String, key: String, plan_approval: Option<PlanApproval>,
            } -> ();
            Invoke Delete "delete" = WORKFLOW_DELETE {
                project_id: String, workflow_id: String, options: Option<WorkflowDeleteOptions>,
            } -> WorkflowDeleteReport;
            Invoke Start "start" = WORKFLOW_START {
                project_id: String, workflow_id: String, reset_task_ids: Vec<String>,
            } -> WorkflowStartReport;
            Invoke Pause "pause" = WORKFLOW_PAUSE {
                project_id: String, workflow_id: String,
            } -> WorkflowPauseReport;
            Invoke Resume "resume" = WORKFLOW_RESUME {
                project_id: String, workflow_id: String,
            } -> WorkflowResumeReport;
            Invoke AddTask "addTask" = WORKFLOW_ADD_TASK {
                project_id: String, workflow_id: String, input: WorkflowTaskInput,
            } -> String;
            Invoke UpdateTask "updateTask" = WORKFLOW_UPDATE_TASK {
                project_id: String, workflow_id: String, key: String, input: WorkflowsUpdateTaskInput,
            } -> ();
            Invoke RemoveTask "removeTask" = WORKFLOW_REMOVE_TASK {
                project_id: String, workflow_id: String, key: String,
            } -> ();
            Invoke SetLink "setLink" = WORKFLOW_SET_LINK {
                project_id: String, workflow_id: String, blocker_key: String, blocked_key: String,
                linked: bool,
            } -> ();
            Invoke ListJoinCandidates "listJoinCandidates" = WORKFLOW_LIST_JOIN_CANDIDATES {
                project_id: String, workflow_id: String, board_project_id: String,
            } -> Vec<WorkflowJoinCandidate>;
            Invoke AddCardBlocker "addCardBlocker" = WORKFLOW_ADD_CARD_BLOCKER {
                project_id: String, workflow_id: String, blocked_key: String, card_project_id: String,
                card_task_id: String,
            } -> ();
            Invoke SetRoute "setRoute" = WORKFLOW_SET_ROUTE {
                project_id: String, workflow_id: String, key: String, swimlane_ids: Vec<String>,
            } -> ();
            Invoke SetWait "setWait" = WORKFLOW_SET_WAIT {
                project_id: String, workflow_id: String, key: String, swimlane_ids: Vec<String>,
            } -> ();
            Invoke SetPositions "setPositions" = WORKFLOW_SET_POSITIONS {
                project_id: String, workflow_id: String, positions: Option<Vec<WorkflowCanvasPosition>>,
            } -> ();
            Invoke AgentOpen "agentOpen" = WORKFLOW_AGENT_OPEN {
                project_id: String, workflow_id: String, cols: Option<Number>, rows: Option<Number>,
            } -> WorkflowAgentStatus;
            Invoke AgentResume "agentResume" = WORKFLOW_AGENT_RESUME {
                project_id: String, workflow_id: String, cols: Option<Number>, rows: Option<Number>,
            } -> WorkflowAgentStatus;
            Invoke AgentPause "agentPause" = WORKFLOW_AGENT_PAUSE {
                project_id: String, workflow_id: String,
            } -> ();
        }
        pushes {
            OnChanged "onChanged" = WORKFLOW_CHANGED { event: WorkflowChangedEvent };
        }
    }

    pub mod monitor ("monitor") {
        calls {
            Invoke GetSnapshot "getSnapshot" = MONITOR_GET_SNAPSHOT {} -> MonitorSnapshot;
            Invoke Subscribe "subscribe" = MONITOR_SUBSCRIBE {} -> MonitorSnapshot;
            Invoke Unsubscribe "unsubscribe" = MONITOR_UNSUBSCRIBE {} -> ();
            Invoke RevealTask "revealTask" = MONITOR_REVEAL_TASK {
                project_id: String, task_id: String,
            } -> ();
            Invoke GetTaskDetail "getTaskDetail" = MONITOR_GET_TASK_DETAIL {
                project_id: String, task_id: String,
            } -> Option<TaskDetailBundle>;
            Invoke SetPeekSubscribed "setPeekSubscribed" = MONITOR_SET_PEEK_SUBSCRIBED {
                subscribed: bool, session_ids: Option<Vec<String>>,
            } -> ();
        }
        pushes {
            OnChanged "onChanged" = MONITOR_CHANGED { snapshot: MonitorSnapshot };
            OnPeek "onPeek" = MONITOR_PEEK { peeks: IndexMap<String, Vec<String>> };
        }
    }

    pub mod task_detail_ownership ("taskDetailOwnership") {
        calls {
            Invoke RequestOpen "requestOpen" = DETAIL_REQUEST_OPEN {
                project_id: String, task_id: String, host: TaskDetailHost,
            } -> TaskDetailDestination;
            Send SyncOwned "syncOwned" = DETAIL_SYNC_OWNED {
                host: TaskDetailHost, entries: Vec<TaskDetailOwnershipSyncOwnedEntry>,
            } -> ();
        }
        pushes {
            OnOpenHere "onOpenHere" = DETAIL_OPEN_HERE {
                project_id: String, task_id: String, host: TaskDetailHost,
            };
            OnCloseHere "onCloseHere" = DETAIL_CLOSE_HERE {
                project_id: String, task_id: String, host: TaskDetailHost,
            };
            OnRemoteOwnersChanged "onRemoteOwnersChanged" = DETAIL_REMOTE_OWNERS {
                owners: Vec<TaskDetailRemoteOwner>,
            };
        }
    }

    pub mod mobile ("mobile") {
        calls {
            Invoke GetStatus "getStatus" = MOBILE_GET_STATUS {} -> MobileBridgeStatus;
            Invoke StartPairing "startPairing" = MOBILE_START_PAIRING {} -> MobileStartPairingResult;
            Invoke CancelPairing "cancelPairing" = MOBILE_CANCEL_PAIRING {} -> ();
            Invoke ListDevices "listDevices" = MOBILE_LIST_DEVICES {} -> Vec<MobilePairedDevice>;
            Invoke RevokeDevice "revokeDevice" = MOBILE_REVOKE_DEVICE { device_id: String } -> ();
            Invoke RenameDevice "renameDevice" = MOBILE_RENAME_DEVICE {
                device_id: String, display_name: String,
            } -> ();
            Invoke SetDeviceCapabilities "setDeviceCapabilities" = MOBILE_SET_DEVICE_CAPABILITIES {
                device_id: String, capabilities: Vec<MobileCapabilityVerb>,
            } -> ();
            Invoke TestRelay "testRelay" = MOBILE_TEST_RELAY { relay_url: String } -> RemoteServerStatus;
            Invoke GetTerminalStreams "getTerminalStreams" = MOBILE_GET_TERMINAL_STREAMS {} -> Vec<String>;
        }
        pushes {
            OnPairingSas "onPairingSas" = MOBILE_PAIRING_SAS { payload: MobilePairingSasPayload };
            OnPairingConfirmed "onPairingConfirmed" = MOBILE_PAIRING_CONFIRMED {
                payload: MobilePairingConfirmedPayload,
            };
            OnPairingEnded "onPairingEnded" = MOBILE_PAIRING_ENDED { payload: MobilePairingEndedPayload };
            OnStateChanged "onStateChanged" = MOBILE_STATE_CHANGED {};
            OnTerminalStreamsChanged "onTerminalStreamsChanged" = MOBILE_TERMINAL_STREAMS_CHANGED {
                session_ids: Vec<String>,
            };
        }
    }

    pub mod ssh ("ssh") {
        calls {
            Invoke DetectClient "detectClient" = SSH_DETECT_CLIENT {
                options: Option<SshDetectClientOptions>,
            } -> SshClientStatus;
            Invoke ListHosts "listHosts" = SSH_LIST_HOSTS {} -> Vec<SshHostStatus>;
            Invoke ProbeHostKey "probeHostKey" = SSH_PROBE_HOST_KEY {
                destination: String,
            } -> SshHostKeyProbe;
            Invoke ListConfigHosts "listConfigHosts" = SSH_LIST_CONFIG_HOSTS {} -> Vec<SshConfigHost>;
            Invoke AddHost "addHost" = SSH_ADD_HOST { input: SshHostAddInput } -> SshHostStatus;
            Invoke RemoveHost "removeHost" = SSH_REMOVE_HOST { host_id: String } -> ();
            Invoke ClearHostData "clearHostData" = SSH_CLEAR_HOST_DATA {
                host_id: String,
            } -> SshClearHostDataResult;
            Invoke UpdateHost "updateHost" = SSH_UPDATE_HOST {
                host_id: String, input: SshHostUpdateInput,
            } -> SshHostStatus;
            Invoke ReconnectHost "reconnectHost" = SSH_RECONNECT_HOST { host_id: String } -> SshHostStatus;
            Invoke HostProgram "hostProgram" = SSH_HOST_PROGRAM { host_id: String } -> SshHostProgram;
            Invoke CheckKeyFile "checkKeyFile" = SSH_CHECK_KEY_FILE { key_file_path: String } -> ();
            Invoke ProbeChangedKey "probeChangedKey" = SSH_PROBE_CHANGED_KEY {
                host_id: String,
            } -> SshHostKeyProbe;
            Invoke TrustNewKey "trustNewKey" = SSH_TRUST_NEW_KEY {
                host_id: String, shown_fingerprint: String,
            } -> SshHostStatus;
            Invoke ProbeRemoteFolder "probeRemoteFolder" = SSH_PROBE_REMOTE_FOLDER {
                host_id: String, folder_path: String,
            } -> SshRemoteFolderProbe;
            Invoke ListDirectories "listDirectories" = SSH_LIST_DIRECTORIES {
                host_id: String, directory_path: String,
            } -> SshDirectoryListing;
        }
        pushes {
            OnHostsChanged "onHostsChanged" = SSH_HOSTS_CHANGED {};
        }
    }

    pub mod board_config ("boardConfig") {
        calls {
            Invoke Exists "exists" = BOARD_CONFIG_EXISTS {} -> bool;
            Invoke Export "export" = BOARD_CONFIG_EXPORT {} -> ();
            Invoke Apply "apply" = BOARD_CONFIG_APPLY { project_id: String } -> Vec<String>;
            Invoke GetLastWarnings "getLastWarnings" = BOARD_CONFIG_GET_LAST_WARNINGS {
                project_id: String,
            } -> Vec<String>;
            Invoke GetBoardProfiles "getBoardProfiles" = BOARD_CONFIG_GET_BOARD_PROFILES {
                project_id: Option<String>,
            } -> Vec<BoardProfile>;
            Invoke SetBoardProfiles "setBoardProfiles" = BOARD_CONFIG_SET_BOARD_PROFILES {
                profiles: Vec<BoardProfile>, project_id: Option<String>,
            } -> ();
            Invoke GetShortcuts "getShortcuts" = BOARD_CONFIG_GET_SHORTCUTS {} -> Vec<BoardConfigGetShortcutsResultItem>;
            Invoke SetShortcuts "setShortcuts" = BOARD_CONFIG_SET_SHORTCUTS {
                actions: Vec<ShortcutConfig>, target: BoardConfigSetShortcutsTarget,
            } -> ();
            Invoke GetPrompts "getPrompts" = BOARD_CONFIG_GET_PROMPTS {
                project_path: String,
            } -> BoardPromptFiles;
            Invoke ApplyPromptChange "applyPromptChange" = BOARD_CONFIG_APPLY_PROMPT_CHANGE {
                project_path: String, change: BoardPromptChange,
            } -> BoardPromptChangeResult;
            Invoke SetDefaultBaseBranch "setDefaultBaseBranch" = BOARD_CONFIG_SET_DEFAULT_BASE_BRANCH {
                branch: String,
            } -> ();
            Invoke SetStopScript "setStopScript" = BOARD_CONFIG_SET_STOP_SCRIPT {
                project_id: String, script: Option<String>,
            } -> ();
        }
        pushes {
            OnChanged "onChanged" = BOARD_CONFIG_CHANGED { project_id: String };
            OnWarnings "onWarnings" = BOARD_CONFIG_WARNINGS { project_id: String, warnings: Vec<String> };
            OnLocalApplied "onLocalApplied" = BOARD_CONFIG_LOCAL_APPLIED { project_id: String };
            OnBoardProfilesChanged "onBoardProfilesChanged" = BOARD_CONFIG_BOARD_PROFILES_CHANGED {
                project_id: String,
            };
            OnPromptsChanged "onPromptsChanged" = BOARD_CONFIG_PROMPTS_CHANGED { project_path: String };
        }
    }

    pub mod clipboard ("clipboard") {
        calls {
            Invoke ReadImage "readImage" = CLIPBOARD_READ_IMAGE {} -> Option<String>;
            Invoke SaveImage "saveImage" = CLIPBOARD_SAVE_IMAGE { png_bytes: Bytes } -> Option<String>;
            Invoke ReadSavedImage "readSavedImage" = CLIPBOARD_READ_SAVED_IMAGE {
                file_path: String,
            } -> Option<String>;
            Invoke WriteText "writeText" = CLIPBOARD_WRITE_TEXT { text: String } -> ();
        }
    }

    pub mod browser ("browser") {
        calls {
            Invoke CaptureAndSend "captureAndSend" = BROWSER_CAPTURE_SEND {
                input: BrowserCaptureInput,
            } -> BrowserCaptureAndSendResult;
            Invoke LoadAnnotations "loadAnnotations" = BROWSER_ANNOTATIONS_LOAD {
                task_id: String, project_id: Option<String>,
            } -> Option<BrowserAnnotationDraft>;
            Invoke SaveAnnotations "saveAnnotations" = BROWSER_ANNOTATIONS_SAVE {
                task_id: String, draft: BrowserAnnotationDraft, project_id: Option<String>,
            } -> ();
            Invoke SaveAnnotationCapture "saveAnnotationCapture" = BROWSER_ANNOTATIONS_SAVE_CAPTURE {
                task_id: String, png_base64: String, project_id: Option<String>,
            } -> String;
            Invoke DiscardAnnotations "discardAnnotations" = BROWSER_ANNOTATIONS_DISCARD {
                task_id: String, project_id: Option<String>,
            } -> ();
            Invoke GetUrls "getUrls" = BROWSER_URL_GET {
                task_id: String, project_id: Option<String>,
            } -> BrowserGetUrlsResult;
            Invoke SetTaskUrl "setTaskUrl" = BROWSER_URL_SET_TASK {
                task_id: String, url: String, project_id: Option<String>,
            } -> ();
            Invoke ClearTaskUrl "clearTaskUrl" = BROWSER_URL_CLEAR_TASK {
                task_id: String, project_id: Option<String>,
            } -> ();
            Invoke ClearStorage "clearStorage" = BROWSER_CLEAR_STORAGE {} -> ();
            Invoke EnsureJar "ensureJar" = BROWSER_JAR_ENSURE {
                task_id: String, project_id: Option<String>,
            } -> ();
            Invoke RegisterPane "registerPane" = BROWSER_PANE_REGISTER {
                input: BrowserPaneRegisterInput,
            } -> ();
            Invoke UnregisterPane "unregisterPane" = BROWSER_PANE_UNREGISTER {
                web_contents_id: Number,
            } -> ();
            Invoke ClosePaneByUser "closePaneByUser" = BROWSER_PANE_USER_CLOSE {
                web_contents_id: Number,
            } -> ();
            Invoke SetPaneVisibility "setPaneVisibility" = BROWSER_PANE_VISIBILITY {
                web_contents_id: Number, visibility: BrowserPaneVisibility,
            } -> ();
            Invoke NavigatePopOut "navigatePopOut" = BROWSER_POP_OUT_NAVIGATE {
                project_id: String, owner_key: String, url: String,
            } -> bool;
            Invoke SetPaneWidgetSize "setPaneWidgetSize" = BROWSER_PANE_WIDGET_SIZE {
                web_contents_id: Number, width: Number, height: Number,
            } -> ();
            Invoke GetViewportOverride "getViewportOverride" = BROWSER_VIEWPORT_GET {
                web_contents_id: Number,
            } -> Option<BrowserViewportOverride>;
            Invoke ClearViewportOverride "clearViewportOverride" = BROWSER_VIEWPORT_CLEAR {
                web_contents_id: Number,
            } -> bool;
            Invoke GetOffscreenSurfaces "getOffscreenSurfaces" = BROWSER_OFFSCREEN_SURFACES_GET {} -> Vec<BrowserOffscreenSurface>;
            Invoke GetCrashedSurfaces "getCrashedSurfaces" = BROWSER_CRASHED_SURFACES_GET {} -> IndexMap<String, BrowserCrashKind>;
            Invoke CloseOffscreenSurface "closeOffscreenSurface" = BROWSER_OFFSCREEN_CLOSE {
                task_id: String, project_id: Option<String>,
            } -> bool;
            Invoke GetCommandTerminalState "getCommandTerminalState" = BROWSER_COMMAND_TERMINAL_STATE_GET {
                project_id: String, slot: String,
            } -> Option<CommandTerminalBrowserState>;
            Invoke SetCommandTerminalState "setCommandTerminalState" = BROWSER_COMMAND_TERMINAL_STATE_SET {
                project_id: String, slot: String, state: CommandTerminalBrowserState,
            } -> ();
        }
        pushes {
            OnZoomChanged "onZoomChanged" = BROWSER_ZOOM_CHANGED { factor: Number, web_contents_id: Number };
            /// The main process always names a purpose. Without one the original shows the page to the user.
            OnPaneOpenRequest "onPaneOpenRequest" = BROWSER_PANE_OPEN_REQUEST {
                project_id: String, task_id: String, purpose: Option<BrowserPaneOpenPurpose>,
            };
            OnPaneCloseRequest "onPaneCloseRequest" = BROWSER_PANE_CLOSE_REQUEST {
                project_id: String, task_ids: Vec<String>,
            };
            /// The detached Browser pane keeps it until it listens
            /// ([`BufferedPush`](crate::buffered_push::BufferedPush)).
            OnNavigateRequest "onNavigateRequest" = BROWSER_NAVIGATE_REQUEST {
                owner_key: String, url: String,
            };
            /// Once its listener has run, answer it with [`armed`](OnAgentInput::armed).
            OnAgentInput "onAgentInput" = BROWSER_AGENT_INPUT {
                web_contents_id: Number, active: bool, reason: Option<String>,
            };
            OnViewportOverride "onViewportOverride" = BROWSER_VIEWPORT_OVERRIDE {
                web_contents_id: Number, r#override: Option<BrowserViewportOverride>,
            };
            OnOffscreenSurfaces "onOffscreenSurfaces" = BROWSER_OFFSCREEN_SURFACES {
                surfaces: Vec<BrowserOffscreenSurface>,
            };
            OnCrashedSurfaces "onCrashedSurfaces" = BROWSER_CRASHED_SURFACES {
                surfaces: IndexMap<String, BrowserCrashKind>,
            };
            OnDownloadDone "onDownloadDone" = BROWSER_DOWNLOAD_DONE { download: BrowserDownloadDone };
            OnUserKeyDuringDrive "onUserKeyDuringDrive" = BROWSER_USER_KEY_DURING_DRIVE {
                web_contents_id: Number, data: String,
            };
            OnPaneShortcut "onPaneShortcut" = BROWSER_PANE_SHORTCUT {
                web_contents_id: Number, action_id: GuestBrowserShortcut,
            };
            OnGuestMouseButton "onGuestMouseButton" = BROWSER_GUEST_MOUSE_BUTTON {
                event: GuestMouseButtonEvent,
            };
        }
    }

    pub mod search ("search") {
        calls {
            Invoke Everything "everything" = SEARCH_EVERYTHING { input: SearchRequest } -> Vec<SearchHit>;
        }
    }

    pub mod transcripts ("transcripts") {
        calls {
            Invoke Get "get" = TRANSCRIPT_GET { input: TranscriptGetRequest } -> TranscriptsGetResult;
            Invoke Page "page" = TRANSCRIPT_PAGE { input: TranscriptPageRequest } -> TranscriptPageResponse;
            Invoke Locate "locate" = TRANSCRIPT_LOCATE {
                input: TranscriptLocateRequest,
            } -> TranscriptLocateResponse;
            Invoke Timeline "timeline" = TRANSCRIPT_TIMELINE {
                input: TranscriptTimelineRequest,
            } -> TranscriptTimelineResponse;
            Invoke ListSessions "listSessions" = TRANSCRIPT_LIST_SESSIONS {
                task_id: String, project_id: Option<String>,
            } -> Vec<ConversationSessionMeta>;
        }
    }

    pub mod knowledge_graph ("knowledgeGraph") {
        calls {
            Invoke GetStatus "getStatus" = KNOWLEDGE_GRAPH_STATUS {} -> KnowledgeGraphStatus;
            Send Prewarm "prewarm" = KNOWLEDGE_GRAPH_PREWARM {
                chat: Option<KnowledgeGraphAnswerPrewarm>,
            } -> ();
            Send EndChat "endChat" = KNOWLEDGE_GRAPH_END_CHAT { chat_id: String } -> ();
            Invoke RebuildPlan "rebuildPlan" = KNOWLEDGE_GRAPH_REBUILD_PLAN {} -> KnowledgeGraphRebuildPlan;
            Invoke RebuildIndex "rebuildIndex" = KNOWLEDGE_GRAPH_REBUILD_INDEX {} -> KnowledgeGraphRebuildPlan;
            Invoke TaskSummary "taskSummary" = KNOWLEDGE_GRAPH_TASK_SUMMARY {
                project_id: String, task_id: String,
            } -> Option<String>;
            Invoke GraphSnapshot "graphSnapshot" = KNOWLEDGE_GRAPH_SNAPSHOT {
                project_id: Option<String>, known_projection_key: Option<String>,
            } -> Option<KnowledgeGraphSnapshotWire>;
            Invoke GraphProjects "graphProjects" = KNOWLEDGE_GRAPH_PROJECTS {} -> Vec<KnowledgeGraphProjectSummary>;
            Invoke RefreshGraph "refreshGraph" = KNOWLEDGE_GRAPH_REFRESH {
                project_id: Option<String>,
            } -> Option<KnowledgeGraphBuildProgress>;
            Invoke AnswerFromGraph "answerFromGraph" = KNOWLEDGE_GRAPH_ANSWER {
                question: String, project_id: Option<String>, granularity: Option<String>,
                request_id: Option<String>, context: Option<KnowledgeGraphAnswerContext>,
            } -> KnowledgeGraphAnswerResult;
        }
        pushes {
            OnGraphChanged "onGraphChanged" = KNOWLEDGE_GRAPH_CHANGED { project_id: String };
            OnGraphBuildProgress "onGraphBuildProgress" = KNOWLEDGE_GRAPH_BUILD_PROGRESS {
                project_id: String, progress: KnowledgeGraphBuildProgress,
            };
            OnAnswerStream "onAnswerStream" = KNOWLEDGE_GRAPH_ANSWER_STREAM {
                event: KnowledgeGraphAnswerStreamPush,
            };
        }
    }

    /// What a window says on its own account, with no method a screen calls.
    pub mod own ("own") {
        calls {
            /// Something failed in the window. It is sent and not waited for.
            Invoke CrashReport "crashReport" = CRASH_REPORT { record: CrashRecord } -> ();
            /// The user is about to ask for a Command Terminal, so its shell can start. 0.74.0 does not say it.
            Invoke ReadyTransient "readyTransient" = SESSION_READY_TRANSIENT { project_id: String } -> ();
            /// The user picked a card up, or is about to write a new one, which names no task. So the branch it would
            /// start from can be fetched. 0.74.0 does not say it.
            Invoke ReadyBaseBranch "readyBaseBranch" = GIT_READY_BASE_BRANCH {
                project_id: String, task_id: Option<String>,
            } -> ();
            /// The pane has taken the focus an agent is about to type into.
            Send AgentInputArmed "agentInputArmed" = BROWSER_AGENT_INPUT_ARMED { web_contents_id: Number } -> ();
        }
    }
}
