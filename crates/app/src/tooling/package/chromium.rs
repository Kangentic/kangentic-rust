//! Chromium in a package: the program that draws the app and its Browser panes on Windows and Linux, and the framework with its
//! helper apps on macOS.
//!
//! `CEF_PATH` names the folder that holds Chromium's files, one folder for each version.

use std::env::consts::{ARCH, OS};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use kangentic_program::identity::PRODUCT;
use serde_json::{Value, json};

use super::{CARRY_RUNTIME, PROFILE};
use crate::error::AppError;
use crate::shipped::{CHROMIUM_LIBRARY, CHROMIUM_PROGRAM, CHROMIUM_STARTED};
use crate::tooling::live::{cargo, finish, plain};

const FOLDER_VARIABLE: &str = "CEF_PATH";
const FRAMEWORK: &str = "Chromium Embedded Framework.framework";

/// A browser that was built for the tests has this variable's name in it (`helper.rs` of the crate).
const FOR_TESTS: &[u8] = b"KANGENTIC_DRIVEN_PORT";

/// The helper apps: what stands behind the name, and behind the app's identifier.
const HELPERS: [(&str, &str); 3] = [("", ""), (" (GPU)", ".gpu"), (" (Renderer)", ".renderer")];

/// Chromium looks for them by the name of the app's program.
fn helper_name(kind: &str) -> String {
    format!("{PRODUCT} Helper{kind}")
}

pub struct Chromium {
    /// The files of this system, of the version that `Cargo.lock` names.
    folder: PathBuf,
}

impl Chromium {
    pub fn find(checkout: &Path) -> Result<Self, AppError> {
        let lock = fs::read_to_string(checkout.join("Cargo.lock"))
            .map_err(AppError::io("cannot read Cargo.lock"))?;
        let version = version_in(&lock).ok_or_else(|| {
            AppError::NotWhole("Cargo.lock names no version of Chromium".to_owned())
        })?;
        let how = format!(
            "Set {FOLDER_VARIABLE} to the folder that holds {version}. `node scripts/port-chromium.mjs get` fetches it"
        );
        let all = std::env::var_os(FOLDER_VARIABLE).unwrap_or_default();
        let folder = Path::new(&all).join(version).join(folder_of(OS, ARCH));
        if all.is_empty() || !folder.is_dir() {
            return Err(AppError::NoTool { path: folder, how });
        }
        Ok(Self { folder })
    }

    #[cfg(test)]
    pub fn in_folder(folder: &Path) -> Self {
        Self {
            folder: folder.to_owned(),
        }
    }

    pub fn file(&self, name: &str) -> PathBuf {
        self.folder.join(name)
    }

    /// What builds the program that holds Chromium. On Windows it is a library, and the last words go to the compiler.
    pub fn build(checkout: &Path) -> Command {
        let mut command = cargo(checkout);
        command.arg(if OS == "windows" { "rustc" } else { "build" });
        command.args(["--profile", PROFILE, "-p", "kangentic-chromium-pane"]);
        command.args(["--features", "engine"]);
        if OS == "windows" {
            command.args(["--lib", "--crate-type", "cdylib", "--"]);
            for argument in CARRY_RUNTIME {
                command.args(["-C", &format!("link-arg={argument}")]);
            }
        } else {
            command.args(["--bin", CHROMIUM_PROGRAM]);
        }
        command
    }

    /// Whoever reaches the port for the tests can type into every terminal, so no package may have it.
    pub fn check_built(built: &Path) -> Result<(), AppError> {
        let library = built.join(format!("{CHROMIUM_STARTED}.dll"));
        let bytes = fs::read(&library)
            .map_err(AppError::io(format!("cannot read {}", library.display())))?;
        if bytes.windows(FOR_TESTS.len()).any(|part| part == FOR_TESTS) {
            return Err(AppError::NotWhole(
                "the browser was built with the port for tests".to_owned(),
            ));
        }
        Ok(())
    }

