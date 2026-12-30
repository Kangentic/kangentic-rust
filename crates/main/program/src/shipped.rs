//! The files an installed app has beside its program. This is the only list of them: one more file is one more
//! line in `list`.
//!
//! The screens, the texts of every language, the sounds and SQLite are inside the program. The models for
//! dictation and for search are downloaded when a person picks one, as in the original.

use std::path::{Path, PathBuf};
use std::{env, io};

use crate::place::{checkout_around, original_program};

/// `productName` of `tauri.conf.json`, and the name of the folder on Linux. It has no space, because the hook
/// program's path is part of commands that some agents take apart at spaces.
pub const PRODUCT: &str = "KangenticPort";

/// The programs, scripts and pages that the app starts or serves.
pub const HOOK_PROGRAM: &str = "agent-hook";
pub const VIEWER_FOLDER: &str = "artifact-viewer";

/// Two builds of `onnxruntime` with one file name, so each has a folder of its own. Neither may stand beside the
/// program, where Windows would give it to whoever asks first.
pub const SPEECH_FOLDER: &str = "speech";
pub const SEARCH_FOLDER: &str = "search";

/// Microsoft's newer console. Its two files are a pair, and this version has the hashes that the test below knows.
pub const CONSOLE_FOLDER: &str = "conpty";
const CONSOLE_VERSION: &str = "1.25.260303002";

/// The program that draws the app and its Browser panes on Linux, in a folder of its own with all that Chromium needs.
pub const CHROMIUM_PROGRAM: &str = "kangentic-chromium";
/// The same on Windows, where it is a library. Chromium's own starter shuts the pages in, and takes the library that has its name.
pub const CHROMIUM_STARTED: &str = "kangentic_chromium_pane";
#[cfg(windows)]
const STARTER: &str = "kangentic_chromium_pane.exe";
#[cfg(target_os = "linux")]
const STARTER: &str = CHROMIUM_PROGRAM;
pub const CHROMIUM_FOLDER: &str = "chromium";
pub const CHROMIUM_LIBRARY: &str = "libcef.so";

/// Starts a shell on macOS (`build/spawn-helper/spawn-helper.c`).
pub const SPAWN_HELPER: &str = "spawn-helper";

