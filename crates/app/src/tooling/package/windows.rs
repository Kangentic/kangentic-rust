//! The installer of Windows: what it is told beyond Tauri's own template. `installer/one-click.nsh` does the work.

use kangentic_program::identity::{COMMAND, OLD_APP};

/// The data folder of an installed app, below `%LOCALAPPDATA%`. `place.rs` of `kangentic-program` makes the name.
const DATA_FOLDER: &str = "kangentic-port\\app";

/// The first lines of the installer's script. The names come from the identity of this build, so the script has none.
pub fn hooks() -> String {
    format!(
        "!define COMMAND \"{COMMAND}\"\n!define OLDAPP \"{OLD_APP}\"\n\
         !define DATAFOLDER \"{DATA_FOLDER}\"\n\
         !include /CHARSET=UTF8 \"${{TAURIDIR}}\\installer\\one-click.nsh\"\n"
    )
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::path::Path;

    use kangentic_core::{HOOKS, HOSTS};
    use kangentic_i18n::Locale;
    use kangentic_program::place::Place;
    use kangentic_program::shipped;

    use super::*;

    /// Without one of them the installer would look for a folder or an old app that is called `${...}`.
    #[test]
    fn the_script_is_told_every_name_it_uses() {
        let script = include_str!("../../../installer/one-click.nsh");
        let told = hooks();
        for name in ["COMMAND", "OLDAPP", "DATAFOLDER"] {
            assert!(script.contains(&format!("${{{name}}}")), "{name}");
            assert!(told.contains(&format!("!define {name} \"")), "{told}");
        }
        assert!(told.contains("one-click.nsh"), "{told}");
        assert!(!script.contains(COMMAND) && !script.contains(OLD_APP));
    }

    /// They are copies of programs, and all else in that folder is the user's. An update leaves them, because agents work in one.
    #[test]
    fn the_uninstaller_takes_the_copies_outside_of_the_app_with_it() {
        let script = include_str!("../../../installer/one-click.nsh");
        let after = script.split("!macro NSIS_HOOK_POSTUNINSTALL").nth(1);
        let after = after.unwrap().split("!macroend").next().unwrap();
        for folder in [HOSTS, HOOKS] {
            let removes = format!(r#"RMDir /r "$LOCALAPPDATA\${{DATAFOLDER}}\{folder}""#);
            assert!(after.contains(&removes), "{removes}");
        }
        assert_eq!(after.matches("RMDir").count(), 2);
        let asks = after.find("${If} $UpdateMode <> 1").unwrap();
        assert!(asks < after.find("RMDir").unwrap());
        let installed = Place::of_installed(Path::new("")).data_dir;
        assert_eq!(installed, Path::new(&DATA_FOLDER.replace('\\', "/")));
    }

    /// The window of an update that runs as the app opens is all that somebody sees until then.
    #[test]
    fn an_update_is_named_in_every_language_of_the_app() {
        let script = include_str!("../../../installer/one-click.nsh");
        let function = script.split("Function NameTheUpdate").nth(1).unwrap();
        let function = function.split("FunctionEnd").next().unwrap();
        let lines: Vec<_> = function.lines().map(str::trim).collect();
        let mut texts = BTreeSet::new();
        for locale in Locale::ALL {
            // As Windows numbers the languages, without the country.
            let case = match locale {
                Locale::En => "${CaseElse}",
                Locale::ZhCn | Locale::ZhTw => "${Case} 4 ;",
                Locale::Fr => "${Case} 12 ;",
                Locale::De => "${Case} 7 ;",
                Locale::It => "${Case} 16 ;",
                Locale::Es => "${Case} 10 ;",
                Locale::Ja => "${Case} 17 ;",
                Locale::Ko => "${Case} 18 ;",
                Locale::Ru => "${Case} 25 ;",
                Locale::PtBr => "${Case} 22 ;",
                Locale::Tr => "${Case} 31 ;",
                Locale::Pl => "${Case} 21 ;",
                Locale::Cs => "${Case} 5 ;",
                Locale::Hu => "${Case} 14 ;",
            };
            let place = lines.iter().position(|line| line.starts_with(case));
            let text = lines[place.unwrap() + 1];
            assert!(
                text.starts_with("StrCpy $1 \"") && text.contains("${PRODUCTNAME}"),
                "{text}"
            );
            texts.insert(text);
        }
        // Both kinds of Chinese write it alike.
        assert_eq!(texts.len(), Locale::ALL.len() - 1);
        // A silent one has no window to say it in.
        let install = script.split("!macro NSIS_HOOK_PREINSTALL").nth(1).unwrap();
        assert!(install.contains("${IfNot} ${Silent}\n      Call NameTheUpdate\n    ${EndIf}\n"));
        // Else the compiler reads the letters in the code page of the builder.
        assert!(hooks().contains("!include /CHARSET=UTF8 "));
    }

    /// Nothing else opens the app for somebody who opened it while it was updated after its end.
    #[test]
    fn the_app_opens_once_after_an_update_it_was_opened_during() {
        let script = include_str!("../../../installer/one-click.nsh");
        let after = script.split("!macro NSIS_HOOK_POSTINSTALL").nth(1).unwrap();
        let steps = [
            "Call LetTheBrowserRead",
            "\"--force-run\"",
            "${Else}",
            "\"--updated\"",
            r#"${FileExists} "$EXEDIR\reopen-after-update""#,
            r#"Delete "$EXEDIR\reopen-after-update""#,
            "${ElseIf} $OneClick = 1",
        ];
        let places = steps.map(|step| after.find(step).unwrap_or_else(|| panic!("{step}")));
        assert!(places.is_sorted(), "{places:?}");
    }

    /// Without that right the browser starts nothing on some computers. An update makes the folder anew, so nothing may ask
    /// whether this is one, and it comes before the app opens.
    #[test]
    fn the_browser_may_read_its_folder_after_each_installation() {
        let script = include_str!("../../../installer/one-click.nsh");
        let original = include_str!("../../../../../build/installer.nsh");
        let given = r#""$INSTDIR" /grant *S-1-15-2-1:(OI)(CI)(RX)'"#;
        assert!(original.contains(given));
        let grant = format!(r#"ExecShellWait "open" "$SYSDIR\icacls.exe" '{given} SW_HIDE"#);
        assert!(script.contains(&grant), "{grant}");
        let after = script.split("!macro NSIS_HOOK_POSTINSTALL").nth(1).unwrap();
        let first = after.lines().find(|line| !line.trim().is_empty()).unwrap();
        assert_eq!(first.trim(), "Call LetTheBrowserRead");
        let function = script.split("Function LetTheBrowserRead").nth(1).unwrap();
        let function = function.split("FunctionEnd").next().unwrap();
        assert!(!function.contains("Abort") && !function.contains("Quit"));
    }

    /// The bundler signs the plugins it knows and no other, and a signed package with an unsigned file in it goes nowhere.
    // runs-here: it reads two scripts. Its two colons are how they name a plugin, and no address.
    #[test]
    fn the_scripts_call_only_plugins_that_get_signed() {
        for text in [
            include_str!("../../../installer/one-click.nsh"),
            include_str!("../../../installer/end-programs.nsh"),
        ] {
            // A call of a plugin begins its line. What stands behind a `System::Call` names functions of Windows.
            for line in text.lines() {
                let first = line.split_whitespace().next().unwrap_or_default();
                if let Some((plugin, _)) = first.split_once("::") {
                    assert!(
                        ["System", "nsis_tauri_utils"].contains(&plugin),
                        "{plugin} in {line}"
                    );
                }
            }
        }
    }

    /// A silent installer leaves out a file that somebody keeps, and goes on.
    #[test]
    fn every_folder_with_a_program_is_looked_at_before_anything_changes() {
        let script = include_str!("../../../installer/one-click.nsh");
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
        let script = include_str!("../../../installer/one-click.nsh");
        let ends = include_str!("../../../installer/end-programs.nsh");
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
