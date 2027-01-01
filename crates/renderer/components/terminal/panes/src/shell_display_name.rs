//! What the app calls a shell.

use std::sync::LazyLock;

use kangentic_i18n::t;
use regex::Regex;

use kangentic_markdown::js;

/// The name of the shell at `shell_path`. `on_host` is for one on a remote host, which has no Git Bash. `platform` is
/// this computer's, as Node names it.
#[must_use]
pub fn shell_display_name(shell_path: Option<&str>, on_host: bool, platform: &str) -> String {
    // \x53 is a capital S and \x44 a capital D, which stand for other things in a pattern.
    static WSL: LazyLock<Regex> =
        LazyLock::new(|| js::pattern(r"^[wW][s\x53][lL]S+-[d\x44]S+(D+)"));
    let Some(shell_path) = shell_path.filter(|path| !path.is_empty()) else {
        return t!("Unknown");
    };
    if let Some(wsl) = WSL.captures(shell_path) {
        return format!("WSL: {}", js::trim(&wsl[1]));
    }
    let file_name = shell_path.rsplit(['/', '\\']).next().unwrap_or_default();
    let is_exe = file_name.len() >= 4
        && file_name.as_bytes()[file_name.len() - 4..].eq_ignore_ascii_case(b".exe");
    let base = if is_exe {
        &file_name[..file_name.len() - 4]
    } else {
        file_name
    }
    .to_lowercase();
    let name = match base.as_str() {
        "pwsh" => "PowerShell 7",
        "powershell" => "PowerShell 5",
        "cmd" => return t!("Command Prompt"),
        "bash" if !on_host && platform == "win32" => "Git Bash",
        "nu" => "nushell",
        "" => return t!("Unknown"),
        other => other,
    };
    name.to_owned()
}