    /// The library comes with 1.2 GB of debug symbols.
    pub fn take_symbols_out(files: &Path) -> Result<(), AppError> {
        let mut command = plain(Path::new("strip"), files);
        command.arg("--strip-unneeded").arg(CHROMIUM_LIBRARY);
        finish(command, "strip")
    }

    /// Makes the helper apps of macOS in `made`, and gives what the bundler has to be told of them and the framework.
    ///
    /// The bundler signs the framework and the app, and not the helpers. They are signed here for this Mac alone, with the
    /// rights they need. `Signer::pack_mac` keeps the rights and puts a name in.
    pub fn parts_of_mac(
        &self,
        made: &Path,
        built: &Path,
        identifier: &str,
    ) -> Result<Value, AppError> {
        let helpers = made.join("helpers");
        let mut files = serde_json::Map::new();
        for (name, ending) in HELPERS {
            let name = helper_name(name);
            let app = helpers.join(format!("{name}.app"));
            let failed = || AppError::io(format!("cannot make {name}"));
            let programs = app.join("Contents").join("MacOS");
            fs::create_dir_all(&programs).map_err(failed())?;
            let about = helper_info(&name, &format!("{identifier}.helper{ending}"));
            fs::write(app.join("Contents").join("Info.plist"), about).map_err(failed())?;
            fs::copy(built, programs.join(&name)).map_err(failed())?;
            finish(sign(&app, made)?, "codesign")?;
            files.insert(format!("Frameworks/{name}.app"), json!(app));
        }
        let framework = self.file(FRAMEWORK);
        if !framework.is_dir() {
            return Err(AppError::NotWhole(format!(
                "{} is missing",
                framework.display()
            )));
        }
        Ok(json!({ "frameworks": [framework], "files": files }))
    }
}

/// Chromium starts all its processes in the plain helper, those of the pages too. A page compiles its scripts while it runs, and
/// without the right to that its process ends at once and the window stays empty. Libraries of another signer are allowed,
/// because the framework is signed by the bundler and these are not.
const RIGHTS: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>com.apple.security.cs.allow-jit</key><true/>
  <key>com.apple.security.cs.disable-library-validation</key><true/>
</dict></plist>
"#;

fn sign(app: &Path, made: &Path) -> Result<Command, AppError> {
    let entitlements = made.join("helper.plist");
    fs::write(&entitlements, RIGHTS)
        .map_err(AppError::io("cannot write the entitlements of a helper"))?;
    let mut command = plain(Path::new("codesign"), made);
    command.args([
        "--force",
        "--sign",
        "-",
        "--options",
        "runtime",
        "--entitlements",
    ]);
    command.arg(entitlements).arg(app);
    Ok(command)
}

/// As `crates/main/browser/app-window/examples/mac_bundle.sh` writes it.
fn helper_info(name: &str, identifier: &str) -> String {
    let version = env!("CARGO_PKG_VERSION");
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key><string>en</string>
  <key>CFBundleDisplayName</key><string>{name}</string>
  <key>CFBundleExecutable</key><string>{name}</string>
  <key>CFBundleIdentifier</key><string>{identifier}</string>
  <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
  <key>CFBundleName</key><string>{name}</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>{version}</string>
  <key>CFBundleVersion</key><string>{version}</string>
  <key>LSEnvironment</key><dict><key>MallocNanoZone</key><string>0</string></dict>
  <key>LSMinimumSystemVersion</key><string>13.0</string>
  <key>LSUIElement</key><string>1</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSSupportsAutomaticGraphicsSwitching</key><true/>
</dict>
</plist>
"#
    )
}

/// What an app of macOS holds of this in `Contents`, to find one that is not whole.
pub fn places_of_mac() -> Vec<String> {
    let framework = format!("Frameworks/{FRAMEWORK}/Chromium Embedded Framework");
    let helpers = HELPERS.iter().map(|(name, _)| {
        let name = helper_name(name);
        format!("Frameworks/{name}.app/Contents/MacOS/{name}")
    });
    [framework].into_iter().chain(helpers).collect()
}

