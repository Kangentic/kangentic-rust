//! The installer of Windows: what it is told beyond Tauri's own template. `installer/one-click.nsh` does the work.

use kangentic_program::identity::{COMMAND, OLD_APP};

/// The first lines of the installer's script. The names come from the identity of this build, so the script has none.
pub fn hooks() -> String {
    format!(
        "!define COMMAND \"{COMMAND}\"\n!define OLDAPP \"{OLD_APP}\"\n!include \"${{TAURIDIR}}\\installer\\one-click.nsh\"\n"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Without one of them the installer would look for a folder or an old app that is called `${...}`.
    #[test]
    fn the_script_is_told_every_name_it_uses() {
        let script = include_str!("../../installer/one-click.nsh");
        let told = hooks();
        for name in ["COMMAND", "OLDAPP"] {
            assert!(script.contains(&format!("${{{name}}}")), "{name}");
            assert!(told.contains(&format!("!define {name} \"")), "{told}");
        }
        assert!(told.contains("one-click.nsh"), "{told}");
        assert!(!script.contains(COMMAND) && !script.contains(OLD_APP));
    }
}