/// Where the file comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// A program of the workspace, built like the app's own.
    Built(&'static str),
    /// A library of the workspace, for Windows alone.
    Library(&'static str),
    /// A file of the checkout.
    Checkout(String),
    /// A file of an npm package that `package-lock.json` names.
    Npm(String),
    /// A file that `kangentic-app package` makes, in its own folder.
    Made(String),
    /// A file of Chromium, in the folder that `CEF_PATH` names.
    Chromium(&'static str),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shipped {
    pub from: Source,
    /// Its place in the folder of `folder`, with `/` on every system.
    pub to: String,
}

fn shipped(from: Source, to: impl Into<String>) -> Shipped {
    Shipped {
        from,
        to: to.into(),
    }
}

/// What a package for this system holds. `system` and `processor` are named as in `std::env::consts`.
pub fn list(system: &str, processor: &str) -> Vec<Shipped> {
    // As Node names them, which is how the npm packages are named.
    let processor = node_processor(processor);
    let (node_system, speech_system, ending) = match system {
        "windows" => ("win32", "win", ".exe"),
        "macos" => ("darwin", "darwin", ""),
        _ => ("linux", "linux", ""),
    };
    let mut files = vec![shipped(
        Source::Built(HOOK_PROGRAM),
        format!("{HOOK_PROGRAM}{ending}"),
    )];
    // OpenCode loads its plugin as JavaScript, so these stay what the original ships.
    for plugin in ["kangentic-activity", "kangentic-activity-v2"] {
        files.push(shipped(
            Source::Checkout(format!(
                "src/main/agent/adapters/opencode/plugin/{plugin}.mjs"
            )),
            format!("plugins/opencode/{plugin}.mjs"),
        ));
    }
    for file in ["index.html", "viewer.css", "viewer.js"] {
        let place = format!("{VIEWER_FOLDER}/{file}");
        files.push(shipped(Source::Made(place.clone()), place));
    }
    let speech: &[&str] = match system {
        "windows" => &[
            "sherpa-onnx-c-api.dll",
            "onnxruntime.dll",
            "onnxruntime_providers_shared.dll",
        ],
        "macos" => &["libsherpa-onnx-c-api.dylib", "libonnxruntime.dylib"],
        _ => &["libsherpa-onnx-c-api.so", "libonnxruntime.so"],
    };
    for file in speech {
        files.push(shipped(
            Source::Npm(format!("sherpa-onnx-{speech_system}-{processor}/{file}")),
            format!("{SPEECH_FOLDER}/{file}"),
        ));
    }
    // Without `dxcompiler.dll` and `dxil.dll`: they serve WebGPU, and the port asks for DirectML or the processor.
    let search: &[&str] = match (system, processor) {
        ("windows", _) => &["onnxruntime.dll", "DirectML.dll"],
        // onnxruntime-node has none for a Mac with Intel, so the original goes without search there too.
        ("macos", "x64") => &[],
        ("macos", _) => &["libonnxruntime.1.dylib"],
        _ => &["libonnxruntime.so.1"],
    };
    for file in search {
        files.push(shipped(
            Source::Npm(format!(
                "onnxruntime-node/bin/napi-v6/{node_system}/{processor}/{file}"
            )),
            format!("{SEARCH_FOLDER}/{file}"),
        ));
    }
    if system == "windows" {
        for file in ["conpty.dll", "OpenConsole.exe"] {
            files.push(shipped(
                Source::Npm(format!(
                    "node-pty/third_party/conpty/{CONSOLE_VERSION}/win10-{processor}/{file}"
                )),
                format!("{CONSOLE_FOLDER}/{file}"),
            ));
        }
    }
    if system == "macos" {
        files.push(shipped(Source::Made(SPAWN_HELPER.to_owned()), SPAWN_HELPER));
        // The framework that `package/chromium.rs` packs does not have it.
        files.push(shipped(Source::Chromium(CREDITS), CREDITS));
    }
    if system == "linux" {
        let program = format!("{CHROMIUM_FOLDER}/{CHROMIUM_PROGRAM}");
        files.push(shipped(Source::Built(CHROMIUM_PROGRAM), program));
        for file in CHROMIUM_FILES {
            files.push(shipped(
                Source::Chromium(file),
                format!("{CHROMIUM_FOLDER}/{file}"),
            ));
        }
    }
    if system == "windows" {
        let started = format!("{CHROMIUM_FOLDER}/{CHROMIUM_STARTED}");
        files.push(shipped(
            Source::Library(CHROMIUM_STARTED),
            format!("{started}.dll"),
        ));
        files.push(shipped(
            Source::Chromium("bootstrap.exe"),
            format!("{started}.exe"),
        ));
        for file in CHROMIUM_ON_WINDOWS {
            files.push(shipped(
                Source::Chromium(file),
                format!("{CHROMIUM_FOLDER}/{file}"),
            ));
        }
    }
    // The original has both on every system.
    for icon in ["icon.ico", "icon.png"] {
        files.push(shipped(
            Source::Checkout(format!("crates/app/icons/{icon}")),
            icon,
        ));
    }
    files.push(shipped(Source::Made(NOTICES.to_owned()), NOTICES));
    files.push(shipped(Source::Checkout("LICENSE".to_owned()), "LICENSE"));
    files
}

/// What Chromium needs beside its program on Linux. macOS has it in a framework, which `package/chromium.rs` packs.
const CHROMIUM_FILES: [&str; 12] = [
    CHROMIUM_LIBRARY,
    // Root owns it, and it runs as root (`package/linux.rs`).
    "chrome-sandbox",
    "chrome_100_percent.pak",
    "chrome_200_percent.pak",
    "icudtl.dat",
    "libvk_swiftshader.so",
    "libvulkan.so.1",
    "resources.pak",
    "v8_context_snapshot.bin",
    "vk_swiftshader_icd.json",
    "locales/en-US.pak",
    CREDITS,
];

/// The same on Windows. A checkout has all but the last one (`FILES` of `scripts/port-chromium/ready.mjs`).
const CHROMIUM_ON_WINDOWS: [&str; 14] = [
    "chrome_100_percent.pak",
    "chrome_200_percent.pak",
    "chrome_elf.dll",
    "d3dcompiler_47.dll",
    "dxcompiler.dll",
    "icudtl.dat",
    "libcef.dll",
    "locales/en-US.pak",
    "resources.pak",
    "v8_context_snapshot.bin",
    "vk_swiftshader.dll",
    "vk_swiftshader_icd.json",
    "vulkan-1.dll",
    CREDITS,
];

/// The licenses of all that is in Chromium, as its project writes them.
const CREDITS: &str = "CREDITS.html";

/// The licenses of everything in the package that others wrote.
pub const NOTICES: &str = "THIRD-PARTY-NOTICES.txt";

/// The folder that holds the files of `list` for the program at `program`: its own folder on Windows and in a
/// checkout, `Contents/Resources` in an app of macOS, and `lib/KangenticPort` beside a `bin` on Linux.
pub fn folder(program: &Path, system: &str) -> PathBuf {
    let own = program.parent().unwrap_or(Path::new(""));
    let above = own.parent().unwrap_or(Path::new(""));
    match system {
        "macos" if own.ends_with("Contents/MacOS") => above.join("Resources"),
        "linux" if own.ends_with("bin") => above.join("lib").join(PRODUCT),
        _ => own.to_path_buf(),
    }
}

/// [`folder`] for the program that runs.
pub fn beside_this_program() -> io::Result<PathBuf> {
    Ok(folder(&original_program()?, env::consts::OS))
}

/// Names the folder with the browser of a checkout on Windows. `scripts/port-chromium/ready.mjs` writes it.
pub const BROWSER_POINTER: &str = "chromium-folder.txt";
/// What somebody types to have that browser.
pub const BROWSER_COMMAND: &str = "node scripts/port-chromium.mjs ready";

/// The program with Chromium: in its folder beside an installed app, and beside the program in a checkout. On Windows a
/// checkout has it where the file beside the program says.
#[cfg(not(target_os = "macos"))]
pub fn chromium_program() -> PathBuf {
    beside_this_program().map_or_else(|_| STARTER.into(), |beside| chromium_beside(&beside))
}

#[cfg(not(target_os = "macos"))]
fn chromium_beside(beside: &Path) -> PathBuf {
    let installed = beside.join(CHROMIUM_FOLDER).join(STARTER);
    if installed.is_file() {
        return installed;
    }
    #[cfg(windows)]
    if let Some(folder) = folder_in_pointer(beside) {
        return folder.join(STARTER);
    }
    beside.join(STARTER)
}

pub fn folder_in_pointer(beside: &Path) -> Option<PathBuf> {
    let folder = std::fs::read_to_string(beside.join(BROWSER_POINTER)).ok()?;
    Some(PathBuf::from(folder.trim())).filter(|folder| folder.is_absolute())
}

/// Where the libraries of `SPEECH_FOLDER` or `SEARCH_FOLDER` are: beside an installed program, and in the npm package
/// they come from in a checkout. None where this system has none of them, or the packages are not installed.
pub fn libraries(name: &str) -> io::Result<Option<PathBuf>> {
    let program = original_program()?;
    let installed = folder(&program, env::consts::OS).join(name);
    if installed.is_dir() {
        return Ok(Some(installed));
    }
    let Some(checkout) = checkout_around(&program) else {
        return Ok(None);
    };
    // A worktree can be without packages of its own, and stands inside the checkout that has them.
    let package = npm_folder(name, env::consts::OS, env::consts::ARCH);
    let found = package.and_then(|package| {
        let mut places = checkout
            .ancestors()
            .map(|above| above.join("node_modules").join(&package));
        places.find(|place| place.is_dir())
    });
    Ok(found)
}

/// The folder of the libraries inside `node_modules`.
fn npm_folder(name: &str, system: &str, processor: &str) -> Option<PathBuf> {
    let files = list(system, processor);
    let library = files
        .iter()
        .find(|file| Path::new(&file.to).starts_with(name))?;
    match &library.from {
        Source::Npm(file) => Some(Path::new(file).parent()?.to_path_buf()),
        _ => None,
    }
}

/// The name Node has for this processor, which the original asks for.
pub fn node_processor(processor: &str) -> &str {
    match processor {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_agent_common::Platform;
    use kangentic_agent_common::agent::bridge_utils::{agent_hook_program, resolve_plugin_script};
    use kangentic_agent_common::files::SystemFiles;
    use kangentic_agent_opencode::opencode::{OPENCODE_1_PLUGIN, OPENCODE_2_PLUGIN};
    use kangentic_startup::windows::icon_path;
    use sha2::{Digest, Sha256};

    const SYSTEMS: [(&str, Platform); 3] = [
        ("windows", Platform::Windows),
        ("macos", Platform::MacOs),
        ("linux", Platform::Linux),
    ];

    /// Each place as the app would open it, with the shipped files in `/app`.
    fn places(system: &str) -> Vec<String> {
        let files = list(system, "x86_64").into_iter();
        files.map(|file| format!("/app/{}", file.to)).collect()
    }

    #[test]
    fn has_what_the_app_looks_for_under_the_name_it_looks_for() {
        for (system, platform) in SYSTEMS {
            let places = places(system);
            let holds = |path: &str| places.contains(&path.replace('\\', "/"));
            let hook = agent_hook_program("/app", platform);
            assert!(holds(&hook), "{hook}");
            // No plugin is at any of these places, so it answers with the one an installed app has.
            for name in [OPENCODE_1_PLUGIN, OPENCODE_2_PLUGIN] {
                let plugin = resolve_plugin_script(
                    &SystemFiles,
                    platform,
                    "/app",
                    "/work",
                    "opencode",
                    name,
                );
                assert!(holds(&plugin), "{plugin}");
            }
            let viewer = kangentic_artifacts::server::ARTIFACT_VIEWER_FOLDER;
            assert!(holds(&format!("/app/{viewer}/index.html")));
            let icon = icon_path(platform, Some("/app"), "/work");
            assert!(holds(&icon), "{icon}");
        }
    }

    /// The crates that open these libraries keep the names to themselves, so this looks into their source.
    #[test]
    fn has_the_libraries_under_the_names_the_app_opens() {
        let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let openers = [
            (SPEECH_FOLDER, "main/transcription/src/speech/sherpa.rs"),
            (
                SEARCH_FOLDER,
                "main/retrieval/embedder/src/embedder/model.rs",
            ),
        ];
        for (folder, opener) in openers {
            let source = std::fs::read_to_string(crates.join(opener)).unwrap();
            for (system, _) in SYSTEMS {
                let files = list(system, "aarch64").into_iter().map(|file| file.to);
                let names: Vec<String> = files
                    .filter_map(|to| Some(to.strip_prefix(folder)?.strip_prefix('/')?.to_owned()))
                    .collect();
                let opened = names
                    .iter()
                    .filter(|name| source.contains(&format!("\"{name}\"")));
                assert!(
                    opened.count() > 0,
                    "{system}: {opener} opens none of {names:?}"
                );
            }
        }
    }

    /// The two files are checked when their package moves on, and nothing but this pair was tried.
    #[test]
    fn the_newer_console_is_the_pair_that_was_tried() {
        let hashes = [
            (
                "x86_64",
                "conpty.dll",
                "3319b484b80bb53d1f4d0a9eb0ea60fd0f61da69db7280ca43b84215f19245ff",
            ),
            (
                "x86_64",
                "OpenConsole.exe",
                "7f68c840226505004215c0b82d4e502c24b5bc3f4b93c4baaaa19bd679c0def8",
            ),
            (
                "aarch64",
                "conpty.dll",
                "b3a9f975c51d5b9b96d290bf784e990e3f85203b063c21614457353f566266ff",
            ),
            (
                "aarch64",
                "OpenConsole.exe",
                "7fa560be0c9b6c81db5d1b855a4a6e0f3ee5a2ea75d36eebb3ae44443b8d4866",
            ),
        ];
        let checkout = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let checkout = checkout.canonicalize().unwrap();
        for (processor, name, expected) in hashes {
            let to = format!("{CONSOLE_FOLDER}/{name}");
            let files = list("windows", processor);
            let Source::Npm(file) = &files.iter().find(|file| file.to == to).unwrap().from else {
                panic!("{to} comes from its package");
            };
            let mut places = checkout
                .ancestors()
                .map(|above| above.join("node_modules").join(file));
            let place = places.find(|place| place.is_file());
            let place = place.expect("the npm packages are not installed: run npm install");
            let found = Sha256::digest(std::fs::read(place).unwrap());
            let found: String = found.iter().map(|byte| format!("{byte:02x}")).collect();
            assert_eq!(found, expected, "{processor} {name}");
        }
    }

    /// `embedding-runtime-gaps.json` names the systems the original packs without the search library.
    #[test]
    fn goes_without_search_only_where_the_original_does() {
        let gaps = include_str!("../../../../src/shared/retrieval/embedding-runtime-gaps.json");
        let gaps: Vec<String> = serde_json::from_str(gaps).unwrap();
        for (system, node_system) in [
            ("windows", "win32"),
            ("macos", "darwin"),
            ("linux", "linux"),
        ] {
            for (processor, node_processor) in [("x86_64", "x64"), ("aarch64", "arm64")] {
                let files = list(system, processor);
                let has_search = files.iter().any(|file| file.to.starts_with(SEARCH_FOLDER));
                let target = format!("{node_system}-{node_processor}");
                assert_eq!(has_search, !gaps.contains(&target), "{target}");
            }
        }
    }

    #[test]
    fn no_library_stands_beside_the_program_and_no_two_files_share_a_place() {
        for (system, _) in SYSTEMS {
            let mut places = places(system);
            let libraries = [".dll", ".dylib", ".so", ".so.1"];
            for place in &places {
                let is_library = libraries.iter().any(|end| place.ends_with(end));
                assert!(!is_library || place.matches('/').count() == 3, "{place}");
            }
            let count = places.len();
            places.sort();
            places.dedup();
            assert_eq!(places.len(), count);
        }
    }

    #[test]
    fn a_checkout_on_windows_says_in_a_file_where_its_browser_is() {
        let beside = tempfile::tempdir().unwrap();
        assert_eq!(folder_in_pointer(beside.path()), None);
        let write = |text: &str| std::fs::write(beside.path().join(BROWSER_POINTER), text).unwrap();
        // A file that was only begun leads nowhere.
        write("");
        assert_eq!(folder_in_pointer(beside.path()), None);
        write(&format!("{}\n", beside.path().display()));
        assert_eq!(
            folder_in_pointer(beside.path()).as_deref(),
            Some(beside.path())
        );
        let script = include_str!("../../../../scripts/port-chromium/ready.mjs");
        assert!(script.contains(&format!("'{BROWSER_POINTER}'")));
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn an_installed_app_has_its_own_browser_whatever_else_lies_there() {
        let (beside, other) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let found = || chromium_beside(beside.path());
        assert_eq!(found(), beside.path().join(STARTER));
        let pointer = beside.path().join(BROWSER_POINTER);
        std::fs::write(pointer, other.path().to_str().unwrap()).unwrap();
        // Only a checkout on Windows has that file.
        let pointed = if cfg!(windows) { &other } else { &beside };
        assert_eq!(found(), pointed.path().join(STARTER));
        let own = beside.path().join(CHROMIUM_FOLDER);
        std::fs::create_dir(&own).unwrap();
        std::fs::write(own.join(STARTER), "").unwrap();
        assert_eq!(found(), own.join(STARTER));
    }

    /// `package/linux.rs` gives it its mode by this place.
    #[test]
    fn the_sandbox_of_chromium_is_in_the_folder_of_chromium_on_linux_alone() {
        let sandbox = "/app/chromium/chrome-sandbox".to_owned();
        assert!(places("linux").contains(&sandbox));
        assert!(!places("windows").contains(&sandbox));
        // It is in the framework there.
        let is_of_chromium = |place: &String| place.contains("chromium");
        assert!(!places("macos").iter().any(is_of_chromium));
    }

    #[test]
    fn every_package_has_the_licenses_of_what_is_in_chromium() {
        for (system, folder) in [
            ("windows", "chromium/"),
            ("linux", "chromium/"),
            ("macos", ""),
        ] {
            let place = format!("/app/{folder}{CREDITS}");
            assert!(places(system).contains(&place), "{system}: {place}");
        }
    }

    #[test]
    fn a_package_of_windows_has_what_a_checkout_there_starts_its_browser_with() {
        let script = include_str!("../../../../scripts/port-chromium/ready.mjs");
        let list = script.split_once("export const FILES = [").unwrap().1;
        let list = list.split_once(']').unwrap().0;
        let mut of_checkout: Vec<&str> = list.split('\'').skip(1).step_by(2).collect();
        assert!(of_checkout.contains(&"libcef.dll"), "{of_checkout:?}");
        of_checkout.push(CREDITS);
        assert_eq!(of_checkout, CHROMIUM_ON_WINDOWS);
        for of_script in ["'bootstrap.exe'", &format!("'{CHROMIUM_STARTED}'")] {
            assert!(script.contains(of_script), "{of_script}");
        }
        #[cfg(windows)]
        {
            assert_eq!(STARTER, format!("{CHROMIUM_STARTED}.exe"));
            assert_eq!(STARTER, kangentic_chromium_pane::HELPER);
        }
        let places = places("windows");
        for place in ["kangentic_chromium_pane.exe", "kangentic_chromium_pane.dll"] {
            assert!(
                places.contains(&format!("/app/chromium/{place}")),
                "{place}"
            );
        }
    }

    #[test]
    fn the_files_of_the_checkout_are_there() {
        let checkout = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        for file in list("windows", "x86_64") {
            if let Source::Checkout(path) = file.from {
                assert!(checkout.join(&path).is_file(), "{path}");
            }
        }
    }

    #[test]
    fn knows_the_folder_of_each_system() {
        let folder =
            |program: &str, system| folder(Path::new(program), system).display().to_string();
        let slashes = |path: String| path.replace('\\', "/");
        let installed = "/Users/dev/Applications/KangenticPort.app/Contents";
        assert_eq!(
            slashes(folder(&format!("{installed}/MacOS/kangentic-app"), "macos")),
            format!("{installed}/Resources")
        );
        let linux = slashes(folder("/usr/bin/kangentic-app", "linux"));
        assert_eq!(linux, "/usr/lib/KangenticPort");
        for (system, _) in SYSTEMS {
            let built = slashes(folder("/repo/target/debug/kangentic-app", system));
            assert_eq!(built, "/repo/target/debug");
        }
    }

    #[test]
    fn a_checkout_has_the_libraries_in_the_packages_they_come_from() {
        let found = |name, system, processor| {
            let folder = npm_folder(name, system, processor)?;
            Some(folder.display().to_string().replace('\\', "/"))
        };
        assert_eq!(
            found(SEARCH_FOLDER, "windows", "x86_64"),
            Some("onnxruntime-node/bin/napi-v6/win32/x64".to_owned())
        );
        assert_eq!(
            found(SPEECH_FOLDER, "linux", "aarch64"),
            Some("sherpa-onnx-linux-arm64".to_owned())
        );
        assert_eq!(found(SEARCH_FOLDER, "macos", "x86_64"), None);
    }

    /// `tauri-build` copies what these files name each time the crate is compiled, so a file that only a package
    /// needs would break every build without it.
    #[test]
    fn the_settings_name_the_product_and_none_of_the_files() {
        let settings = |text: &str| serde_json::from_str::<serde_json::Value>(text).unwrap();
        let main = settings(include_str!("../../../app/tauri.conf.json"));
        assert_eq!(main["productName"], PRODUCT);
        assert_eq!(main["identifier"], kangentic_startup::running::APP_ID);
        let systems = [
            include_str!("../../../app/tauri.macos.conf.json"),
            include_str!("../../../app/tauri.linux.conf.json"),
        ];
        for settings in systems.map(settings).iter().chain([&main]) {
            assert!(settings["bundle"]["resources"].is_null());
            assert!(settings["bundle"]["externalBin"].is_null());
        }
    }
}
