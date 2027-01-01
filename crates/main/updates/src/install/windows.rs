//! Windows: the package is an installer, and it knows the arguments of the installers before it.

use std::path::Path;

use super::{Prepared, Programs};
use crate::download::CheckedFile;
use crate::fault::Fault;

/// The update has to be from whoever signed the program that runs. They are compared by name, because a certificate lasts
/// for days only. A program that nobody signed takes no update.
pub(super) fn prepare(
    programs: &dyn Programs,
    program: &Path,
    file: &CheckedFile,
) -> Result<Prepared, Fault> {
    let refused = |why: String| {
        let message = format!("The new version is not signed by the application owner: {why}");
        Fault::coded("ERR_UPDATER_INVALID_SIGNATURE", message)
    };
    let own = programs.signer_of(program).map_err(|why| {
        refused(format!(
            "the app that runs cannot say who that is, because {why}"
        ))
    })?;
    let new = programs
        .signer_of(file.path())
        .map_err(|why| refused(why.to_string()))?;
    if new != own {
        return Err(refused("somebody else signed it".to_owned()));
    }
    Ok(Prepared(file.path().to_owned()))
}

/// The installer waits until the app has ended.
pub(super) fn install(
    programs: &dyn Programs,
    installer: &Path,
    starts_again: bool,
) -> Result<(), Fault> {
    let mut arguments = vec!["--updated".to_owned(), "/S".to_owned()];
    if starts_again {
        arguments.push("--force-run".to_owned());
    }
    start(programs, installer, &arguments).map(|_| ())
}

/// The same without `/S`, which hides the window.
pub(super) fn install_in_sight(programs: &dyn Programs, installer: &Path) -> Result<u32, Fault> {
    let arguments = ["--updated", "--force-run"].map(str::to_owned);
    start(programs, installer, &arguments)
}

fn start(programs: &dyn Programs, installer: &Path, arguments: &[String]) -> Result<u32, Fault> {
    let started = programs.start(installer, arguments);
    started.map_err(|error| Fault::of_system("Cannot start the installer", &error))
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::super::fake::FakePrograms;
    use super::super::{After, Installer};
    use super::*;

    const APP: &str = "C:/App/app.exe";
    const NEW: &str = "C:/pending/App-Setup-2.exe";

    fn signed_by(app: Option<&str>, new: Option<&str>) -> FakePrograms {
        let signers = [(APP, app), (NEW, new)];
        let signers = signers
            .into_iter()
            .filter_map(|(program, signer)| Some((PathBuf::from(program), signer?.to_owned())));
        FakePrograms {
            signers: signers.collect(),
            ..FakePrograms::default()
        }
    }

    fn prepared(programs: &FakePrograms) -> Result<Prepared, Fault> {
        let file = CheckedFile::of_test(Path::new(NEW));
        prepare(programs, Path::new(APP), &file)
    }

    #[test]
    fn only_an_update_of_the_same_signer_is_installed() {
        assert!(prepared(&signed_by(Some("One"), Some("One"))).is_ok());
        for (app, new) in [
            (Some("One"), Some("Two")),
            (Some("One"), None),
            (None, Some("One")),
            (None, None),
        ] {
            let refused = prepared(&signed_by(app, new)).unwrap_err();
            let code = Some("ERR_UPDATER_INVALID_SIGNATURE");
            assert_eq!(refused.code.as_deref(), code, "{app:?} {new:?}");
        }
    }

    #[test]
    fn the_installer_starts_as_the_electron_app_starts_it() {
        let programs = signed_by(Some("One"), Some("One"));
        let installer = Installer::Windows {
            program: APP.into(),
        };
        let file = CheckedFile::of_test(Path::new(NEW));
        let ready = installer.prepare(&programs, &file).unwrap();
        let after = installer.install(&programs, &ready, true).unwrap();
        assert_eq!(after, After::Ends);
        installer.install(&programs, &ready, false).unwrap();
        let start = format!("start {NEW}|--updated|/S");
        assert_eq!(programs.asked(), [format!("{start}|--force-run"), start]);
    }
}
