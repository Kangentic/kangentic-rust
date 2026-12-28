use kangentic_agent_common::Platform;
use kangentic_agent_common::files::Files;

use crate::disk::names_in_order;

/// Where the CLI of an agent may be on macOS and Linux when PATH does not say, most likely first. An app that
/// was started from the desktop may have a short PATH. Windows gives every app the whole one.
pub fn standard_unix_fallback_paths(
    files: &(impl Files + ?Sized),
    platform: Platform,
    home: &str,
    program: &str,
) -> Vec<String> {
    if platform.is_windows() {
        return Vec::new();
    }
    let of_system = [
        "/opt/homebrew/bin",
        "/usr/local/bin",
        "/home/linuxbrew/.linuxbrew/bin",
    ];
    let of_user = [
        ".npm-global/bin",
        ".volta/bin",
        ".bun/bin",
        ".local/bin",
        ".cargo/bin",
        "bin",
    ];
    let in_system = of_system.map(|folder| platform.join(&[folder, program]));
    let in_home = of_user.map(|folder| platform.join(&[home, folder, program]));
    // nvm has a folder for each version of Node.
    let versions = platform.join(&[home, ".nvm", "versions", "node"]);
    let of_nvm = names_in_order(files, platform, &versions).unwrap_or_default();
    let in_nvm = of_nvm
        .iter()
        .map(|version| platform.join(&[&versions, version, "bin", program]));
    in_system.into_iter().chain(in_home).chain(in_nvm).collect()
}
