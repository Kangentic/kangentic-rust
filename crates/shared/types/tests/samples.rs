//! Every type reads what `JSON.stringify` wrote of the original's type, and writes the same text back.
//!
//! `fixtures/samples/` holds the samples: each type full, with every optional key missing, and once per
//! member of a union, with every key that may be `null` set to it. `satisfies` ties them to the original's
//! types, and the same goes for the lists of each union's values. Recording does not check that, so run the
//! compiler after a change to a sample:
//!
//! ```text
//! npx tsc --ignoreConfig --noEmit --strict --skipLibCheck --target esnext --module esnext
//!   --moduleResolution bundler --types node crates/shared/types/fixtures/record.ts
//! ```

use std::fmt::Debug;

use kangentic_port_fixtures::{Case, load};
use kangentic_shared_types::*;
use serde::Serialize;
use serde::de::DeserializeOwned;

/// What names a board since 0.77.0, and how it says that there is none. Those versions always write the key.
const SINCE_0_77: [(&str, &str); 7] = [
    ("boardId", "null"),
    ("board_id", "null"),
    ("boardName", "null"),
    ("boardNames", "{}"),
    ("homeBoardId", "null"),
    ("boards", "[]"),
    ("olderCountByBoard", "{}"),
];

fn check_shape<T: Debug + Serialize + DeserializeOwned>(case: &Case, name: &str) {
    let texts: Vec<String> = case.argument(1);
    let written: Vec<String> = texts
        .iter()
        .map(|text| {
            let read: T = serde_json::from_str(text)
                .unwrap_or_else(|error| panic!("{name}: {error}\n{text}"));
            // An `Unknown` writes back whatever it read, so a wrong field in a variant would pass unseen.
            let shown = format!("{read:?}");
            assert!(
                !shown.contains("Unknown("),
                "{name} fell back to Unknown: {text}\n{shown}"
            );
            let written = serde_json::to_string(&read).unwrap();
            SINCE_0_77.iter().fold(written, |written, (key, empty)| {
                let key = format!("\"{key}\":");
                match text.contains(&key) {
                    true => written,
                    false => written
                        .replace(&format!("{key}{empty},"), "")
                        .replace(&format!(",{key}{empty}"), ""),
                }
            })
        })
        .collect();
    case.assert_returns(&written);
}

fn case_of<'a>(cases: &'a [Case], name: &str) -> &'a Case {
    cases
        .iter()
        .find(|case| case.argument::<String>(0) == name)
        .unwrap_or_else(|| panic!("no recording of {name}"))
}

fn names(cases: &[Case]) -> Vec<String> {
    cases.iter().map(|case| case.argument(0)).collect()
}

macro_rules! shapes {
    ($module:ident, $folder:literal; [$($shape:ident),*], [$($values:ident),*]) => {
        mod $module {
            use super::*;

            #[test]
            fn shapes() {
                let cases = load(env!("CARGO_MANIFEST_DIR"), concat!("samples-", $folder));
                assert_eq!(names(&cases), [$(stringify!($shape)),*]);
                $(check_shape::<$shape>(case_of(&cases, stringify!($shape)), stringify!($shape));)*
            }

            #[test]
            fn values() {
                let cases: Vec<Case> = load(env!("CARGO_MANIFEST_DIR"), "union-values")
                    .into_iter()
                    .filter(|case| case.argument::<String>(1) == $folder)
                    .collect();
                assert_eq!(names(&cases), [$(stringify!($values)),*] as [&str; _]);
                $(case_of(&cases, stringify!($values)).assert_returns(&$values::ALL);)*
            }
        }
    };
}

shapes!(accounts, "accounts"; [AgentAccountsConfig, AgentAccount, AgentUsageWindowShape, AgentAccountOverride, AgentAccountsCard, AgentAccountsList, AgentAccountLoginRequest, AgentAccountLoginStart, AgentAccountLoginEnded, AgentAccountKeyFileResult, AgentAccountSwitchResult, AgentAccountPlanCheckResult, AgentAccountSwitched, AgentAccountsAllFull, AgentAccountsFollowing], [AgentAccountOrderMode, AgentAccountKind, AgentAccountsCardKind, AgentAccountStatus, AgentAccountOverrideSource, AgentAccountLoginStartFailedReason, AgentAccountKeyFileResultFailedReason, AgentAccountPlanCheckResultOutcome, AgentAccountContinuationReason]);

