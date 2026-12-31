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
    use kangentic_program::shipped;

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

    /// Without that right the browser starts nothing on some computers. An update makes the folder anew, so nothing may ask
    /// whether this is one, and it comes before the app opens.
    #[test]
    fn the_browser_may_read_its_folder_after_each_installation() {
        let script = include_str!("../../installer/one-click.nsh");
        let original = include_str!("../../../../build/installer.nsh");
        let grant = r#"nsExec::ExecToLog '"$SYSDIR\icacls.exe" "$INSTDIR" /grant *S-1-15-2-1:(OI)(CI)(RX)'"#;
        assert!(script.contains(grant) && original.contains(grant));
        let after = script.split("!macro NSIS_HOOK_POSTINSTALL").nth(1).unwrap();
        let first = after.lines().find(|line| !line.trim().is_empty()).unwrap();
        assert_eq!(first.trim(), "Call LetTheBrowserRead");
        let function = script.split("Function LetTheBrowserRead").nth(1).unwrap();
        let function = function.split("FunctionEnd").next().unwrap();
        assert!(!function.contains("Abort") && !function.contains("Quit"));
    }

    /// A silent installer leaves out a file that somebody keeps, and goes on.
    #[test]
    fn every_folder_with_a_program_is_looked_at_before_anything_changes() {
        let script = include_str!("../../installer/one-click.nsh");
        for file in shipped::list("windows", "x86_64") {
            let folder = file.to.rsplit_once('/').map_or("", |(folder, _)| folder);
            let is_program = [".exe", ".dll", ".pak", ".dat", ".bin"]
                .iter()
                .any(|ending| file.to.ends_with(ending));
            if folder.is_empty() || !is_program {
                continue;
            }
            let looks = format!(
                "!insertmacro LookAtFilesIn \"\\{}\" \"*.*\"",
                folder.replace('/', "\\")
            );
            assert!(script.contains(&looks), "{looks}");
        }
        let order = [
            "Call LetOnlyOneInstall",
            "Call WaitForTheFiles",
            "Call RemoveOldApp",
        ];
        let places = order.map(|step| script.rfind(step).unwrap());
        assert!(places.is_sorted());
    }

    /// The Restart Manager of Windows ends whoever has a file of the app open, and `taskkill` whoever has its name.
    #[test]
    fn nobody_else_is_ended_for_a_file_that_is_open() {
        let script = include_str!("../../installer/one-click.nsh");
        let ends = include_str!("../../installer/end-programs.nsh");
        assert!(script.contains("!include \"${TAURIDIR}\\installer\\end-programs.nsh\""));
        // Tauri's own macro is taken back, so its parts of the installer and the uninstaller use this one.
        assert!(ends.contains("!macroundef CheckIfAppIsRunning\n!macro CheckIfAppIsRunning "));
        assert_eq!(ends.matches("TerminateProcess(").count(), 1);
        for text in [script, ends] {
            for word in ["RmShutdown", "RestartManager_", "taskkill", "KillProcess"] {
                assert!(!text.contains(word), "{word}");
            }
        }
    }
}
