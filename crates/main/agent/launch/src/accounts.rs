//! What an adapter says about the accounts of its agent: where a login lives, what every account shares, and how
//! to ask who is signed in and how much of a plan is used.
//!
//! An adapter without any of this has no accounts in the app. What an agent cannot do is `None` here.

use std::error::Error;
use std::pin::Pin;
use std::sync::Arc;

use indexmap::{IndexMap, IndexSet};
use kangentic_agent_common::Platform;
use kangentic_agent_common::shared::cli_output_shape::UnreadableCliOutput;
use kangentic_agent_common::utility_process::off_main_exec::ExecRunFailure;
use kangentic_shared_types::{AgentUsageWindowShape, Number, RateLimitWindow};
use serde::Serialize;
use serde_json::{Map, Value};

use crate::js;

/// A JSON object of a CLI.
pub type JsonRecord = Map<String, Value>;

/// What a CLI run of an adapter ends with.
pub type AccountRun<Answer, Failure> =
    Pin<Box<dyn Future<Output = Result<Answer, Failure>> + Send>>;

/// An error of any kind, with a text of its own.
pub type AnyError = Box<dyn Error + Send + Sync>;

/// One path from another.
pub type PathOf = Arc<dyn Fn(&str) -> String + Send + Sync>;
/// The text of a file, from the path of the home.
pub type TextFromHome = Arc<dyn Fn(&str) -> Option<String> + Send + Sync>;
/// Whether the words of a failure mean something.
pub type IsFailureOf = Arc<dyn Fn(&str) -> bool + Send + Sync>;

/// One entry of an account folder, and how it follows the agent's own home.
///
/// A copy or a derived file goes one way, from the home to the account. So what a session changes in it is
/// replaced at the next start on that account.
#[derive(Clone)]
pub struct SharedEntry {
    /// Its path in the data folder of a home, with `/` between parts. `..` leads beside that folder.
    pub name: String,
    pub how: SharedHow,
}

#[derive(Clone)]
pub enum SharedHow {
    /// A link to the folder in the home, which is made when the home has none.
    LinkDir {
        /// Holds conversations. Without its link the account is not used, so that no session writes where the
        /// app cannot read.
        conversation_bearing: bool,
        /// The platforms that have it. `None` for all.
        only_on: Option<Vec<Platform>>,
    },
    /// A hard link to a file the CLI only appends to. Saving by a rename would break it.
    HardlinkFile { holds: HardlinkHolds },
    /// A copy, made again before each start.
    CopyFile(CopyFile),
    /// A JSON file made from the home's, again before each start.
    DeriveJson(Box<DeriveJson>),
    /// A file whose text comes from the path of the home. `None` for no file.
    Text(TextFromHome),
    /// A real folder of the account, for a CLI that does not write through a link.
    OwnDir,
}

/// What a [hard link](SharedHow::HardlinkFile) leads to. An account whose prompt history cannot be linked is
/// marked. For another file it is only reported.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HardlinkHolds {
    #[default]
    PromptHistory,
    Other,
}

#[derive(Clone, Default)]
pub struct CopyFile {
    /// The account is not used without a copy, because the file says where conversations go.
    pub required: bool,
    /// Changes the text on its way into the account.
    pub transform: Option<PathOf>,
    /// The user sets things in it, so a copy over a change made on the account is reported.
    pub report_replaced: bool,
}

/// Makes the file of an account from the one of the home and the account's own.
pub type DeriveFile =
    Arc<dyn Fn(&JsonRecord, &JsonRecord, &mut DeriveContext) -> JsonRecord + Send + Sync>;
/// Takes what a user sets in a file out of it.
pub type UserParts = Arc<dyn Fn(&JsonRecord) -> JsonRecord + Send + Sync>;
/// Reads the text of a file.
pub type ParseFile = Arc<dyn Fn(&str) -> Option<JsonRecord> + Send + Sync>;
/// Work on a file of a CLI.
pub type LockedWork<'work> = Pin<Box<dyn Future<Output = Result<(), AnyError>> + Send + 'work>>;
/// Does work on the file at a path under the lock the CLI itself takes on it.
pub type FileLock =
    Arc<dyn for<'work> Fn(&str, LockedWork<'work>) -> LockedWork<'work> + Send + Sync>;