shapes!(activity, "activity"; [ActivityReason, ActivityStatsSnapshotRecentTransition, ActivityStatsSnapshotCompensationCounters, ActivityStatsSnapshotRecentPtyChunk, ActivityStatsSnapshot, SessionEvent], [ActivityState, PermissionWaitKind, ActivityStatsSnapshotRecentTransitionReasonKind, EventType, AgentTool, IdleReason, PromptReason, Activity]);

shapes!(agent_runtime, "agent-runtime"; [SubmissionContext, RemoteTranscriptSnapshot, RemoteTranscriptSearch, RemoteTranscriptFile, RemoteResumeSeed, ProgramStatusFacts, SessionStartReport, SessionUsagePatchContextWindow, SessionUsagePatch, ExitSequencePause, ExitSequenceStep, SessionIdCreation, StartupScreenFacts, ResumeEvidenceSummary, ConversationGoneAnswer, ResumeTranscriptFacts, SpawnSessionInputRestoredGrid, SpawnSessionInput], [SubmissionContextCommandInjectionMode, SubmissionContextType, HistoryViewOpenResult, ProgramStatusState, ProgramStatusFactsWorking, SessionResumer, LaunchStartPath, OpeningPromptDelivery, SessionIdCreationOutcome, SessionIdStoreEvidence, SessionIdLoginEvidence, SessionIdHookLoadEvidence, SpawnHookTrust, SpawnPluginMajor, SpawnFolderTrust, SessionIdHookLoadPhase, ResumeEvidenceSummaryTurns, ResumeEvidenceSummaryAgentReport, ResumeEvidenceSummaryTranscript, ResumeEvidenceSummaryCwd, ResumedSessionEnd, ConversationGoneRefusal, ResumeTranscriptFactsFolder, ResumeTranscriptFactsMessages, ResumeAccountMatch]);

shapes!(agents, "agents"; [AgentLiveTelemetryUnsupported, AgentCapabilities, ModelAliasOption, AnswerCapabilities, AgentCallUsage, StoredCliTarget, StoredSshCliTargetRoot, StoredSshCliTarget, StoredWslCliTarget, AgentDetectionInfo, PastedImageCapability, AgentLaunchOptionInfo, AgentRemoteExecutionInfo, AgentExecutionServerAuth, AgentExecutionServer, AgentProjectExecution, ResolvedExecutionTarget, RemoteServerStatus, McpConnectionCheck, McpConnectionFailure, AgentSummarizeInput, AgentSummarizeResult, AgentCommand], [StoredSshCliTargetKind, StoredWslCliTargetKind, AgentDetectionInfoHostStatus, AgentDetectionInfoKangenticMcp, AgentRemoteExecutionInfoAuthKind, AgentRemoteExecutionInfoWorkingDirectoryScope, AgentProjectExecutionMode, AgentCommandSource]);

shapes!(artifacts, "artifacts"; [TaskArtifact, LocalArtifactOriginal, ArtifactLinkCopy, LocalArtifactVersion, LocalArtifact, LocalArtifactPublished, LocalArtifactSummary, LocalArtifactUrls, ArtifactNoteRect, ArtifactBoardSize, ArtifactNoteInput, ArtifactImageInput, ArtifactSendInput, ArtifactSendResult, ArtifactImportFileInput, ArtifactImportProgress, ArtifactsPlace, LocalArtifactsChangedEventShows, LocalArtifactsChangedEvent, ArtifactPublishing, ArtifactPublishEndedEvent, ArtifactBuildEndedEvent, TaskArtifactInput, TaskArtifactChangesRenameItem, TaskArtifactChanges, ViewerVersionRef, ViewerRect, ArtifactPickedElement], [TaskArtifactSource, TaskArtifactNameFrom, LocalArtifactKind, LocalArtifactOriginalKind, ArtifactNoteSender, LocalArtifactPublishedForm, ArtifactSendInputKind, ArtifactSendResultOutcome, ArtifactPublishFailure, ArtifactPublishEndedEventOutcome, ViewerVersionRefOriginal, ViewerFit]);

