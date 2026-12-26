//! Every setting the panel shows, for its search and for the texts of its tiles.

use kangentic_i18n::{Message, msg};
use kangentic_shared_domain::git::{AUTO_FETCH_INTERVAL_MS, PR_REFRESH_INTERVAL_MS};

use super::setting_scope::SettingScope;
use super::settings_tabs::SettingsTab;

/// What a setting does, in one sentence.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Description {
    Plain(Message),
    /// Names an interval of the app, in minutes.
    Minutes(Message, f64),
}

impl Description {
    /// In the language the app runs in.
    #[must_use]
    pub fn show(self) -> String {
        match self {
            Self::Plain(message) => message.show(),
            Self::Minutes(message, minutes) => message.with([("minutes", minutes.into())]).show(),
        }
    }
}

/// One setting, or one group of them that is found as one.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SettingDefinition {
    pub id: &'static str,
    pub tab: SettingsTab,
    pub label: Message,
    pub description: Description,
    pub scope: SettingScope,
    pub section: Option<Message>,
    /// English words that find it too.
    pub keywords: &'static [&'static str],
    /// Only a development build has it: `__KANGENTIC_DEV__`.
    pub dev_only: bool,
}

/// The texts of a setting's tile, and the id its search goes by.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettingProps {
    pub search_id: &'static str,
    pub label: String,
    pub description: String,
}

impl SettingDefinition {
    /// In the language the app runs in. Take [`setting_props!`](crate::setting_props) where the id stands in
    /// the code.
    #[must_use]
    pub fn props(&self) -> SettingProps {
        SettingProps {
            search_id: self.id,
            label: self.label.show(),
            description: self.description.show(),
        }
    }

    /// For the macro: the setting with this id, or a build that stops because there is none.
    #[doc(hidden)]
    #[must_use]
    #[expect(
        clippy::panic,
        reason = "only constants call it, so it panics in the compiler"
    )]
    pub const fn must_find(id: &str, unknown: &str) -> Self {
        let mut index = 0;
        while index < ALL_SETTINGS.len() {
            if is_same(ALL_SETTINGS[index].id, id) {
                return ALL_SETTINGS[index];
            }
            index += 1;
        }
        panic!("{}", unknown)
    }
}

/// By hand, because a constant cannot compare two texts.
const fn is_same(first: &str, second: &str) -> bool {
    let (first, second) = (first.as_bytes(), second.as_bytes());
    if first.len() != second.len() {
        return false;
    }
    let mut index = 0;
    while index < first.len() {
        if first[index] != second[index] {
            return false;
        }
        index += 1;
    }
    true
}

/// `settingProps(id)`: a [`SettingProps`]. An id that no setting has does not build.
///
/// ```
/// assert_eq!(kangentic_ui_stats_accounts::setting_props!("stayAwake").label, "Stay awake");
/// ```
/// ```compile_fail
/// kangentic_ui_stats_accounts::setting_props!("stayAsleep");
/// ```
#[macro_export]
macro_rules! setting_props {
    ($id:literal) => {{
        const SETTING: $crate::settings::settings_registry::SettingDefinition =
            $crate::settings::settings_registry::SettingDefinition::must_find(
                $id,
                concat!("no setting has the id ", $id),
            );
        SETTING.props()
    }};
}

/// The settings of this build, in the order of the original's list.
pub fn settings_registry() -> impl Iterator<Item = &'static SettingDefinition> {
    registry_of(cfg!(any(debug_assertions, feature = "devtools")))
}

/// Those of a development build, or those of a packaged one.
pub fn registry_of(is_dev: bool) -> impl Iterator<Item = &'static SettingDefinition> {
    ALL_SETTINGS
        .iter()
        .filter(move |setting| is_dev || !setting.dev_only)
}

/// `SETTINGS_BY_ID[id]`
#[must_use]
pub fn setting_by_id(id: &str) -> Option<&'static SettingDefinition> {
    settings_registry().find(|setting| setting.id == id)
}

/// The settings on a project's tab that are the person's own all the same, and why.
pub const PROJECT_TAB_GLOBALS: [(&str, &str); 4] = [
    (
        "agent.launchOptions",
        "Per-agent startup toggles, rendered only for the project's selected agent when it declares the capability.",
    ),
    (
        "agent.executionServerUrl",
        "Per-agent remote-execution server address, edited inline in the Agent tab's Execution block for the selected agent.",
    ),
    (
        "agent.executionServerAuth",
        "Per-agent remote-execution credentials, edited alongside executionServerUrl.",
    ),
    (
        "browser.clearStorage",
        "Wipes the embedded Browser pane's data; kept next to the pane it clears rather than a general system tab.",
    ),
];

/// `Math.round(milliseconds / 60_000)`
const fn minutes_of(milliseconds: u64) -> f64 {
    ((milliseconds + 30_000) / 60_000) as f64
}

macro_rules! message {
    (($english:literal, context: $context:literal)) => {
        msg!($english, context: $context)
    };
    ($english:literal) => {
        msg!($english)
    };
}

macro_rules! described {
    (($english:literal, minutes: $interval:ident)) => {
        Description::Minutes(msg!($english), minutes_of($interval))
    };
    ($english:literal) => {
        Description::Plain(msg!($english))
    };
}

macro_rules! optional {
    () => {
        None
    };
    ($section:tt) => {
        Some(message!($section))
    };
}