#[derive(Clone)]
pub struct DeriveJson {
    /// The file in the home, from the path of the home, when it is not the entry's name.
    pub source_path: Option<PathOf>,
    /// The file of the account, from the path of its folder, when it is not the entry's name.
    pub target_path: Option<PathOf>,
    pub derive: DeriveFile,
    /// What a user sets in the file, by names of the adapter's own. Without it no change is reported.
    pub user_parts: Option<UserParts>,
    /// A part only the account changed stays the account's. Needs `user_parts`.
    pub keep_account_parts: bool,
    /// The name its writes are reported under, when not the usual `agent_account_state`.
    pub write_source: Option<String>,
    pub lock: Option<FileLock>,
    /// For a CLI that takes more than plain JSON.
    pub parse: Option<ParseFile>,
    /// The account is not used when the home's file cannot be read, because it guards conversations.
    pub required: bool,
}

impl DeriveJson {
    /// An entry with `derive` alone.
    #[must_use]
    pub fn new(
        derive: impl Fn(&JsonRecord, &JsonRecord, &mut DeriveContext) -> JsonRecord
        + Send
        + Sync
        + 'static,
    ) -> Self {
        Self {
            source_path: None,
            target_path: None,
            derive: Arc::new(derive),
            user_parts: None,
            keep_account_parts: false,
            write_source: None,
            lock: None,
            parse: None,
            required: false,
        }
    }
}

/// What [`DeriveJson::derive`] is told, and tells.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DeriveContext {
    /// The parts the home had at the last refresh and has no more. Empty when its file gave no answer.
    pub removed_from_home: IndexSet<String>,
    /// The parts that are the account's own, for an entry that keeps them.
    pub account_own_parts: IndexSet<String>,
    /// Filled by `derive`: the parts it dropped for a reason of its own, which are not reported as replaced.
    pub discarded_parts: IndexSet<String>,
}

/// A resume that is about to run on another home.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConversationCarryInput {
    pub agent_session_id: String,
    pub cwd: String,
    /// The home of the first account.
    pub default_home: String,
    /// The home the resume runs on.
    pub to_home: String,
    /// Every home of the agent, the default one first.
    pub homes: Vec<String>,
}

/// The most of [`UnreadableUsageError::keys`], which goes into a report.
const UNREADABLE_KEYS_MAX_LENGTH: usize = 120;

/// The CLI answered a usage read in a shape the adapter does not know.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("The CLI answered a usage read in a shape the adapter does not know")]
pub struct UnreadableUsageError {
    /// The names of the fields it had, never a value.
    pub keys: String,
}

/// The names of the fields of an answer, sorted, for [`UnreadableUsageError`].
#[must_use]
pub fn unreadable_usage_keys_of(record: &JsonRecord) -> String {
    let mut keys: Vec<&str> = record.keys().map(String::as_str).collect();
    keys.sort_by(|left, right| left.encode_utf16().cmp(right.encode_utf16()));
    js::first_units(&keys.join(","), UNREADABLE_KEYS_MAX_LENGTH)
}

/// Declares an enum of fixed words, for a log line and a report.
macro_rules! words {
    ($(#[$meta:meta])* pub enum $name:ident { $($(#[$variant_meta:meta])* $variant:ident = $text:literal,)+ }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
        pub enum $name {
            $($(#[$variant_meta])* #[serde(rename = $text)] $variant,)+
        }

        impl $name {
            #[must_use]
            pub const fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $text,)+
                }
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str(self.as_str())
            }
        }
    };
}

words! {
    /// Why a usage read gave no windows.
    pub enum EmptyUsageReadReason {
        RunFailed = "run-failed",
        /// The file the CLI keeps its usage in is missing, half written or locked.
        StateUnreadable = "state-unreadable",
        /// That file holds something other than an object.
        StateNotRecord = "state-not-record",
        /// The CLI never read its usage in this home.
        NoCache = "no-cache",
        /// The run worked and left an old answer.
        CacheStale = "cache-stale",
        /// The CLI does not know a flag the read needs, so it was not run.
        CliTooOld = "cli-too-old",
        NoWindows = "no-windows",
        NoAnswer = "no-answer",
    }
}

words! {
    /// How old the usage in a file is.
    pub enum UsageCacheAge {
        Under1Hour = "under_1h",
        Under1Day = "1h_to_1d",
        Over1Day = "over_1d",
    }
}

const HOUR_MS: f64 = 60.0 * 60.0 * 1000.0;

#[must_use]
pub fn usage_cache_age_of(age_ms: f64) -> UsageCacheAge {
    if age_ms < HOUR_MS {
        UsageCacheAge::Under1Hour
    } else if age_ms < 24.0 * HOUR_MS {
        UsageCacheAge::Under1Day
    } else {
        UsageCacheAge::Over1Day
    }
}

/// A usage read gave no windows. The account keeps the ones it had.
#[derive(Debug, thiserror::Error)]
#[error("A usage read gave no windows ({reason})")]
pub struct EmptyUsageReadError {
    pub reason: EmptyUsageReadReason,
    /// What the CLI run failed with. A report says its kind, never its text.
    #[source]
    pub cause: Option<AnyError>,
    /// How that run ended.
    pub run_failure: Option<ExecRunFailure>,
    /// For [`EmptyUsageReadReason::CacheStale`].
    pub cache_age: Option<UsageCacheAge>,
}