shapes!(automations, "automations"; [AutomationConfig, ColumnAutomation, AutomationTaskFilter, AutomationWriteInput, AutomationRunFailure, AutomationRun, AutomationRunCheck, AutomationRunAgainResult, AutomationInterruptedSummary], [AutomationType, AutomationTrigger, AutomationConfigWorkingDir, AutomationConfigMethod, TextMatchSource, AutomationRunFailureStatus, AutomationRunStatus, BackgroundCallJob, BackgroundCallOutcome]);

shapes!(backlog, "backlog"; [BacklogTask, BacklogAttachment, BacklogTaskCreateInputPendingAttachment, BacklogTaskCreateInput, BacklogTaskUpdateInputPendingAttachment, BacklogTaskUpdateInput, BacklogPromoteInput, BacklogDemoteInput], []);

shapes!(board_config, "board-config"; [BoardColumnConfig, BoardTextMatch, BoardAutomationCondition, BoardAutomationFilter, BoardFilterListObject, BoardFilterList, BoardTextPatterns, BoardTextMatchCondition, BoardAutomationConfigCondition, BoardAutomationConfig, BoardFirstMessageConfig, BoardColumnAutomations, BoardActionConfig, BoardTransitionConfig, ShortcutConfig, BoardProfileEntry, BoardProfile, BoardConfig, BoardServeConfig], []);

shapes!(board_prompts, "board-prompts"; [BoardPromptSendResult, LegacyBoardPrompt, LegacyBoardPromptLibraryBuiltIn, LegacyBoardPromptLibrary, OwnPromptEntry, StarterPromptEntry, BoardPromptEntry, BoardPromptFiles, BoardPromptInput, BoardPromptChange, BoardPromptChangeResult], [BoardPromptSendResultOutcome, PromptStarterId, BoardPromptScope, BoardPromptChangeResultInvalidReason, BoardPromptChangeResultDuplicateNameReason, BoardPromptChangeResultStaleReason]);

shapes!(bridge, "bridge"; [DevSeedKnowledgeGraphOptions, DevSeedKnowledgeGraphRealOptions, DevSeedKnowledgeGraphRealOutcome, LocalArtifactsCopyPictureCrop, AttachmentsAddInput, SessionsSpawnInput, SessionsKillTransientOptions, ShellGetAvailableResultItem, ShellExecResult, GitDetectResult, GitResolveRefOptions, WindowCaptureRegionRect, McpServerCheckConnectionOptions, BacklogAttachmentsAddInput, BacklogImportSourcesAddInput, BacklogImportSourcesUpdateInput, WorkflowsUpdateTaskInput, TaskDetailOwnershipSyncOwnedEntry, SshDetectClientOptions, BoardConfigGetShortcutsResultItem, BrowserCaptureAndSendResult, BrowserGetUrlsResult, TranscriptsGetResult], [KeybindingsProbeGlobalResultValue, UpdaterCheckForUpdateReason, BoardConfigGetShortcutsResultItemSource, BoardConfigSetShortcutsTarget]);

shapes!(browser, "browser"; [GuestMouseButtonEvent, BrowserPickedElementRect, BrowserPickedElementAncestor, BrowserPickedElement, BrowserCaptureInput, BrowserAnnotationPoint, BrowserAnnotationStroke, BrowserAnnotationItem, BrowserAnnotation, BrowserAnnotationDraft, BrowserAnnotationViewport, BrowserAnnotationSendInput, CommandTerminalBrowserState, BrowserPaneRegisterInput, BrowserViewportOverrideRequested, BrowserViewportOverrideMeasured, BrowserViewportOverride, BrowserOffscreenSurface, BrowserDownloadDone], [GuestMouseButtonEventButton, GuestMouseButtonEventPhase, BrowserPaneVisibility, BrowserPaneOpenPurpose, BrowserViewportOverrideMechanism, BrowserDownloadDoneState, BrowserCrashKind, GuestBrowserShortcut]);

