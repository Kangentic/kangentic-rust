//! Who signs a package. A build for a trial and one of a release go the same way, and differ only in whose name is on them.

use std::env::consts::OS;
use std::path::Path;
use std::process::Command;

use serde_json::{Value, json};

use crate::error::AppError;
use crate::tooling::live::{finish, plain};

const SIGNER: &str = "scripts/port-sign-windows.mjs";
const SIGNER_OF_MAC: &str = "scripts/port-sign-mac.mjs";
const GATE: &str = "scripts/port-check-signed.mjs";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Signer {
    Nobody,
    /// A certificate that a computer of GitHub made for itself.
    Throwaway,
    /// The accounts that sign the app people have.
    Released,
}

impl Signer {
    /// The names of the app decide it, so none of ours ever stands under a trial, and no release goes out unsigned. `team` is the
    /// one of these names that only the released app has. Linux asks no package for a signature, and one of ours has none.
    pub fn of(is_signed: bool, team: &str, system: &str) -> Result<Self, AppError> {
        if system == "linux" {
            return if is_signed {
                Err(AppError::NotWhole(
                    "nobody signs a package of Linux: use `package` without `--signed`".to_owned(),
                ))
            } else {
                Ok(Self::Nobody)
            };
        }
        match (is_signed, team.is_empty()) {
            (false, true) => Ok(Self::Nobody),
            (true, true) => Ok(Self::Throwaway),
            (true, false) => Ok(Self::Released),
            (false, false) => Err(AppError::NotWhole(
                "one with the names of the released app has to be signed: use `package --signed`"
                    .to_owned(),
            )),
        }
    }

    /// What the scripts call it.
    const fn name(self) -> Option<&'static str> {
        match self {
            Self::Nobody => None,
            Self::Throwaway => Some("--as=throwaway"),
            Self::Released => Some("--as=released"),
        }
    }

    pub const fn signs(self) -> bool {
        self.name().is_some()
    }

    /// How Tauri's bundler signs what it makes itself: the app's program, the uninstaller, the parts of NSIS and the installer.
    pub fn command_of_bundler(self, checkout: &Path) -> Option<Value> {
        let script = checkout.join(SIGNER).to_string_lossy().into_owned();
        self.name()
            .map(|name| json!({ "cmd": "node", "args": [script, name, "%1"] }))
    }

    /// Signs what lies in a folder. On Windows what others signed keeps its signature, and on macOS nothing does.
    pub fn sign(self, checkout: &Path, folder: &Path) -> Result<(), AppError> {
        let script = if OS == "macos" { SIGNER_OF_MAC } else { SIGNER };
        self.script(checkout, script, &[folder])
            .map_or(Ok(()), |command| finish(command, "the signer"))
    }

    /// Signs an app of macOS and makes the files of it that people get, in the folder of the bundler.
    pub fn pack_mac(self, checkout: &Path, app: &Path, bundles: &Path) -> Result<(), AppError> {
        self.script(checkout, SIGNER_OF_MAC, &[Path::new("pack"), app, bundles])
            .map_or(Ok(()), |command| finish(command, "port-sign-mac"))
    }

    /// Stops the build at a file that has no signature or no timestamp.
    pub fn check(self, checkout: &Path, places: &[&Path]) -> Result<(), AppError> {
        self.script(checkout, GATE, places)
            .map_or(Ok(()), |command| finish(command, "port-check-signed"))
    }

    fn script(self, checkout: &Path, script: &str, places: &[&Path]) -> Option<Command> {
        let mut command = plain(Path::new("node"), checkout);
        command.args([script, self.name()?]).args(places);
        Some(command)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_names_of_the_app_say_who_signs_it() {
        for system in ["windows", "macos"] {
            let of = |is_signed, team| Signer::of(is_signed, team, system);
            assert_eq!(of(false, "").unwrap(), Signer::Nobody);
            assert_eq!(of(true, "").unwrap(), Signer::Throwaway);
            assert_eq!(of(true, "TEAM").unwrap(), Signer::Released);
            let refused = of(false, "TEAM").unwrap_err().to_string();
            assert!(refused.contains("has to be signed"), "{refused}");
        }
    }

    #[test]
    fn nobody_signs_a_package_of_linux() {
        for team in ["", "TEAM"] {
            assert_eq!(Signer::of(false, team, "linux").unwrap(), Signer::Nobody);
            let refused = Signer::of(true, team, "linux").unwrap_err().to_string();
            assert!(refused.contains("nobody signs a package of Linux"));
        }
    }

    #[test]
    fn the_bundler_signs_by_the_same_script_as_the_build() {
        let checkout = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        assert_eq!(Signer::Nobody.command_of_bundler(&checkout), None);
        assert!(Signer::Nobody.script(&checkout, SIGNER, &[]).is_none());
        for (signer, name) in [
            (Signer::Throwaway, "--as=throwaway"),
            (Signer::Released, "--as=released"),
        ] {
            let command = signer.command_of_bundler(&checkout).unwrap();
            let words = command["args"].as_array().unwrap();
            assert!(Path::new(words[0].as_str().unwrap()).is_file(), "{words:?}");
            assert_eq!(words[1..], [json!(name), json!("%1")]);
            for script in [SIGNER, SIGNER_OF_MAC, GATE] {
                let command = signer.script(&checkout, script, &[Path::new("a")]).unwrap();
                let words: Vec<_> = command.get_args().collect();
                assert_eq!(words, [script, name, "a"]);
                assert!(checkout.join(script).is_file(), "{script}");
            }
        }
    }
}
