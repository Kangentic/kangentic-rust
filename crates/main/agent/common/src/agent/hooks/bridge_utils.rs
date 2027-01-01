//! `bridge-utils.ts`: where the app keeps what an agent's CLI runs or loads.
//!
//! The original looks for its bridge scripts here. They are one program now, which a build puts beside the
//! app's own. An agent that loads a plugin as JavaScript still gets that file.

use crate::Platform;
use crate::files::Files;

/// Where the hook program is, given the folder of the app's program. It takes the place of
/// `resolveBridgeScript(name)`.
#[must_use]
pub fn agent_hook_program(program_directory: &str, platform: Platform) -> String {
    let name = if platform.is_windows() {
        "agent-hook.exe"
    } else {
        "agent-hook"
    };
    platform.join(&[program_directory, name])
}

/// `resolvePluginScript(adapterName, name)`: the first place that has the plugin, or the one an installed app
/// has it in, so the caller sees that it is missing.
///
/// `program_directory` stands for `__dirname`. From a development build's `target/<profile>`, as from the
/// original's `.vite/build`, the source tree is two folders up.
#[must_use]
pub fn resolve_plugin_script(
    files: &dyn Files,
    platform: Platform,
    program_directory: &str,
    working_directory: &str,
    adapter_name: &str,
    name: &str,
) -> String {
    let file = format!("{name}.mjs");
    let in_source = [
        "crates",
        "main",
        "agent",
        "adapters",
        adapter_name,
        "plugin",
        &file,
    ];
    let installed = platform.join(&[program_directory, "plugins", adapter_name, &file]);
    let candidates = [
        installed.clone(),
        platform.resolve(&[&[program_directory, "..", ".."], &in_source[..]].concat()),
        platform.resolve(&[&[working_directory], &in_source[..]].concat()),
    ];
    let found = candidates
        .into_iter()
        .find(|candidate| files.exists(candidate));
    found.unwrap_or(installed)
}

/// The cases of `tests/unit/bridge-utils.test.ts`.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::MemoryFiles;
    use std::collections::BTreeMap;

    fn resolve(present: &[&str], adapter: &str, name: &str) -> String {
        let files = present
            .iter()
            .map(|path| ((*path).to_owned(), String::new()));
        let files = MemoryFiles::new(&BTreeMap::from_iter(files));
        resolve_plugin_script(
            &files,
            Platform::Linux,
            "/repo/target/debug",
            "/work",
            adapter,
            name,
        )
    }

    #[test]
    fn finds_a_plugin_beside_the_app_first() {
        let installed = "/repo/target/debug/plugins/opencode/kangentic-activity.mjs";
        let in_tree = "/repo/crates/main/agent/adapters/opencode/plugin/kangentic-activity.mjs";
        let in_work = "/work/crates/main/agent/adapters/opencode/plugin/kangentic-activity.mjs";
        let activity = |present: &[&str]| resolve(present, "opencode", "kangentic-activity");
        assert_eq!(activity(&[]), installed);
        assert_eq!(activity(&[in_work]), in_work);
        assert_eq!(activity(&[in_work, in_tree]), in_tree);
        assert_eq!(activity(&[in_work, in_tree, installed]), installed);
        assert_eq!(
            resolve(&[], "codex", "other"),
            "/repo/target/debug/plugins/codex/other.mjs"
        );
    }

    #[test]
    fn names_the_hook_program_beside_the_app() {
        assert_eq!(
            agent_hook_program("/opt/app", Platform::Linux),
            "/opt/app/agent-hook"
        );
        assert_eq!(
            agent_hook_program(r"C:\Program Files\App", Platform::Windows),
            r"C:\Program Files\App\agent-hook.exe"
        );
    }
}