shapes!(command_terminal, "command-terminal"; [CommandTerminalPanelGeometry, CommandTerminalPanelPlaces, CommandTerminalHistoryEntry, CommandTerminalHistorySearchHit, CommandTerminalHistorySearchResult, CommandTerminalRailState], [CommandTerminalPanelShape]);

shapes!(config, "config"; [NotificationConfigDesktop, NotificationConfigToasts, NotificationConfig, ArtifactsConfig, DesignGuideChange, DesignGuideEdit, DesignGuideChangedEvent, DesignAgentConfig, OnboardingBaseline, AppConfigTerminal, AppConfigAgent, AppConfigSidebar, AppConfigGit, AppConfigMcpServer, AppConfigContextBar, AppConfigBacklogPriority, AppConfigBacklog, AppConfigBrowser, AppConfigDeveloper, AppConfigBrowserAutomation, AppConfigDevServer, AppConfigKnowledgeGraph, AppConfigAutomation, AppConfigWorkflows, AppConfigDictation, AppConfigMobileBridge, AppConfigWindowBounds, AppConfigPopOutBoundBounds, AppConfigPopOutBound, AppConfig, DictationConfig, SerializedWorkspaceWindowGeometry, SerializedWorkspaceWindowRestoreGeometry, SerializedWorkspaceWindow, SerializedWorkspaceTileTreeRect, SerializedWorkspace, SerializedTileNode, ConfigSetResult, LanguageInfo], [NotificationEventKey, NotificationSound, WindowLightDismiss, ColumnWidth, LinkClickTarget, ArtifactsOnDone, OnboardingStepKey, AppConfigBoardLayout, AppConfigCardDensity, AppConfigCardPreview, AppConfigGraphicsAccelerationOffBy, AppConfigDiffViewMode, AppConfigDiffFileSort, TerminalCursorStyle, AppConfigDictationExperience, AppConfigMobileBridgeRelayMode, SerializedWorkspaceWindowKind, SerializedWorkspaceWindowState, SerializedTileNodeSplitDirection, AppLocale]);

shapes!(connections, "connections"; [AsanaAuthStatus, JiraAuthStatus, BoardConnectPrefill, AsanaSetPatInput, AsanaSetPatResult, LinearAuthStatus, LinearSetApiKeyInput, LinearConnectResult, LinearTeamSummary, LinearListTeamsResult, JiraSignInInput, JiraSignInResult, JiraDetectSiteResult, JiraConnectInput, JiraConnectResult, TrelloAuthStatus, TrelloConnectInput, TrelloConnectResult, TrelloSignInResult, TrelloOpenApprovalInput, TrelloBoardSummary, TrelloListBoardsResult, GitLabAuthStatus, GitLabDetectServerResult, GitLabConnectTokenInput, GitLabConnectResult, BitbucketAuthStatus, BitbucketDetectServerResult, BitbucketConnectTokenInput, BitbucketConnectResult], [JiraAuthStatusReason, LinearAuthStatusKind, JiraDeployment, JiraConnectMethod, JiraConnectErrorCode, TrelloConnectKind, TrelloConnectResultField, GitLabAuthStatusReason, GitLabDetectServerResultFailedCode, GitLabConnectErrorCode, BitbucketDeployment, BitbucketAuthStatusReason, BitbucketDetectServerResultFailedCode, BitbucketConnectErrorCode]);

shapes!(dev, "dev"; [DevSeedGitChangesResult, DevSeedKnowledgeGraphResult, DevSeedKnowledgeGraphRealResult, DevSeedKnowledgeGraphRealUnavailable, DevSeedKnowledgeGraphDemoPlanProjectTask, DevSeedKnowledgeGraphDemoPlanProjectBacklogItem, DevSeedKnowledgeGraphDemoPlanProjectSession, DevSeedKnowledgeGraphDemoPlanProject, DevSeedKnowledgeGraphDemoPlan, DevSeedKnowledgeGraphDemoResultProject, DevSeedKnowledgeGraphDemoResult, DevSeedUsageDataResult, DevSeedArtifactsResult, DevSeedLargeConversationResult], []);