/// The version of Chromium's files: what stands behind the `+` of the crate's.
fn version_in(lock: &str) -> Option<&str> {
    let mut lines = lock.lines().skip_while(|line| *line != r#"name = "cef""#);
    let version = lines
        .nth(1)?
        .strip_prefix(r#"version = ""#)?
        .strip_suffix('"')?;
    Some(version.split_once('+')?.1)
}

/// The name that `cef-dll-sys` gives the folder of a system.
fn folder_of(system: &str, processor: &str) -> String {
    format!("cef_{system}_{processor}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_the_version_that_the_lock_file_names() {
        let lock = include_str!("../../../../../Cargo.lock").replace("\r\n", "\n");
        let version = version_in(&lock).unwrap();
        assert_eq!(version.split('.').count(), 3, "{version}");
        assert_eq!(
            version_in("name = \"cef\"\nversion = \"1.2.3+4.5.6\"\n"),
            Some("4.5.6")
        );
        assert_eq!(
            version_in("name = \"other\"\nversion = \"1.2.3+4.5.6\"\n"),
            None
        );
        assert_eq!(folder_of("linux", "x86_64"), "cef_linux_x86_64");
    }

    #[test]
    fn a_browser_with_the_port_for_tests_is_in_no_package() {
        // Who renames the variable has to say it here too.
        let helper = include_str!("../../../../main/browser/chromium/src/helper.rs");
        let variable = std::str::from_utf8(FOR_TESTS).unwrap();
        assert!(helper.contains(&format!("std::env::var(\"{variable}\")")));
        let built = tempfile::tempdir().unwrap();
        assert!(
            Chromium::check_built(built.path()).is_err(),
            "none is there"
        );
        let library = built.path().join("kangentic_chromium_pane.dll");
        fs::write(&library, "a browser for users").unwrap();
        Chromium::check_built(built.path()).unwrap();
        fs::write(&library, format!("a browser with {variable} in it")).unwrap();
        let refused = Chromium::check_built(built.path()).unwrap_err().to_string();
        assert!(refused.contains("port for tests"), "{refused}");
    }

    // runs-here: it only reads the words of the command, and starts nothing.
    #[test]
    fn the_browser_of_a_package_is_built_without_what_the_tests_need() {
        let build = Chromium::build(Path::new("."));
        let words: Vec<_> = build
            .get_args()
            .map(|word| word.to_string_lossy().into_owned())
            .collect();
        let words = words.join(" ");
        assert!(words.contains("--features engine --"), "{words}");
        assert!(words.contains(&format!("--profile {PROFILE}")), "{words}");
    }

    // runs-here: it only reads the words of the command, and starts nothing.
    #[test]
    fn a_helper_of_macos_may_compile_the_scripts_of_a_page() {
        let made = tempfile::tempdir().unwrap();
        let sign = sign(Path::new("KangenticPort Helper.app"), made.path()).unwrap();
        let words: Vec<_> = sign.get_args().collect();
        let after = |word: &str| {
            let at = words.iter().position(|one| *one == word).unwrap();
            words[at + 1]
        };
        assert_eq!(after("--options"), "runtime");
        let rights = fs::read_to_string(after("--entitlements")).unwrap();
        for right in ["allow-jit", "disable-library-validation"] {
            let given = format!("<key>com.apple.security.cs.{right}</key><true/>");
            assert!(rights.contains(&given), "{rights}");
        }
    }

    #[test]
    fn a_helper_of_macos_has_its_name_in_its_program_and_in_its_info() {
        let places = places_of_mac();
        assert_eq!(places.len(), 4);
        for name in ["KangenticPort Helper", "KangenticPort Helper (Renderer)"] {
            assert!(places.contains(&format!("Frameworks/{name}.app/Contents/MacOS/{name}")));
            let info = helper_info(name, "com.kangentic.port.helper");
            assert!(info.contains(&format!(
                "<key>CFBundleExecutable</key><string>{name}</string>"
            )));
        }
    }
}