impl EmptyUsageReadError {
    #[must_use]
    pub const fn new(reason: EmptyUsageReadReason) -> Self {
        Self {
            reason,
            cause: None,
            run_failure: None,
            cache_age: None,
        }
    }
}

/// Why [`FolderAccountSupport::read_idle_usage`] has no answer.
#[derive(Debug, thiserror::Error)]
pub enum UsageReadError {
    #[error(transparent)]
    Unreadable(#[from] UnreadableUsageError),
    #[error(transparent)]
    Empty(#[from] EmptyUsageReadError),
    /// Something the adapter did not expect.
    #[error(transparent)]
    Other(AnyError),
}

words! {
    /// Why a sign-in read has no answer.
    pub enum IdentityReadReason {
        RunFailed = "run-failed",
        Unreadable = "unreadable",
    }
}

/// The CLI did not say who is signed in. That is not the same as nobody: an account is marked signed out only
/// on the word of the CLI.
#[derive(Debug, thiserror::Error)]
#[error("The CLI gave no answer about the login ({reason})")]
pub struct IdentityReadError {
    pub reason: IdentityReadReason,
    /// What the CLI run failed with. A report says its kind, never its text.
    #[source]
    pub cause: Option<AnyError>,
    /// How that run ended.
    pub run_failure: Option<ExecRunFailure>,
    /// The shape of an answer that cannot be read, never its text: it holds an email.
    pub output: Option<UnreadableCliOutput>,
}

impl IdentityReadError {
    #[must_use]
    pub const fn new(reason: IdentityReadReason) -> Self {
        Self {
            reason,
            cause: None,
            run_failure: None,
            output: None,
        }
    }
}

/// Why [`FolderAccountSupport::identify`] has no answer.
#[derive(Debug, thiserror::Error)]
pub enum IdentifyError {
    #[error(transparent)]
    NoAnswer(#[from] IdentityReadError),
    /// Something the adapter did not expect.
    #[error(transparent)]
    Other(AnyError),
}

/// Who a CLI says is signed in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountIdentity {
    pub signed_in: bool,
    pub email: Option<String>,
    /// With the email it names one login. The outer `None` is a CLI that has no organizations.
    pub org_id: Option<Option<String>>,
    /// The plan in the words of the CLI.
    pub plan: Option<String>,
    /// `None` when the CLI cannot tell.
    pub has_subscription: Option<bool>,
}

/// Who the files of a CLI say is signed in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HomeIdentity {
    pub email: String,
    pub org_id: Option<String>,
}

/// What every kind of account support has.
#[derive(Clone, Default)]
pub struct AccountSupportBase {
    /// Variables the CLI takes before any login. The app only names one that is set.
    pub overriding_credential_env_vars: Vec<String>,
    /// Whether a turn failed because the plan is used up.
    pub is_usage_limit_failure: Option<IsFailureOf>,
    /// Whether a turn failed because the provider refuses the account. An agent with this has
    /// [`FolderAccountSupport::check_plan`] too, which alone clears the mark it leads to.
    pub is_plan_refusal: Option<IsFailureOf>,
    /// The windows of the CLI's plans, shortest first, one that was never opened included.
    pub usage_windows: Option<Vec<AgentUsageWindowShape>>,
}

/// The variables of a run on an account, from its folder and the home of the first account.
pub type AccountEnv = Arc<dyn Fn(&str, &str) -> IndexMap<String, String> + Send + Sync>;
/// A home of the CLI on this computer.
pub type HomeOf = Arc<dyn Fn() -> String + Send + Sync>;
/// More arguments of a sign-in, which fill in this email.
pub type LoginEmailArgs = Arc<dyn Fn(&str) -> Vec<String> + Send + Sync>;
/// Reads who is signed in to a home from its files, without a run. No answer is never a change of login.
pub type ReadHomeIdentity = Arc<
    dyn Fn(Option<&str>) -> Pin<Box<dyn Future<Output = Option<HomeIdentity>> + Send>>
        + Send
        + Sync,
>;
/// The files of a home a sign-in writes.
pub type LoginFiles = Arc<dyn Fn(Option<&str>) -> Vec<String> + Send + Sync>;
/// Copies what a resume needs into the home it runs on.
pub type CarryConversation =
    Arc<dyn Fn(ConversationCarryInput) -> AccountRun<(), AnyError> + Send + Sync>;
/// Asks the CLI at a path about a home.
pub type AskCli<Answer, Failure> =
    Arc<dyn Fn(&str, Option<&str>) -> AccountRun<Answer, Failure> + Send + Sync>;

/// Support for accounts that are folders, each with a login of its own.
///
/// Where a home is an `Option`, `None` is the agent's own login: the run then sets no variable, as in the user's
/// own terminal.
#[derive(Clone)]
pub struct FolderAccountSupport {
    pub base: AccountSupportBase,
    pub account_env: AccountEnv,
    /// The variables of `account_env` that name a place in the account folder.
    pub home_env_vars: Vec<String>,
    /// The home of the first account, which is the one the user's own terminal has.
    pub default_home: HomeOf,
    /// The home without any variable set.
    pub builtin_home: Option<HomeOf>,
    /// Where the data is in an account folder, when that is not the folder itself.
    pub account_data_subfolder: Option<String>,
    /// The arguments that sign in. Empty for the CLI alone.
    pub login_args: Vec<String>,
    pub login_email_args: Option<LoginEmailArgs>,
    pub read_home_identity: Option<ReadHomeIdentity>,
    /// The app watches these.
    pub login_files: Option<LoginFiles>,
    /// The user signs in inside the CLI's own screen, and leaves it when done.
    pub login_is_interactive: bool,
    /// No run on one home can write the login of another.
    pub home_logins_kept_apart: bool,
    pub shared_entries: Vec<SharedEntry>,
    pub carry_conversation: Option<CarryConversation>,
    /// A conversation goes on only under the account that started it.
    pub conversations_stay_on_account: bool,
    /// Never tried with a real second account, so what goes wrong is reported.
    pub unproven: bool,
    /// Whether a turn failed because the conversation belongs to another account.
    pub is_conversation_refusal: Option<IsFailureOf>,
    /// Asks who is signed in.
    pub identify: AskCli<AccountIdentity, IdentifyError>,
    /// Reads the usage without a turn. `None` in the answer is no windows.
    pub read_idle_usage: Option<AskCli<Option<IdleUsageReading>, UsageReadError>>,
    /// Runs one short turn, to see whether the provider takes the account.
    pub check_plan: Option<AskCli<PlanCheck, PlanCheckFailure>>,
}

/// What a check turn found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlanCheck {
    Answered,
    Refused {
        /// The provider's first sentence.
        text: Option<String>,
    },
}