shapes!(diagnostics, "diagnostics"; [HostMemorySample, CrashNotice, GpuGraphicsStatus, RendererErrorContext, LogEntry, CrashRecordVersions, CrashRecord, DescriptorReadingValue, DescriptorReading, ProcessMetricsVersions, ProcessMetricsMainDescriptorTable, ProcessMetricsMain, ProcessMetricsProcessCpu, ProcessMetricsProcessMemory, ProcessMetricsProcess, ProcessMetrics, IpcPayloadTruncated, IpcLogEntryArgsObject, IpcLogEntryArgs, IpcLogEntryError, IpcLogEntry, WorktreeRecord, ProjectWorktrees], [CrashNoticeKind, RendererErrorContextBoundary, LogEntryLevel, LogEntrySource, CrashRecordKind, CrashRecordSource, DescriptorReadingValueFull, DescriptorKind, IpcLogEntryDirection]);

shapes!(dialogs, "dialogs"; [SelectFolderOptions, SelectFileOptions, NotificationInput, CustomSoundPick], []);

shapes!(dictation, "dictation"; [DictationEngineInfo, DictationHardwareProfile, DictationRemoteEndpoint, DictationStartOptions, DictationStartResult, DictationStartRefusal, DictationStartOutcome, DictationModelOption, DictationInfo, DictationModelProgress, DictationHoldTrace], [DictationEngineId, DictationEngineMode, DictationEngineTier, DictationHardwareProfileGpu, DictationStartRefusalRefused, DictationModelEngineKind, DictationAccuracyLabel, DictationModelProgressStatus, DictationHoldEndReason, DictationHoldTracePhase, DictationHoldTraceTargetKind, DictationMicPermission, DictationMode, ModelLicenseId]);

shapes!(git, "git"; [ChangesCommentInput, ChangesCommentResult, GitDiffFileEntry, GitPendingChangesInput, GitPendingChangesResult, GitBranchSummaryInput, GitLastCommit, GitBranchSummaryResult, GitWorktreeHeadInput, GitWorktreeHeadResult, GitCommitGraphInput, GitCommitGraphCommit, GitCommitGraphResult, GitDiffRange, GitTaskChangesFile, GitTaskChangesInput, GitTaskChangesResultTotals, GitTaskChangesResult, GitDiffFilesInput, GitDiffFilesResult, GitFileContentInput, GitFileContentResult, GitFileImageInputKnownFingerprints, GitFileImageInput, GitImageSide, GitImageContentResult, GitFileHistoryInput, GitFileHistoryCommit, GitFileHistoryResult, GitBlameInput, GitBlameLine, GitBlameResult, GitBranchChoice, GitResolveRefResult, GitActionTarget, GitCommitInput, GitActionResultDonePullRequest, GitActionResult, GitCreatePullRequestInput, GitDraftInput, GitDraftResult, GitStageFilesInputPaths, GitStageFilesInput, GitFileSnapshot, GitDiscardFileInput, GitWorkPrHead, GitWorkStateInput, GitWorkState], [ChangesCommentView, ChangesCommentResultOutcome, GitDiffStatus, GitTaskChangesEmptyReason, GitDiffScope, ChangesFileGroup, GitResolveRefFailure, GitResolveRefResultOkKind, GitActionStep, GitDraftKind, GitStageFilesInputPathsAll]);

shapes!(imports, "imports"; [ImportSource, ExternalIssue, FileAttachmentRef, ImportFetchInput, ImportFetchResult, ImportExecuteInputIssue, ImportExecuteInput, ImportExecuteResult, ImportCacheQuery, ImportReconcileInput, ImportCachedResult, ImportReconcileResult, ImportCheckCliResult], [ExternalSource, ImportSourceScopeKind, ExternalIssueStateCategory, ImportFetchInputState, ImportReconcileInputMode]);