macro_rules! is_dev {
    () => {
        false
    };
    (dev) => {
        true
    };
}

/// `scope tab "id" in "section": "label", "description", [keywords];`
macro_rules! settings {
    ($($(@$dev:ident)? $scope:ident $tab:ident $id:literal $(in $section:tt)?:
        $label:tt, $description:tt, [$($keyword:literal),* $(,)?];)+) => {
        const ALL_SETTINGS: &[SettingDefinition] = &[$(SettingDefinition {
            id: $id,
            tab: SettingsTab::$tab,
            label: message!($label),
            description: described!($description),
            scope: SettingScope::$scope,
            section: optional!($($section)?),
            keywords: &[$($keyword),*],
            dev_only: is_dev!($($dev)?),
        },)+];
    };
}

settings! {
    Project General "project.location":
        "Project location",
        "Folder on disk this project points at. Move it to a new location; all tasks, history, and worktrees move with it.",
        ["path", "folder", "directory", "move", "relocate", "change directory", "locate"];
    Project BoardPrompts "boardPrompts":
        "Prompts",
        "Send a saved prompt to a new terminal or a running agent.",
        ["board prompts", "saved prompt", "message", "agent", "command terminal", "presets", "starter", "review my board", "right-size models", "review my backlog", "suggest prompts to save", "team", "personal", "variable"];
    Project Theme "themeFollowsSystem":
        "Follow system appearance",
        "Use one theme when the system is light and another when it is dark.",
        ["os", "auto", "automatic", "dark mode", "light mode", "match"];
    Project Theme "theme":
        "Theme",
        "Hover a tile to try it on the whole app, click to keep it.",
        ["color", "scheme", "appearance", "swatch", "dark", "light", "kangentic", "graphite", "rust", "moon", "forest", "ocean", "ember", "paper", "clay", "sand", "mint", "sky", "peach"];
    Global Accounts "accounts.orderMode" in "Account switching":
        "Order",
        "Soonest reset first, full accounts last.",
        ["account", "accounts", "order", "run order", "automatic", "manual", "reset", "subscription", "priority", "first", "full", "limit"];
    Global Accounts "accounts.autoSwitchAtLimit" in "Account switching":
        "Automatically switch accounts at the usage limit",
        "Sessions at 100% continue on the next account in the list.",
        ["account", "accounts", "switch", "limit", "usage", "rate limit", "run order", "100%", "continue", "subscription", "automatic"];
    Global Accounts "accounts.list":
        "Accounts",
        "Sign in to more than one account per agent and choose the order they run in.",
        ["account", "accounts", "login", "log in", "sign in", "subscription", "plan", "usage", "limit", "api key", "claude", "codex", "switch", "add account"];
    Global Language "displayLanguage" in "Display language":
        "Language",
        "Applies after a restart, and does not change agent output or terminal text.",
        ["display language", "interface", "translation", "translate", "ui language", "menus", "restart"];
    Global Board "columnWidth":
        "Column width",
        "How wide a column with tasks is, or Fill to share the window's width between the columns.",
        ["narrow", "wide", "size", "fill", "stretch", "full width"];
    Global Board "shrinkEmptyColumns" in "Board layout":
        "Shrink empty columns",
        "A column with no tasks shrinks to the width of its name and opens again when a task arrives.",
        ["empty", "narrow", "collapse", "columns", "fit", "width", "scroll"];
    Global Board "skipBoardConfigConfirm" in "kangentic.json":
        "Auto-apply changes",
        "Apply a detected kangentic.json change immediately instead of asking to confirm.",
        ["board config", "kangentic.json", "auto-apply board config changes", "config sync", "shared board", "reconcile", "reconciliation", "apply", "confirm", "dialog", "pull", "auto"];
    Global Board "terminalPanelVisible" in "Board layout":
        "Terminal panel",
        "Show the terminal panel below the board",
        ["bottom", "panel", "hide", "terminal", "visible"];
    Global Board "statusBarVisible" in "Board layout":
        "Status bar",
        "Show the status bar at the bottom of the window",
        ["bottom", "bar", "hide", "visible"];
    Global Task "cardDensity":
        "Card density",
        "Amount of detail shown on task cards",
        ["compact", "comfortable", "minimal", "detailed"];
    Global Task "cardPreview":
        "Card preview",
        "What each card shows under its title: the agent's latest message, its recent messages, or the task description.",
        ["preview", "messages", "description", "trail", "excerpt", "agent", "latest"];
    Global Task "showTaskNumbers":
        "Ticket numbers",
        "Show each task's #N number on its card",
        ["ticket", "number", "id", "display", "card", "display_id", "hash"];
    Global Task "showTaskPriority":
        "Priority",
        "Show each task's priority meter on its card",
        ["priority", "meter", "level", "urgent", "card", "hide"];
    Global Task "showTaskLabels":
        "Labels",
        "Show each task's labels on its card",
        ["labels", "tags", "pills", "jira", "github", "card", "hide"];
    Global Task "showTaskArtifacts":
        "Artifacts",
        "Show each task's artifact links on its card",
        ["artifacts", "links", "docs", "pills", "card", "hide"];
    Global Task "showTaskIssues":
        "Issues",
        "Show each task's linked issues on its card",
        ["issues", "tracker", "github", "jira", "linear", "azure", "gitlab", "work item", "pills", "card", "hide"];
    Global Task "showTaskPullRequests":
        "Pull requests",
        "Show each task's pull request on its card",
        ["pull request", "pr", "github", "azure", "pills", "card", "hide"];
    Global Task "contextBar.showShell" in "Context bar":
        "Shell name",
        "Detected shell name",
        ["context bar", "status"];
    Global Task "contextBar.showVersion" in "Context bar":
        "Version",
        "Agent CLI version",
        ["context bar", "status"];
    Global Task "contextBar.showElapsed" in "Context bar":
        "Elapsed time",
        "Ticking session duration",
        ["context bar", "status", "duration", "timer"];
    Global Task "contextBar.showCost" in "Context bar":
        "Cost",
        "Session API cost",
        ["context bar", "status", "price"];
    Global Task "contextBar.showToolCalls" in "Context bar":
        "Tool calls",
        "Cumulative tool invocations",
        ["context bar", "status", "tool", "invocations"];
    Global Task "contextBar.showAgentActive" in "Context bar":
        "Agent active",
        "Agent active time",
        ["context bar", "status", "active"];
    Global Task "contextBar.showTokens" in "Context bar":
        "Token counts",
        "Input / output totals",
        ["context bar", "status"];
    Global Task "contextBar.showContextFraction" in "Context bar":
        "Context window",
        "Used / total tokens",
        ["context bar", "status"];
    Global Task "contextBar.showProgressBar" in "Context bar":
        "Progress bar",
        "Usage bar and percentage",
        ["context bar", "status"];
    Global Task "contextBar.showRateLimits" in "Context bar":
        "Rate limits",
        "Claude 5h / weekly quota bars",
        ["context bar", "status", "claude", "quota", "plan", "limit", "5h", "weekly"];
    Global Changes "diffViewMode":
        "Layout",
        "Default layout for Git file diffs in the Changes panel: split (side by side) or inline (unified).",
        ["diff view", "split", "inline", "side by side", "side-by-side", "unified", "diff", "changes", "git", "review", "compare"];
    Global Changes "diffDefaultScope":
        "Default diff scope",
        "Which changes a freshly opened Changes panel shows: working (staged and uncommitted edits) or the full branch vs its base.",
        ["scope", "working", "staged", "branch", "uncommitted", "diff", "changes", "git", "review"];
    Global Changes "diffIgnoreWhitespace":
        "Ignore whitespace",
        "Hide whitespace-only changes in the diff to filter reformatting noise.",
        ["whitespace", "trim", "indent", "reformat", "diff", "changes"];
    Global Changes "diffCollapseUnchanged":
        "Collapse unchanged regions",
        "Fold away large unchanged spans so a big file shows only the changed hunks with a little context.",
        ["collapse", "fold", "hide", "unchanged", "context", "hunks", "diff"];
    Global Changes "diffWrapLines":
        "Wrap long lines",
        "Soft-wrap long lines onto the next row instead of scrolling the diff horizontally.",
        ["wrap", "word wrap", "wordwrap", "soft wrap", "long lines", "horizontal", "scroll", "diff", "changes", "markdown", "prose"];
    Global Changes "diffUseInlineWhenNarrow":
        "Inline when narrow",
        "Render a narrow diff pane inline (unified) even when Side by side is selected, instead of squeezing two columns.",
        ["inline", "unified", "narrow", "side by side", "side-by-side", "split", "width", "diff", "changes"];
    Global Changes "diffFileSort":
        "File sort",
        "How the Changes panel orders files: by name, by status (added / modified / deleted), by size (most changes first), or by extension.",
        ["sort", "order", "name", "status", "size", "extension", "ext", "files", "diff", "changes"];
    Global Changes "diffFlatList":
        "Flat file list",
        "Show changed files as a flat list of full paths instead of a nested directory tree.",
        ["flat", "list", "tree", "directory", "folder", "nested", "files", "diff", "changes"];
    Global Terminal "terminal.shell":
        "Shell",
        "Terminal shell used for agent sessions",
        ["bash", "powershell", "zsh", "fish"];
    Global Terminal "terminal.fontSize":
        "Font size",
        "Terminal text size in pixels",
        ["px", "text size"];
    Global Terminal "terminal.fontFamily":
        "Font family",
        "CSS font-family for the terminal",
        ["monospace", "typeface"];
    Global Terminal "terminal.cursorStyle":
        "Cursor style",
        "Terminal cursor appearance",
        ["block", "underline", "bar"];
    Global Terminal "terminal.colors" in "Terminal":
        "Colors",
        "Customize the terminal background, foreground, and cursor color",
        ["colors", "background", "foreground", "cursor", "custom", "terminal", "appearance"];
    Project Agent "project.defaultAgent" in "Project defaults":
        "Agent",
        "Which agent CLI to use for new sessions",
        ["agent", "claude", "default"];
    Project Agent "project.defaultModel" in "Project defaults":
        "Model",
        "Model used for new sessions when no column or task override is set",
        ["model", "opus", "sonnet", "default"];
    Project Agent "project.defaultEffort" in "Project defaults":
        "Effort",
        "Reasoning effort used for new sessions when no column or task override is set",
        ["effort", "reasoning", "xhigh", "default"];
    Project Agent "agent.permissionMode" in "Project defaults":
        "Permissions",
        "How the agent handles tool approvals",
        ["allowlist", "bypass", "approve"];
    Project Agent "agent.cliPaths" in "Agent CLI":
        "CLI path",
        "This project's path to the agent CLI (auto-detected if empty)",
        ["binary", "executable", "wsl", "linux"];
    Project Agent "agent.executionMode" in "Agent CLI":
        "Execution",
        "Run this agent locally, or attach to a server you run elsewhere",
        ["remote", "local", "server", "attach"];
    Global Agent "agent.executionServerUrl" in "Agent CLI":
        "Server URL",
        "Address of the running server (e.g. http://10.0.0.5:4096)",
        ["remote", "url", "server", "host"];
    Global Agent "agent.executionServerAuth" in "Agent CLI":
        "Authentication",
        "Leave blank if the server does not require credentials",
        ["remote", "auth", "username", "password", "basic", "optional"];
    Project Agent "agent.executionWorkingDirectory" in "Agent CLI":
        "Server working directory",
        "Path on the server for this project's tasks. Leave blank to use the server's own default directory",
        ["remote", "directory", "path", "worktree", "cwd", "optional"];
    Global Agent "agent.launchOptions" in "Agent CLI":
        "Launch options",
        "Optional startup features this agent CLI can turn off",
        ["apps", "feature", "flag", "disable", "startup", "hang", "mcp", "boot", "connector"];
    Project Git "git.defaultBaseBranch":
        "Default base branch",
        "The branch new worktrees start from.",
        ["main", "master", "branches"];
    Project Git "git.autoFetch":
        "Auto-fetch remote",
        ("{minutes, plural, one {Fetches every # minute so behind counts stay current; creating a worktree always fetches first.} other {Fetches every # minutes so behind counts stay current; creating a worktree always fetches first.}}", minutes: AUTO_FETCH_INTERVAL_MS),
        ["fetch", "remote", "origin", "behind", "stale", "refresh", "poll", "branches"];
    Project Git "git.worktreesEnabled":
        "Worktrees",
        "Gives tasks the option to run in their own git worktree.",
        ["branch", "isolate", "enable", "project folder"];
    Project Git "git.autoCleanup":
        "Auto-cleanup",
        "Remove a task's worktree when the task completes.",
        ["remove", "delete", "worktree"];
    Project Git "git.linkNodeModules":
        "Link node_modules",
        "Symlink the root node_modules into each worktree to skip a fresh install; workspace repos should turn it off.",
        ["symlink", "junction", "deps", "install", "node_modules", "worktree", "workspace", "monorepo", "pnpm"];
    Project Git "git.linkFolders":
        "Link folders",
        "Git-ignored folders each worktree shares through a link, so a change reaches the project and every task.",
        ["symlink", "junction", "share", "shared", "cache", "heavy", "large", "folder", "worktree"];
    Project Git "git.copyFiles":
        "Copy files",
        "Files, folders and glob patterns copied into each new worktree before its agent starts.",
        ["env", "dotfiles", "folder", "directory", "glob", "pattern", "worktree"];
    Project Git "git.initScript":
        "Post-worktree script",
        "Runs after a worktree is created. Runs through cmd.exe on Windows, so POSIX-only syntax will not carry over.",
        ["install", "setup", "hook", "init", "worktree"];
    Project Git "git.holdPromptForInitScript":
        "Hold prompt for script",
        "The agent gets its first prompt once the script succeeds, not at once while the script still runs.",
        ["init", "setup", "post-worktree", "script", "install", "prompt", "wait", "agent", "start", "faster"];
    Project Git "git.stopScript" in "Leftover processes":
        "Stop script",
        "Stops what a task left running after an idle pause or before it finishes, saved in kangentic.json.",
        ["stop", "teardown", "shutdown", "cleanup", "dev server", "stack", "containers", "leftover", "pause", "idle", "kangentic.json"];
    Project Git "git.prAutoRefresh":
        "Auto-refresh PRs",
        ("{minutes, plural, one {Checks each open PR about every # minute; off, it checks only when you open the project.} other {Checks each open PR about every # minutes; off, it checks only when you open the project.}}", minutes: PR_REFRESH_INTERVAL_MS),
        ["pull request", "pr", "refresh", "poll", "merged", "sync", "stale", "mergeable", "ready", "conflicts"];
    Project Git "git.prBypassCountsAsReady":
        "Count merge bypass as ready",
        "Shows a PR as ready when you can bypass its required review, never past a failing check.",
        ["github", "admin", "bypass", "review", "ready", "blocked", "behind", "stale", "out of date", "branch protection", "ruleset", "rulesets", "policy", "policies", "azure", "pull request", "pr"];
    Project Browser "browser.enabled":
        "Kangentic browser",
        "A browser in task windows for you and your agents.",
        ["webview", "embedded", "preview", "disable", "security", "agent", "browser pane", "agent browser"];
    Project Browser "browser.defaultUrl":
        "Default URL",
        "Project default URL when a task has no per-task override. Auto-saved when you first navigate the Kangentic browser.",
        ["webview", "preview", "localhost", "dev server", "url"];
    Global Browser "browser.clearStorage":
        "Clear browser data",
        "Wipe cookies, localStorage, IndexedDB, service workers, and HTTP/auth caches for the Kangentic browser. Saved URLs are kept.",
        ["cookies", "cache", "reset", "logout", "sign out", "storage", "privacy", "wipe"];
    Global BrowserAutomation "browserAutomation.enabled":
        "Browser automation",
        "Let agents drive the Kangentic browser.",
        ["agent", "mcp", "automation", "playwright", "drive", "control", "webview", "screenshot", "click", "enable", "kangentic_browser", "agent browser"];
    Global BrowserAutomation "browserAutomation.allowInteraction":
        "Allow interaction",
        "Click, type and drag, or read-only when off.",
        ["click", "type", "keypress", "drag", "observe", "read only", "interact"];
    Global BrowserAutomation "browserAutomation.allowNavigation":
        "Allow navigation",
        "Open other URLs, or stay on the page you loaded when off.",
        ["navigate", "url", "loadurl", "goto"];
    Global BrowserAutomation "browserAutomation.restrictNavigationToLocalhost":
        "Only localhost",
        "Only localhost and private hosts, never public sites.",
        ["localhost", "private", "restrict", "security", "navigate", "lan"];
    Global BrowserAutomation "browserAutomation.allowEval":
        "Allow eval",
        "Run any JavaScript in the page, with its cookies.",
        ["eval", "javascript", "execute", "runtime", "arbitrary", "security", "kangentic_browser_eval"];
    Global Artifacts "artifacts.designAgentCard":
        "Designer",
        "Takes the Artifacts view's notes instead of the task's agent.",
        ["artifact", "artifacts", "design", "design agent", "designer", "canvas", "agent", "notes", "model", "effort", "permission"];
    Global Artifacts "artifacts.designAgent" in "Designer":
        "Agent",
        "Designs from the Artifacts view's notes in the background, and unset leaves that to the task's own agent.",
        ["artifact", "artifacts", "design", "designer", "agent", "canvas", "notes", "background"];
    Global Artifacts "artifacts.designModel" in "Designer":
        "Model",
        "The model it designs with. Unset runs Opus on Claude, else the agent's own default.",
        ["artifact", "design", "agent", "model", "cost", "tokens"];
    Global Artifacts "artifacts.designEffort" in "Designer":
        "Effort",
        "Unset runs at the agent's recommended level.",
        ["artifact", "design", "agent", "effort", "reasoning"];
    Global Artifacts "artifacts.designPermission" in "Designer":
        "Permissions",
        "What it may do without asking; under Bypass, the default, it rarely stops to ask in the Artifacts view's drawer.",
        ["artifact", "design", "agent", "permission", "permissions", "bypass", "mode", "approve"];
    Global Artifacts "artifacts.designGuide":
        "Design guide",
        "How every agent lays out and draws what it saves.",
        ["artifact", "artifacts", "design", "drawing", "guide", "prompt", "style", "layout", "options", "before", "after", "canvas", "instructions"];
    Global Artifacts "artifacts.onDone" in "Artifact versions":
        "When moved to Done",
        "What happens to the task's artifacts.",
        ["artifact", "artifacts", "canvas", "page", "version", "versions", "done", "delete", "keep", "cleanup", "disk"];
    Project Shortcuts "shortcuts":
        "Shortcuts",
        "Custom commands accessible from the task detail dialog",
        ["command", "shortcut", "tool", "open", "launch", "editor", "terminal", "quick action", "variable", "team", "personal"];
    Global McpServer "mcpServer.enabled":
        "MCP server",
        "Give agents tools to work with your board.",
        ["mcp", "tools", "create task", "agent", "board", "query", "session", "stats", "kangentic", "available tools", "how it works"];
    Global McpServer "mcpServer.connection":
        "MCP connection",
        "Whether agents can reach the MCP server, here and from any WSL distro a CLI path points into.",
        ["test connection", "connected", "failed", "reach", "wsl", "distro", "mcp"];
    Global Behavior "autoUpdate":
        "Automatic updates",
        "Install new versions on their own while no agent is working.",
        ["update", "upgrade", "auto update", "install", "restart", "new version", "release", "download"];
    Global Behavior "autoFocusIdleSession" in "Sessions":
        "Auto-focus idle sessions",
        "Automatically switch the bottom panel to idle sessions. Idle tabs stay highlighted either way.",
        ["switch", "panel", "attention"];
    Global Behavior "agent.autoResumeSessionsOnRestart" in "Sessions":
        "Auto-resume agents on restart",
        "Resume agent sessions that were running when the project last closed. Turn off if resuming many at once slows your machine.",
        ["resume", "restart", "startup", "suspend", "pause", "stampede", "auto", "sessions", "agents"];
    Global Behavior "stopLeftoverProcesses" in "Sessions":
        "Stop leftover processes",
        "Stop what an agent left running in its folder when its task is done, back in To Do, or deleted, or its Command Terminal ends.",
        ["kill", "background", "dev server", "port", "orphan", "reap", "process", "done", "cleanup"];
    Global Performance "graphicsAccelerationEnabled":
        "Graphics acceleration",
        "Hardware rendering for the app window and terminals.",
        ["gpu", "hardware", "acceleration", "graphics", "rendering", "webgl", "chromium", "software", "driver", "crash", "slow"];
    Global Performance "animationsEnabled":
        "Animations",
        "Transition and motion effects.",
        ["motion", "reduce", "transition", "disable", "accessibility", "animation", "performance"];
    Global Performance "agent.maxConcurrentSessionsEnabled":
        "Agent queue",
        "How many agents run at once before the rest wait in line.",
        ["queue", "limit", "parallel", "concurrent", "unlimited", "no limit", "memory", "agents", "sessions", "max concurrent sessions"];
    Global Performance "agent.maxConcurrentSessions" in "Agent queue":
        "Max concurrent sessions",
        "Counts agents across every project on this computer; a shell pane takes no slot.",
        ["parallel", "limit", "queue", "memory", "concurrent", "agents"];
    Global Performance "agent.idleTimeoutEnabled" in "Pausing agents":
        "When idle",
        "Pause an agent waiting on you this long, unless its task is open.",
        ["idle", "timeout", "pause", "suspend", "agents", "minutes", "inactive"];
    Global Performance "agent.idleTimeoutMinutes" in "Pausing agents":
        "Minutes idle",
        "How long an agent waits on you before the idle timer pauses it.",
        ["idle timeout", "minutes", "pause", "suspend", "timeout"];
    Global Performance "closeIdleBrowsers":
        "Idle browsers",
        "Closes unused browsers after 30 minutes.",
        ["browser", "idle", "unused", "close", "memory", "tab", "page", "hidden", "minutes", "inactive"];
    Global Performance "stayAwake":
        "Stay awake",
        "Stops idle sleep while any agent is running, but a closed lid or the Sleep command still sleeps.",
        ["sleep", "awake", "idle", "suspend", "power", "battery", "lid", "caffeinate", "insomnia", "keep awake"];
    Global Behavior "windowLightDismiss" in "Windows":
        "Close on outside click",
        "Click empty space outside a task window to close it. Controls, task cards, and running terminals still act on the first click. The agent keeps running and reattaches when you reopen the task.",
        ["dismiss", "click outside", "window", "peek", "close", "light dismiss", "task window"];
    Global Behavior "restoreWindowPosition" in "Windows":
        "Restore window position",
        "Remember window size and position between launches",
        ["size", "bounds", "remember"];
    Global Behavior "linkClickTarget" in ("Links", context: "settings card"):
        "Click opens links in",
        "Terminal links, the PR pill and a task's artifacts open here, and Ctrl or Cmd click opens the other browser.",
        ["link", "url", "browser", "open", "click", "ctrl", "cmd", "default browser", "kangentic browser", "external", "pull request", "artifact"];
    Global Notifications "notifications.onAgentIdle" in "Events":
        "Agent idle",
        "When an agent finishes its turn, has a question, or needs your approval",
        ["desktop", "toast", "alert"];
    Global Notifications "notifications.onAgentCrash" in "Events":
        "Agent crash",
        "When an agent session ends unexpectedly. Desktop alerts on error exits only; toasts cover clean exits too.",
        ["desktop", "toast", "alert", "crash", "exit", "failed", "ended"];
    Global Notifications "notifications.onPlanComplete" in "Events":
        "Plan complete",
        "When a plan finishes and the task auto-moves",
        ["desktop", "toast", "alert"];
    Global Notifications "notifications.onWorkflowComplete" in "Events":
        "Workflow complete",
        "When every task in a workflow reaches Done",
        ["desktop", "toast", "alert", "workflow", "linked tasks"];
    Global Notifications "notifications.onWorkflowStalled" in "Events":
        "Workflow stalled",
        "When a running workflow cannot move a task on by itself",
        ["desktop", "toast", "alert", "workflow", "stuck", "recovery", "linked tasks"];
    Global Notifications "notifications.onSpawnStalled" in "Events":
        "Spawn stalled",
        "When a task spawn waits too long on the git queue while preparing",
        ["desktop", "toast", "alert", "queue", "fetching", "worktree", "preparing"];
    Global Notifications "notifications.toasts.durationSeconds" in "Toasts":
        "How long toasts appear, in seconds",
        "A toast with a button stays until you close it.",
        ["toast", "timeout", "seconds", "auto-dismiss", "duration"];
    Global Notifications "notifications.toasts.maxCount" in "Toasts":
        "Maximum toasts on screen",
        "Past this, the oldest timed toast makes way for a new one.",
        ["toast", "limit", "count", "stack"];
    Global Notifications "notifications.muted":
        "Mute notifications",
        "Silences all notifications on this machine until turned off.",
        ["mute", "silent", "quiet", "do not disturb", "sound", "toast", "desktop"];
    Global Notifications "notifications.appBadge":
        "App icon badge",
        "Shows how many agents need you, on the taskbar or dock.",
        ["badge", "count", "taskbar", "dock", "overlay", "waiting"];
    Global Hotkeys "hotkeys":
        "Hotkeys",
        "Rebind keyboard hotkeys",
        ["keyboard", "hotkey", "keybind", "rebind", "key", "ctrl", "cmd", "shift", "combo"];
    Global Dictation "dictation.enabled" in "Voice dictation":
        "Voice dictation",
        "Hold push-to-talk to speak into a terminal or text field.",
        ["enable", "off", "disable", "on", "toggle", "engine", "streaming", "live", "whisper", "parakeet", "nemotron", "sherpa", "preset", "mode", "best", "balanced", "light", "fastest", "accuracy", "license", "remote", "cloud", "on-device", "local", "model", "voice", "dictation", "speech", "microphone", "mic", "transcribe", "stt", "push to talk"];
    Global Dictation "dictation.language" in "Transcription":
        "Language",
        "The language you speak. The models adapt to your choice.",
        ["language", "locale", "multilingual", "spanish", "portuguese", "french", "italian", "german", "english", "voice", "dictation"];
    Global Dictation "dictation.autoSubmit" in "Voice dictation":
        "Auto-submit",
        "Press Enter after inserting, or leave the text for you to review and send.",
        ["send", "submit", "enter", "auto", "release", "commit", "voice", "dictation"];
    Global Dictation "dictation.releaseBufferMs" in "Voice dictation":
        "Release buffer",
        "Keep capturing briefly after release so the last word is not clipped.",
        ["release", "buffer", "tail", "trailing", "capture", "delay", "grace", "clip", "cutoff", "word", "voice", "dictation", "push to talk"];
    Global Dictation "dictation.remote" in "Transcription":
        "Cloud endpoint",
        "OpenAI-compatible /v1/audio/transcriptions endpoint for the final text, used when Refinement model is Cloud endpoint. Only the final clip is sent; the live preview stays on this machine.",
        ["remote", "cloud", "openai", "endpoint", "api", "url", "voice", "dictation", "refinement", "custom"];
    Global Workflows "workflows.agentCard":
        "Workflow agent",
        "Plans each workflow, and nothing starts until one is chosen.",
        ["workflow", "agent", "planner", "planning", "plan", "model", "effort", "claude", "haiku", "sonnet", "opus"];
    Global Workflows "workflows.agent" in "Workflow agent":
        "Agent",
        "Which agent plans each workflow, in the Workflows page's left pane. No workflow agent starts until one is chosen.",
        ["workflow", "agent", "planner", "planning", "plan", "claude", "pane"];
    Global Workflows "workflows.model" in "Workflow agent":
        "Model",
        "The model it plans with. Required when the agent takes one.",
        ["workflow", "agent", "planner", "model", "cost", "tokens", "haiku", "sonnet", "opus"];
    Global Workflows "workflows.effort" in "Workflow agent":
        "Effort",
        "Unset runs at the agent's own level.",
        ["workflow", "agent", "planner", "effort", "reasoning", "speed", "low", "high"];
    Global Workflows "automation.agentCard":
        "Automation agent",
        "Judges conditions and steps, names tasks, drafts commits.",
        ["automation", "condition", "check", "checks", "workflow", "step", "judge", "agent", "model", "turn end", "only if", "name", "title", "auto-name", "rename", "command terminal", "commit message", "draft", "pull request description"];
    Global Workflows "automation.agent" in "Automation agent":
        "Agent",
        "Which agent answers Conditions, names tasks and Command Terminals, and drafts commit messages; nothing runs until one is chosen.",
        ["automation", "condition", "check", "agent", "claude", "codex", "workflow", "only if", "name", "title", "auto-name"];
    Global Workflows "automation.model" in "Automation agent":
        "Model",
        "A small, fast model is usually enough to read one reply and answer yes or no.",
        ["automation", "condition", "check", "model", "cost", "cheap", "haiku", "sonnet", "tokens"];
    Global Workflows "automation.effort" in "Automation agent":
        "Effort",
        "Unset runs at the agent's recommended level.",
        ["automation", "condition", "check", "effort", "reasoning", "speed", "low", "high"];
    Global Workflows "workflows.agentPrompt":
        "Workflow agent prompt",
        "The first message it gets for a new workflow.",
        ["workflow", "agent", "prompt", "first message", "planning", "plan", "brief", "template", "columns", "instructions"];
    Global KnowledgeGraph "knowledgeGraph.indexingEnabled":
        "Index",
        "What Quick Find and the Knowledge Graph search.",
        ["index", "conversation", "conversations", "transcript", "tasks", "commits", "sources", "search", "recall", "memory", "privacy", "local", "offline", "history", "rebuild"];
    Global KnowledgeGraph "knowledgeGraph.enabled":
        "Knowledge Graph",
        "Finds your work by meaning and answers questions.",
        ["knowledge graph", "graph", "semantic", "semantic search", "smart", "embedding", "vector", "meaning", "recall", "search", "model", "local model", "offline", "memory", "download", "ask"];
    Global KnowledgeGraph "knowledgeGraph.localModel" in "Knowledge Graph":
        "Search quality",
        "The local model that finds by meaning and draws the map; changing it re-indexes in the background.",
        ["embedding", "model", "semantic", "quality", "size", "accuracy", "accurate", "best", "light", "granite", "bge", "tier", "download", "license"];
    Global KnowledgeGraph "knowledgeGraph.acceleration" in "Knowledge Graph":
        "Model acceleration",
        "Where the local model runs. Auto uses the GPU when there is one.",
        ["gpu", "cpu", "hardware", "acceleration", "directml", "webgpu", "device", "semantic", "embedding", "performance", "offload", "model"];
    Global KnowledgeGraph "knowledgeGraph.agent" in "Knowledge Graph":
        "Agent",
        "Which agent answers your questions and writes the task summaries.",
        ["answering", "answer", "ask", "agent", "memory", "knowledge", "graph", "question", "claude", "codex", "recall", "semantic", "cite", "answers", "summaries"];
    Global KnowledgeGraph "knowledgeGraph.model" in "Knowledge Graph":
        "Model",
        "A small model answers as well and faster, but invents more details in task summaries.",
        ["answering", "model", "answer", "ask", "memory", "knowledge", "graph", "cost", "cheap", "haiku", "sonnet", "opus", "tokens", "budget", "summary", "summaries"];
    Global KnowledgeGraph "knowledgeGraph.effort" in "Knowledge Graph":
        "Effort",
        "Higher effort answers slower and can help counts across many tasks; summaries always use the agent's default.",
        ["answering", "effort", "reasoning", "answer", "ask", "memory", "knowledge", "graph", "speed", "fast", "cost", "low", "high"];
    Global KnowledgeGraph "knowledgeGraph.taskSummaries" in "Index":
        "Task summaries",
        "A sentence or two per Done task, so questions find it.",
        ["summary", "summaries", "summarize", "finished", "done", "task", "memory", "knowledge", "graph", "search", "cost", "background"];
    Global KnowledgeGraph "knowledgeGraph.sourceCode" in "Index":
        "Source code",
        "The project's code and docs, so answers can explain it.",
        ["code", "source", "codebase", "repository", "files", "docs", "branch", "ask", "answer", "knowledge", "graph", "embed", "index"];
    Global Privacy "privacy.info":
        "Privacy",
        "Analytics and data collection policy",
        ["telemetry", "analytics", "umami", "gdpr", "opt out", "knowledge graph", "agent"];
    Global Developer "developer.activityDebugOverlay":
        "Activity engine debug overlay",
        "A floating panel of each session's activity state and last transitions, also written to .kangentic/debug.",
        ["debug", "overlay", "diagnostic", "engine", "activity", "thinking", "idle", "subagent", "background", "shell", "reason", "spinner"];
    Global Developer "developer.persistConsoleLogs":
        "Persistent console logs",
        "Also saves info, debug and log output to .kangentic/logs, beside the errors and warnings always kept.",
        ["console", "logs", "log", "debug", "info", "ndjson", "diagnostic", "tail", "persist"];
    Global Developer "developer.crashReports":
        "Crash reports",
        "Every crash writes a record with its source-mapped stack to .kangentic/logs/crashes; it is always on.",
        ["crash", "exception", "rejection", "stack", "gpu", "renderer", "preload", "diagnostic", "error"];
    Global Developer "developer.recordIpcTraffic":
        "Record IPC traffic",
        "Logs each IPC call to .kangentic/logs with mutating channels redacted; on by default only in /preview.",
        ["ipc", "traffic", "record", "channel", "log", "diagnostic", "preview", "redact"];
    @dev Global Developer "developer.previewInspectionServer" in "Dev inspection bridge":
        "Inspection bridge",
        "Serves screenshots, input, DOM and state queries to the devtools MCP tools, on a localhost port with no auth.",
        ["inspection", "bridge", "devtools", "mcp", "screenshot", "dom", "react", "preview", "localhost"];
    @dev Global Developer "developer.previewEvalEnabled" in "Dev inspection bridge":
        "Allow unsafe operations",
        "Lets the devtools tools run JavaScript in the renderer, inject activity events and send raw terminal input.",
        ["eval", "unsafe", "javascript", "inject", "event", "pty", "input", "devtools", "stress"];
    @dev Global Developer "developer.stallProfiler" in "Dev inspection bridge":
        "Stall profiler",
        "Names the heaviest functions of each main-process stall in the event-loop report.",
        ["stall", "profiler", "profile", "event loop", "lag", "cpu", "main process", "jank", "freeze"];
    @dev Global Developer "developer.devTriggers":
        "Dev triggers",
        "Open the surfaces a dev session cannot reach on its own.",
        ["trigger", "release notes", "modal", "whats new", "announcements", "feed", "onboarding", "checklist", "dev"];
    Global Mobile "mobileBridge.enabled":
        "Mobile bridge",
        "Connect a phone over an end-to-end encrypted relay.",
        ["mobile", "phone", "companion", "pair", "pairing", "qr", "relay", "bridge", "remote"];
    Global Mobile "mobileBridge.relayMode":
        "Relay",
        "Forwards encrypted traffic and never holds your keys.",
        ["relay", "server", "hosted", "local", "custom", "self-host", "official", "mobile", "kangentic relay", "cloud", "kangentic cloud"];
    Global Mobile "mobileBridge.relayUrl":
        "Custom relay address",
        "The self-hosted relay to dial when Relay is set to Custom.",
        ["relay", "server", "url", "address", "self-host", "websocket", "mobile", "custom"];
    Global Mobile "mobileBridge.pairing":
        "Pair a device",
        "Scan a QR code with the Kangentic mobile app to pair a new phone.",
        ["pair", "pairing", "qr", "scan", "phone", "mobile", "sas", "code"];
    Global Mobile "mobileBridge.devices":
        "Phones",
        "Phones paired to this desktop, identified by key fingerprint.",
        ["paired", "devices", "phone", "revoke", "rename", "fingerprint", "mobile"];
    Global Mobile "mobileBridge.getApp":
        "Kangentic Mobile",
        "The phone companion app for checking on agents, answering prompts, and reviewing diffs. Links out to its docs, where the install instructions live.",
        ["install", "download", "get the app", "app", "mobile", "phone", "android", "ios", "docs", "play", "store"];
    Global Ssh "ssh.hosts":
        "Hosts",
        "Linux machines Kangentic runs agents on over SSH.",
        ["ssh", "remote", "host", "server", "linux", "machine", "add host", "key", "fingerprint", "password", "jump host", "remove", "reconnect"];
    Global Ssh "ssh.client":
        "SSH client",
        "The ssh program on this computer that Kangentic connects with.",
        ["ssh", "openssh", "client", "version", "install", "ssh.exe"];
}
