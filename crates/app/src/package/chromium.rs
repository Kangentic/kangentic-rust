//! Chromium in a package: the program that draws the Browser panes on Linux, and the framework with its helper apps on
//! macOS. Windows has WebView2 instead.
//!
//! `CEF_PATH` names the folder that holds Chromium's files, one folder for each version.

use std::env::consts::{ARCH, OS};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{Value, json};

use super::PROFILE;
use crate::error::AppError;
use crate::live::{cargo, finish, plain};
use crate::shipped::{CHROMIUM_LIBRARY, CHROMIUM_PROGRAM};

const FOLDER_VARIABLE: &str = "CEF_PATH";
const FRAMEWORK: &str = "Chromium Embedded Framework.framework";

/// The app's program, whose name the helper apps begin with.
const PROGRAM: &str = "kangentic-app";

/// The helper apps: what stands behind the name, and behind the app's identifier.
const HELPERS: [(&str, &str); 3] = [("", ""), (" (GPU)", ".gpu"), (" (Renderer)", ".renderer")];

pub struct Chromium {
    /// The files of this system, of the version that `Cargo.lock` names.
    folder: PathBuf,
}

impl Chromium {
    /// None on Windows, which needs none of it.
    pub fn find(checkout: &Path) -> Result<Option<Self>, AppError> {
        if OS == "windows" {
            return Ok(None);
        }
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
        Ok(Some(Self { folder }))
    }

    pub fn file(&self, name: &str) -> PathBuf {
        self.folder.join(name)
    }

    /// Builds the program that holds Chromium.
    pub fn build(checkout: &Path) -> Result<(), AppError> {
        let mut command = cargo(checkout);
        command.args([
            "build",
            "--profile",
            PROFILE,
            "-p",
            "kangentic-chromium-pane",
        ]);
        command.args(["--features", "engine", "--bin", CHROMIUM_PROGRAM]);
        finish(command, "cargo")
    }

    /// The library comes with 1.2 GB of debug symbols.
    pub fn take_symbols_out(files: &Path) -> Result<(), AppError> {
        let mut command = plain(Path::new("strip"), files);
        command.arg("--strip-unneeded").arg(CHROMIUM_LIBRARY);
        finish(command, "strip")
    }

    /// Makes the helper apps of macOS in `made`, and gives what the bundler has to be told of them and the framework.
    ///
    /// The bundler signs the framework and the app, and not the helpers. They are signed here for this Mac alone. A
    /// release has to sign them with its own name before the bundler packs them.
    pub fn parts_of_mac(
        &self,
        made: &Path,
        built: &Path,
        identifier: &str,
    ) -> Result<Value, AppError> {
        let helpers = made.join("helpers");
        let mut files = serde_json::Map::new();
        for (name, ending) in HELPERS {
            let name = format!("{PROGRAM} Helper{name}");
            let app = helpers.join(format!("{name}.app"));
            let failed = || AppError::io(format!("cannot make {name}"));
            let programs = app.join("Contents").join("MacOS");
            fs::create_dir_all(&programs).map_err(failed())?;
            let about = helper_info(&name, &format!("{identifier}.helper{ending}"));
            fs::write(app.join("Contents").join("Info.plist"), about).map_err(failed())?;
            fs::copy(built, programs.join(&name)).map_err(failed())?;
            finish(sign(&app, ending.is_empty(), made)?, "codesign")?;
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

/// What `mac-pane.md` asks for: Chromium compiles scripts while it runs, in two of the three.
const COMPILES_SCRIPTS: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>com.apple.security.cs.allow-jit</key><true/>
  <key>com.apple.security.cs.disable-library-validation</key><true/>
</dict></plist>
"#;

/// Libraries of another signer are allowed in each: the framework is signed by the bundler and these are not.
const LOADS_THE_FRAMEWORK: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>com.apple.security.cs.disable-library-validation</key><true/>
</dict></plist>
"#;

fn sign(app: &Path, is_plain: bool, made: &Path) -> Result<Command, AppError> {
    let (name, allowed) = if is_plain {
        ("helper.plist", LOADS_THE_FRAMEWORK)
    } else {
        ("helper-with-scripts.plist", COMPILES_SCRIPTS)
    };
    let entitlements = made.join(name);
    fs::write(&entitlements, allowed)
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

/// As `crates/main/browser/chromium/examples/mac_bundle.sh` writes it.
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
        let name = format!("{PROGRAM} Helper{name}");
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

/// Says that a file of Chromium is missing.
pub fn missing(name: &str) -> io::Error {
    let why = format!("{name} is a file of Chromium, and {FOLDER_VARIABLE} names none");
    io::Error::new(io::ErrorKind::NotFound, why)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_the_version_that_the_lock_file_names() {
        let lock = include_str!("../../../../Cargo.lock").replace("\r\n", "\n");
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
    fn a_helper_of_macos_has_its_name_in_its_program_and_in_its_info() {
        let places = places_of_mac();
        assert_eq!(places.len(), 4);
        for name in ["kangentic-app Helper", "kangentic-app Helper (Renderer)"] {
            assert!(places.contains(&format!("Frameworks/{name}.app/Contents/MacOS/{name}")));
            let info = helper_info(name, "com.kangentic.port.helper");
            assert!(info.contains(&format!(
                "<key>CFBundleExecutable</key><string>{name}</string>"
            )));
        }
    }
}