shapes!(knowledge_graph, "knowledge-graph"; [KnowledgeGraphModelStatus, KnowledgeGraphNode, KnowledgeGraphClustering, KnowledgeGraphCluster, KnowledgeGraphEdge, KnowledgeGraphCoverageBucket, KnowledgeGraphCoverageSummary, KnowledgeGraphProjectionNodeNeighborItem, KnowledgeGraphProjection, KnowledgeGraphIndexCorpusSummary, KnowledgeGraphIndexCounts, KnowledgeGraphIndexSummary, KnowledgeGraphRelatedTaskPassage, KnowledgeGraphRelatedTask, KnowledgeGraphAnswerHistoryTurn, KnowledgeGraphAnswerContext, KnowledgeGraphAnswerPrewarm, KnowledgeGraphAnswerResult, KnowledgeGraphAnswerStreamEvent, KnowledgeGraphAnswerStreamPush, KnowledgeGraphProjectSummary, KnowledgeGraphBuildProgress, KnowledgeGraphSnapshot, KnowledgeGraphSnapshotWire, KnowledgeGraphStatus, KnowledgeGraphRebuildPlan, KnowledgeGraphSourcesStatus, KnowledgeGraphSourceStatus, KnowledgeGraphCodeStatus, KnowledgeGraphSummaryCounts, KnowledgeGraphSummaryStatus, SummaryChoice, SummaryChoiceCount], [KnowledgeGraphSemanticState, KnowledgeGraphModelState, KnowledgeGraphAcceleration, KnowledgeGraphNodeOutcome, KnowledgeGraphGranularity, KnowledgeGraphCoverageBucketTone, KnowledgeGraphIndexCorpus, AnswerSetupGap, KnowledgeGraphBuildProgressStage, KnowledgeGraphCodeStatusState, KnowledgeGraphSummaryCountsState, EmbeddingTier]);

shapes!(mobile, "mobile"; [MobileBridgeStatus, MobileStartPairingResult, MobilePairedDevice, MobilePairingSasPayload, MobilePairingConfirmedPayload, MobilePairingEndedPayload], [MobileCapabilityVerb, MobileAccessLevel, MobileBridgeTransportState, MobileDeviceConnectionState, MobilePairingEndedPayloadKind]);

shapes!(monitor, "monitor"; [MonitorLastEvent, MonitorRowWorkflow, MonitorRowTrack, MonitorSessionRow, MonitorSnapshot, TaskDetailOwner, TaskDetailDestination, TaskDetailRemoteOwner, TaskDetailBundleShortcut, TaskDetailBundleConfig, TaskDetailBundle, MonitorView], [MonitorStateBucket, MonitorLayout, MonitorGroupBy, MonitorSort, TaskDetailHost, TaskDetailBundleShortcutSource]);

shapes!(permissions, "permissions"; [AgentPermissionEntry], [PermissionMode]);

shapes!(pop_out, "pop-out"; [PopOutDescriptor, PopOutAdoption], [PopOutKind]);

shapes!(processes, "processes"; [DevPortLease, LeftoverProcess, LeftoverProcessReport, LeftoverStopSettled, StopScriptFailure, StopScriptFailedEvent], [LeftoverKeptReason, LeftoverProcessOutcome, LeftoverProcessPlace, LeftoverStopOutcome]);

shapes!(projects, "projects"; [ProjectGroup, ProjectGroupCreateInput, Project, ProjectSearchEntry, ProjectSearchEntriesInput, ProjectSearchEntriesResult, ProjectRelocateOptions, ProjectFolderLeft, ProjectDeleteResult, ProjectRelocateResult, ProjectMoveProgress, ProjectCreateInput, ProjectOpenByPathOverrides, ProjectPathProbe, ProjectEnsureGitResult], [ProjectSearchEntryKind, ProjectRelocateMode, ProjectRelocateWarning, ProjectMoveProgressPhase]);

shapes!(pull_requests, "pull-requests"; [PRHead, PRCheck, PRChecksSignInRequired, PRChecks, PRCreateBlock, PrChecksSendResult], [PRState, PRMergeReadiness, PRCheckStatus, PRCreateBlockKind, PrChecksSendResultOutcome, PRLinkStatus]);

shapes!(releases, "releases"; [UpdateBlockedInfo, UpdateStatus, ReleaseHistoryEntry, ReleaseHistoryResult, AnnouncementLink, AnnouncementSection, Announcement, AnnouncementArchiveEntry, AnnouncementsChangedPayload], [UpdatePhase, AnnouncementPlatform]);

shapes!(search, "search"; [SearchRequest, SearchHit], [SearchRequestScope, SearchRequestMode, SearchHitTaskSnippetField, SearchHitBacklogSnippetField, SearchHitConversationMatchKind, SearchHitKind]);