/// A check turn did not say whether the provider takes the account.
#[derive(Debug, Default, thiserror::Error)]
#[error("The check turn gave no answer about the account")]
pub struct PlanCheckError {
    #[source]
    pub cause: Option<AnyError>,
}

/// Why [`FolderAccountSupport::check_plan`] has no answer.
#[derive(Debug, thiserror::Error)]
pub enum PlanCheckFailure {
    #[error(transparent)]
    NoAnswer(#[from] PlanCheckError),
    /// Something the adapter did not expect.
    #[error(transparent)]
    Other(AnyError),
}

/// The usage of an account no session runs on.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct IdleUsageReading {
    pub windows: Vec<RateLimitWindow>,
    /// The ids of the windows its plan does not have. One that was only not opened yet is not here. `None` when
    /// the read says nothing about them, which leaves what is stored as it is.
    pub absent_window_ids: Option<Vec<String>>,
    /// When the provider gave the reading, in milliseconds since 1970. An adapter whose CLI can answer from a cache
    /// that is minutes old sets it. `None` never lowers a window that was full.
    pub fetched_at_ms: Option<Number>,
}

impl From<Vec<RateLimitWindow>> for IdleUsageReading {
    fn from(windows: Vec<RateLimitWindow>) -> Self {
        Self {
            windows,
            absent_window_ids: None,
            fetched_at_ms: None,
        }
    }
}

/// Support for accounts that are files of keys.
#[derive(Clone, Default)]
pub struct KeyFileAccountSupport {
    pub base: AccountSupportBase,
    /// The variables a key file may set. One that ends in `*` stands for all that start so.
    pub key_env_vars: Vec<String>,
    /// The variable that names a file the CLI reads last, over its own.
    pub env_file_var: Option<String>,
}

/// The accounts of an agent.
#[derive(Clone)]
pub enum AgentAccountSupport {
    Folder(Box<FolderAccountSupport>),
    KeyFile(KeyFileAccountSupport),
}

/// Whether a session that runs can go on under another account. `None` for an agent without accounts.
#[must_use]
pub fn sessions_can_move(support: Option<&AgentAccountSupport>) -> Option<bool> {
    support.map(|support| match support {
        AgentAccountSupport::Folder(folder) => !folder.conversations_stay_on_account,
        AgentAccountSupport::KeyFile(_) => true,
    })
}
