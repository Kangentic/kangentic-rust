//! What an agent's adapter declares, and which of the optional members it has.

use kangentic_agent_launch::hooks::FileChangeTool;
use kangentic_agent_launch::launch::RemoteFileDeclaration;
use kangentic_shared_domain::agent::BackgroundCommandSupport;
use kangentic_shared_types::{
    AgentDetectionInfoKangenticMcp, AgentLaunchOptionInfo, AgentLiveTelemetryUnsupported,
    AgentPermissionEntry, AnswerCapabilities, ExitSequencePause, ExitSequenceStep, PermissionMode,
};

use super::types::{HungTurnSpec, PromptDelivery};

/// Declares [`Feature`] with the name each member has in the original.
macro_rules! features {
    ($($(#[$meta:meta])* $feature:ident = $member:literal,)+) => {
        /// A member of `AgentAdapter` that an adapter may leave out: a flag, or a method. The original asks
        /// `if (adapter.x)` of both, so this says whether that holds.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum Feature {
            $($(#[$meta])* #[doc = concat!("`", $member, "`")] $feature,)+
        }

        impl Feature {
            pub const ALL: &'static [Self] = &[$(Self::$feature,)+];

            /// The member's name in the original.
            #[must_use]
            pub const fn member(self) -> &'static str {
                match self {
                    $(Self::$feature => $member,)+
                }
            }
        }
    };
}

features! {
    AbandonsFreshSession = "abandonFreshSession",
    Accounts = "accounts",
    AnswersFromContext = "answerFromContext",
    ApprovesPlanTools = "mayApprovePlanTool",
    ArtifactPublishing = "artifactPublishing",
    AttachesToSession = "attachSession",
    BuildsEnv = "buildEnv",
    CapturesInteractiveSessionId = "capturesInteractiveSessionId",
    ConfiguredModel = "configuredModelFromCommand",
    CreatesSessionId = "createSessionId",
    DeclinesExternalImports = "declineExternalInstructionImports",
    DeliversSessionStartContext = "deliversSessionStartContext",
    DescribesResumeTranscript = "describeResumeTranscript",
    DescribesStartupFailure = "describeStartupFailure",
    DiscoversCapabilities = "discoverCapabilities",
    FindsBackgroundSession = "backgroundSessionOf",
    FirstPromptMayBeTyped = "firstPromptMayBeTyped",
    IdentifiesUserSetupFailure = "identifyUserSetupFailure",
    InjectsSettings = "getInjectionSequence",
    KangenticMcpBlockedReason = "kangenticMcpBlockedReason",
    KangenticMcpMissesFirstTurn = "kangenticMcpMissesFirstTurn",
    LocatesResumeHistoryFile = "locateResumeHistoryFile",
    ModelDisplayName = "modelDisplayName",
    NamesMissingConversation = "namesMissingConversation",
    NamesStartupScreen = "namesStartupScreen",
    OpensAnswerSession = "openAnswerSession",
    ParsesSubagentUsage = "parseSubagentUsage",
    ParsesTranscript = "parseTranscript",
    ParsesTranscriptWindow = "parseTranscriptWindow",
    ProbesAuth = "probeAuth",
    PromptHoldingKeys = "promptHoldingKeys",
    ProvesConversationGone = "proveConversationGone",
    ProvesConversationGoneOnHost = "proveConversationGoneOnHost",
    ProvesConversationGoneWithoutReportedPath = "provesConversationGoneWithoutReportedPath",
    ReadsQueuedUserMessages = "readQueuedUserMessages",
    ReadsTranscriptPage = "readTranscriptPage",
    RemoteExecution = "remoteExecution",
    ReportsAgentStart = "reportsAgentStart",
    ReportsCapabilityChanges = "onCapabilitiesChanged",
    ReportsCompaction = "reportsCompaction",
    ReportsLaunchSessionId = "reportsLaunchSessionId",
    ReportsRateLimits = "reportsRateLimits",
    ResolvesResumableSessionId = "resolveResumableSessionId",
    RestoresPermissionModeOnResume = "restoresPermissionModeOnResume",
    RunningHomeMayHoldConversation = "runningHomeMayHoldConversation",
    RunsCallsInOrder = "runsCallsInOrder",
    ScopesTranscriptReadsByTime = "scopesTranscriptReadsByTime",
    StartupScreenWaitsOnUser = "startupScreenWaitsOnUser",
    StatedPermissionModeWinsOnResume = "statedPermissionModeWinsOnResume",
    StatsSubagentTranscripts = "statSubagentTranscripts",
    StopsBackgroundSession = "stopBackgroundSession",
    Summarizes = "summarize",
    SupportsCallerSessionId = "supportsCallerSessionId",
    SupportsPlanAutoApproval = "supportsPlanAutoApproval",
    SupportsReadOnlyLaunch = "supportsReadOnlyLaunch",
    SupportsReadableDirectories = "supportsReadableDirectories",
    SupportsWslCli = "supportsWslCli",
    SweepsRemovedFolderTrust = "sweepRemovedFolderTrust",
    TakesProjectRelocation = "onProjectRelocated",
    TakesSpawnFolderTrust = "takeSpawnFolderTrust",
    TakesSpawnHookTrust = "takeSpawnHookTrust",
    TakesSpawnPluginMajor = "takeSpawnPluginMajor",
    TakesSystemPrompt = "takesSystemPrompt",
    TakesWorktreeRemoval = "onWorktreeRemoved",
    TranscriptToolCounts = "transcriptToolCounts",
    TranscriptToolResultTokens = "transcriptToolResultTokens",
    TranscriptToolResultsWritten = "transcriptToolResultsWritten",
    TranscriptUsage = "transcriptUsage",
    UsageFromOutput = "usageFromOutput",
}

/// The readonly members of `AgentAdapter`, and the methods that always answer the same.
#[derive(Debug, Clone, PartialEq)]
pub struct AgentFacts {
    pub name: &'static str,
    pub display_name: &'static str,
    /// `sessions.session_type`
    pub session_type: &'static str,
    /// Empty for an agent that names none.
    pub process_names: &'static [&'static str],
    pub resume_prompt_delivery: PromptDelivery,
    /// `None` is the command line.
    pub fresh_prompt_delivery: Option<PromptDelivery>,
    pub permissions: Vec<AgentPermissionEntry>,
    pub default_permission: PermissionMode,
    /// `None` for an agent that does not run on a host.
    pub remote_cli_name: Option<&'static str>,
    pub remote_files: Option<RemoteFileDeclaration>,
    pub launch_options: Vec<AgentLaunchOptionInfo>,
    /// `None` for an agent without the app's tools.
    pub kangentic_mcp: Option<AgentDetectionInfoKangenticMcp>,
    pub design_model: Option<&'static str>,
    pub design_effort: Option<&'static str>,
    pub exit_sequence: Vec<ExitSequenceStep>,
    pub prompt_end_keys: Option<&'static str>,
    pub hung_turn: Option<HungTurnSpec>,
    pub background_commands: Option<BackgroundCommandSupport>,
    /// `transcriptHasTimestamps !== false`
    pub transcript_has_timestamps: bool,
    /// `subagentSpawnToolName`, a text or a list there. Empty for an agent without subagents.
    pub subagent_spawn_tools: &'static [&'static str],
    pub file_change_tools: Vec<FileChangeTool>,
    /// `canVerifySlashSubmission()`. `None` where the agent does not say, as in the two below.
    pub can_verify_slash_submission: Option<bool>,
    pub can_escalate_on_verification_failure: Option<bool>,
    pub requires_agent_session_id_for_verification: Option<bool>,
    pub live_telemetry_unsupported: Option<AgentLiveTelemetryUnsupported>,
    pub pasted_image_native_extensions: &'static [&'static str],
    pub pasted_image_reference_template: Option<&'static str>,
    pub answer_capabilities: Option<AnswerCapabilities>,
    /// `runtime.reportsTurnEnd`
    pub reports_turn_end: bool,
    pub features: &'static [Feature],
}

impl AgentFacts {
    /// Whether the adapter has the member, and it is not `false`.
    #[must_use]
    pub fn has(&self, feature: Feature) -> bool {
        self.features.contains(&feature)
    }
}

/// An exit sequence that is keys alone.
pub(super) fn keys(sequence: &[&str]) -> Vec<ExitSequenceStep> {
    sequence
        .iter()
        .map(|keys| ExitSequenceStep::Keys((*keys).to_owned()))
        .collect()
}

pub(super) fn pause(delay_ms: u32) -> ExitSequenceStep {
    ExitSequenceStep::Pause(ExitSequencePause {
        delay_ms: delay_ms.into(),
    })
}