shapes!(sessions, "sessions"; [ConversationExpiredNotice, ShellPaneOwner, Session, SessionRecord, PerToolStat, HandoffRecord, SessionResizeResultHeld, SessionResizeResult, SentSessionMessage, SessionSummary, SessionDisplayState, QueueTask, QueueColumnLine, QueueSnapshot, SpawnRemote, SpawnTransientSessionInput, SpawnTransientSessionResult, HostFile, SessionInjectSettingsInput, SessionInjectSettingsResult], [SessionStatus, PtyResizeOrigin, SessionRecordStatus, SuspendedBy, StartBlockedReason, SentSessionMessageStatus, SentSessionMessageAgent, SpawnWarningKind]);

shapes!(ssh, "ssh"; [ProjectRemote, SshHost, SshHostStatus, SshHostProgram, SshClientStatus, SshHostKeyProbe, SshSignIn, SshHostAddInput, SshHostUpdateInput, SshConfigHost, SshDirectoryEntry, SshDirectoryListing, SshRemoteFolderProbe, SshHostCreateInput, SshClearHostDataResult], [ValueLocation, SshHostConnectionState]);

shapes!(swimlanes, "swimlanes"; [Swimlane, AutoCommandResultNotice, Action, ActionConfig, SwimlaneTransition, SwimlaneCreateInput, SwimlaneUpdateInput, ActionCreateInput, ActionUpdateInput], [SwimlaneRole, SessionTarget, SessionSpawnStrategy, PlanApproval, AutoCommandMode, AutoCommandState, ActionType, ActionConfigWorkingDir, ActionConfigMethod]);

shapes!(task_report, "task-report"; [TaskReportColumn, TaskReportActivitySplit, TaskReportVisit, TaskReportRouteColumn, TaskReportActivityBand, TaskReportActivity, ConversationTabRequest, TaskReportRun, TaskReportConversation, TaskReportAgentUsage, TaskReportBackgroundCall, TaskReportRunsTotal, TaskReportAgentsTotal, TaskReportBackgroundCallsTotal, TaskReportTotals, TaskReportSummaryState, TaskReportKnowledgeCommit, TaskReportKnowledge, TaskLastMessage, TaskReport], [TaskReportActivityKind, TaskReportAgentKind, TaskReportAgentTokenSource, TaskReportCallOutcome]);

shapes!(tasks, "tasks"; [TaskIssueLink, TaskIssueLinkChanges, Task, TaskDetailViewState, TaskAttachment, TaskCreateInputPendingAttachment, TaskCreateInput, TaskWorkflowMembership, TaskUpdateInput, ResolveIssueLinkResult, TaskResolvePrResult, TaskSetRuntimeOverrideInput, TaskSetRuntimeOverrideResult, TaskSwitchBranchInput, TaskUpdateFromBaseInput, TaskUpdateFromBaseResult, TaskMoveInput, TaskMoveProvenance, TaskLink, TaskMoveRecord, TaskUnarchiveInput, ArchivedTasksPreview, BoardArchivedPreview, TaskBulkDeleteFailure, TaskBulkDeleteResult, TaskBulkDeleteProgress], [TaskRunMode, WorktreeSkipReason, TaskDetailViewStateChangesViewMode, IssueLinkRefusal, TaskSetRuntimeOverrideResultOkMode, TaskUpdateFromBaseResultFixedBaseBaseKind, TaskMoveRecordOrigin, IssueTracker]);

shapes!(theme, "theme"; [ThemeChoice, TerminalColorOverrides], [ThemeMode]);

shapes!(transcripts, "transcripts"; [SessionHistoryParseResult, TranscriptTurnUsage, ConversationTurnUsageRecord, SubagentUsageTotals, TaskFanOut, AssistantMessageTrailEntry, TranscriptEntryOrigin, TranscriptEarlierHistory, TranscriptEntry, TranscriptBlock, TranscriptQuestionAnswer, TranscriptGetRequest, TranscriptGetResponse, ConversationExtent, TranscriptPageRequest, TranscriptHistoryPage, TranscriptPageResponse, TranscriptLocateRequest, TranscriptLocateResponse, TranscriptTimelineRequest, TranscriptTimelineResponseOkSample, TranscriptTimelineResponse, TranscriptUnchangedResponse, TranscriptDeltaResponse, ConversationSessionMeta], [TranscriptToolApproval, TranscriptTimestampPrecision, TranscriptSystemSubtype, TranscriptSource, TranscriptUnavailableReason, TranscriptPageDirection, TranscriptPageUnavailableReason]);

