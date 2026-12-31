//! What the check of the pages lets through, each with its reason.

/// Pages nobody keeps true.
pub const LEFT_ALONE: &[(&str, &str)] = &[
    ("docs/audits/", "history: what an audit found on its day"),
    (
        "docs/research/",
        "history: what was compared before a decision",
    ),
    ("docs/telemetry/", "the task error-reports writes it"),
    ("docs/log.md", "history of the pages"),
];

/// Parts of a page that are not about the Rust app: the page, the heading and the reason.
pub const LEFT_SECTIONS: &[(&str, &str, &str)] = &[(
    "docs/contributing/developer-guide.md",
    "The tests of the original",
    "it is about the tests of 0.74.0, which are frozen with it",
)];

/// Files of the Electron folders a page may name.
pub const ELECTRON_FILES: &[(&str, &str)] = &[
    (
        "src/locales/",
        "the texts of 0.74.0, which the copy the app is built from is compared with",
    ),
    (
        "src/main/agent/adapters/opencode/plugin/",
        "OpenCode loads these plugins as JavaScript, so the Rust app ships them as they are",
    ),
    ("demo/README.md", "the web demo has a page of its own"),
    (
        "packages/protocol/",
        "the phone app's package, which is not frozen and follows crates/protocol",
    ),
    (
        "tests/unit/protocol/",
        "the tests of that package, which each pull request plays",
    ),
    (
        "tests/unit/cursor-rules.test.ts",
        "it tests a script that has nothing to do with the app",
    ),
];

/// `sources:` entries that `tests/unit/docs-bundle.test.ts` holds in their place: the page and the entry.
pub const HELD_SOURCES: &[(&str, &str)] = &[
    (
        "docs/integrations/agents/claude-code.md",
        "src/main/agent/adapters/claude/claude-adapter.ts",
    ),
    ("docs/settings/app-config.md", "src/shared/types.ts"),
    (
        "docs/architecture/embedded-browser/browser-pane.md",
        "src/shared/browser/external-url.ts",
    ),
    (
        "docs/architecture/sessions/terminal-ownership.md",
        "src/shared/browser/external-url.ts",
    ),
];

/// Names, files and commands of others that look like ours.
pub const NOT_OURS: &[(&str, &str)] = &[
    (
        "scripts/list-changes.js",
        "a script of the reader, in an example",
    ),
    (
        "scripts/archive.sh",
        "a script of the reader, in an example",
    ),
    ("npm run stop", "a command of the reader, in an example"),
    ("reply.ts", "a file an agent edits, in an example"),
    ("hook_names.rs", "of Codex"),
    ("exec_events.rs", "of Codex"),
    ("wire-manifest.d.ts", "of Kimi Code"),
    ("session-event.ts", "of OpenCode"),
    ("token-usage.ts", "of OpenCode"),
    ("instance-store.ts", "of OpenCode"),
    ("tool-names.ts", "of Qwen Code"),
    ("useAttentionNotifications.ts", "of Qwen Code"),
    ("edit.ts", "of Qwen Code"),
    ("write-file.ts", "of Qwen Code"),
    ("pasted-image-paths.ts", "of Qwen Code"),
    ("localNotifier.ts", "of the phone app"),
    ("list_agents", "a tool of Codex"),
    ("parent_session_id", "a column of Goose"),
];

/// Words after `Settings >` that are the settings of something else.
pub const OTHER_SETTINGS: &[(&str, &str)] = &[
    ("Environments", "of a GitHub repository"),
    ("Member privileges", "of a GitHub organization"),
    ("Account", "of a board service"),
    ("Apps", "of Windows"),
    ("Devices screen", "of the phone app"),
];

/// Tools that were thought of and never made.
pub const NEVER_MADE: &[(&str, &str)] = &[
    ("kangentic_sign_in", "a page says why there is none"),
    (
        "kangentic_search_everything",
        "a page says why there is none",
    ),
];

/// Rust files that write an address of the website themselves.
pub const OWN_ADDRESS: &[(&str, &str)] = &[
    (
        "crates/shared/types/src/docs_links.rs",
        "the one file with the links",
    ),
    (
        "crates/devtools/main/src/seed/git_changes.rs",
        "made-up text of a preview",
    ),
    (
        "crates/main/boards/adapters/bitbucket/src/accounts.rs",
        "a sign-in address, not a page",
    ),
    (
        "crates/main/boards/adapters/jira/src/accounts.rs",
        "a sign-in address, not a page",
    ),
    (
        "crates/main/boards/adapters/jira/src/oauth.rs",
        "a sign-in address, not a page",
    ),
    (
        "crates/renderer/components/settings/tabs/src/mobile_devices_tab.rs",
        "written out by its task, and its test holds it to the same addresses",
    ),
];

pub fn has(list: &[(&str, &str)], name: &str) -> bool {
    list.iter().any(|(one, _)| *one == name)
}