shapes!(usage, "usage"; [RateLimitWindow, SessionUsageContextWindow, SessionUsageCost, SessionUsageModel, SessionUsage, TranscriptUsage, TranscriptToolCounts, UsageStatsScope, UsageDayDrill, UsageCustomWindow, UsageKpis, TokenSeriesPoint, CostSeriesModelSlice, CostSeriesPoint, ModelUsageBreakdown, AgentUsageBreakdown, EffortUsageBreakdown, ProjectUsageSummary, LiveSessionRow, UsageDashboardStatsLiveLedgerBaseline, UsageDashboardStatsSkippedProject, UsageDashboardStats, DesignAgentUsageTotals, DesignAgentModelEffortUsage, DesignAgentUsage, BackgroundModelCount, BackgroundCallTotals, BackgroundJobUsage, BackgroundDayUsage, BackgroundUsage], [RateLimitWindowIconKind, UsageTimePeriod, UsageStatsScopeKind]);

shapes!(workflows, "workflows"; [WorkflowTaskRunSettings, WorkflowDraftTask, WorkflowDraftLink, WorkflowDraft, Workflow, WorkflowReopenedTask, WorkflowReopenNoticeEvent, WorkflowAgentFailure, WorkflowFinishedTakeIn, WorkflowStartReport, WorkflowPauseReport, WorkflowResumeReport, WorkflowDeleteOptions, WorkflowDeleteFailure, WorkflowDeleteReport, WorkflowRouteStep, WorkflowStepWait, WorkflowStepPlan, WorkflowColumnEnd, WorkflowBoardEnds, WorkflowJoinCandidateColumn, WorkflowJoinCandidate, WorkflowViewTask, TaskPlanApprovalColumn, TaskPlanApproval, WorkflowViewLink, WorkflowStartedWaiter, WorkflowDetail, WorkflowAgentStatus, WorkflowSummary, WorkflowPausedTask, ProjectPausedTask, PausedTasksByProject, WorkflowListEntry, WorkflowStalledTask, WorkflowAgentSummary, WorkflowBoardTask, WorkflowTaskInput, WorkflowCanvasPosition, WorkflowSupersession, WorkflowChangedEvent, WorkflowCompletedEvent, WorkflowStalledEvent], [WorkflowState, WorkflowReopenNoticeEventKind, WorkflowRouteStepState, WorkflowStepWaitValue, WorkflowTaskPlace, WorkflowJoinCandidatePlace, WorkflowPausedTaskSuspendedBy, WorkflowAgentSummaryState]);

/// What the desktop app added after 0.74.0.
#[test]
fn the_newer_types_are_the_original_s() {
    let cases = load(env!("CARGO_MANIFEST_DIR"), "newer/samples");
    assert_eq!(
        names(&cases),
        [
            "SpawnSessionInput",
            "SessionsSpawnInput",
            "SessionEvent",
            "ProjectFolderLeft"
        ]
    );
    check_shape::<SpawnSessionInput>(&cases[0], "SpawnSessionInput");
    check_shape::<SessionsSpawnInput>(&cases[1], "SessionsSpawnInput");
    check_shape::<SessionEvent>(&cases[2], "SessionEvent");
    check_shape::<ProjectFolderLeft>(&cases[3], "ProjectFolderLeft");

    let cases = load(env!("CARGO_MANIFEST_DIR"), "newer/values");
    assert_eq!(
        names(&cases),
        [
            "AgentStartupScreen",
            "ProgramStatusFactsLastScreen",
            "RendererChoiceSource",
        ]
    );
    cases[0].assert_returns(&AgentStartupScreen::ALL);
    cases[1].assert_returns(&ProgramStatusFactsLastScreen::ALL);
    cases[2].assert_returns(&RendererChoiceSource::ALL);
}
