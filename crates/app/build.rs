//! Makes sure there are screens to put in the window, and prepares Tauri's part.

use std::fs::{File, OpenOptions};
use std::path::Path;
use std::time::{Duration, SystemTime};
use std::{env, fs, io};

/// What a window without screens shows. A clean checkout has to compile before any screen is built.
const NO_SCREENS: &str = "<!doctype html><html lang=\"en\"><body style=\"font:14px sans-serif;padding:24px\">
This program was built without screens. Run <code>cargo run -p kangentic-app -- screens</code> and build it again, or
<code>node scripts/port-preview.mjs --live</code> for live updates.</body></html>
";

/// `src/tooling/live.rs` puts it among screens that have the tools for developers.
const DEVTOOLS_MARK: &str = "devtools.txt";

/// `src/tooling/live.rs` leaves the number of a small page there, which ties it to its file with names.
const PAGE_NUMBER: &str = "page-number.txt";

/// `src/tooling/package/names.rs` says here where the linker writes the functions of a program for users, and their addresses.
const LINKER_MAP: &str = "KANGENTIC_LINKER_MAP";

/// Tauri's own, and that the program knows Windows 10. Without it Windows makes no see-through window inside another one,
/// which the color over a page is that an agent drives (`window/win32/tint.rs` of `chromium-pane`). Electron's says it too.
const MANIFEST: &str = r#"<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <dependency>
    <dependentAssembly>
      <assemblyIdentity
        type="win32"
        name="Microsoft.Windows.Common-Controls"
        version="6.0.0.0"
        processorArchitecture="*"
        publicKeyToken="6595b64144ccf1df"
        language="*"
      />
    </dependentAssembly>
  </dependency>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1">
    <application>
      <supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}" />
    </application>
  </compatibility>
</assembly>
"#;

/// No system takes the very first moment for a time that was set.
const DAY: u64 = 24 * 60 * 60;

/// Windows opens a folder only when it is asked for one.
fn open_for_its_time(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_WRITE_ATTRIBUTES: u32 = 0x100;
        const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
        options.access_mode(FILE_WRITE_ATTRIBUTES);
        options.custom_flags(FILE_FLAG_BACKUP_SEMANTICS);
    }
    #[cfg(not(windows))]
    options.read(true);
    options.open(path)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("cargo::rerun-if-changed=build.rs");
    // Who draws the window: the ready-made Chromium (`own_browser`) or WebKit (`webkit`). On macOS Chromium lies in the app's
    // bundle, which only a package has.
    println!("cargo::rustc-check-cfg=cfg(own_browser, webkit)");
    let drawn_by = match env::var("CARGO_CFG_TARGET_OS").as_deref() {
        Ok("linux" | "windows") => "own_browser",
        Ok("macos") if env::var_os("CARGO_FEATURE_CHROMIUM_IN_APP").is_some() => "own_browser",
        Ok("macos") => "webkit",
        _ => "",
    };
    if !drawn_by.is_empty() {
        println!("cargo::rustc-cfg={drawn_by}");
    }
    // The page has no Tauri in it.
    if env::var("CARGO_CFG_TARGET_FAMILY").is_ok_and(|family| family == "wasm") {
        return Ok(());
    }
    println!("cargo::rerun-if-changed=screens");
    println!("cargo::rerun-if-env-changed={LINKER_MAP}");
    if let Ok(map) = env::var(LINKER_MAP) {
        println!("cargo::rustc-link-arg-bins=/MAP:{map}");
    }
    let folder = env::var("CARGO_MANIFEST_DIR").map_err(io::Error::other)?;
    let page = Path::new(&folder).join("screens").join("index.html");
    if !page.exists() {
        if let Some(screens) = page.parent() {
            fs::create_dir_all(screens)?;
        }
        fs::write(&page, NO_SCREENS)?;
        // Cargo takes what is newer than this script's start for a change, and compiled the whole app a second time.
        for made in [Some(&*page), page.parent()].into_iter().flatten() {
            open_for_its_time(made)?
                .set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(DAY))?;
        }
    }
    if let Ok(number) = fs::read_to_string(page.with_file_name(PAGE_NUMBER)) {
        println!("cargo::rustc-env=KANGENTIC_PAGE_NUMBER={}", number.trim());
    }
    let of_page = Path::new(&folder)
        .join("screens")
        .join(DEVTOOLS_MARK)
        .exists();
    let of_program = env::var_os("CARGO_FEATURE_DEVTOOLS").is_some();
    if of_page && !of_program && env::var("PROFILE").is_ok_and(|profile| profile == "release") {
        return Err("the screens have the tools for developers, and this program has not. Build them again: cargo run -p kangentic-app -- screens".into());
    }
    if of_page != of_program {
        println!(
            "cargo::warning=only one of the screens and the program has the tools for developers"
        );
    }
    // Named here, a command needs a permission, and only the app's own page gets one (`src/window.rs`).
    let commands = tauri_build::AppManifest::new().commands(&[
        "core_request",
        "core_follow",
        "core_unfollow",
        "terminal_join",
        "terminal_drawn",
        "terminal_type",
        "terminal_leave",
        "window_close",
        "window_drag",
        "file_path",
        "clipboard_read",
        "clipboard_write",
        "font_families",
        "pane_place",
        "system_menu",
        "window_left",
        "page_panicked",
    ]);
    // Without a pattern Tauri has Cargo watch this folder. There is none, and Cargo takes what is missing for changed: every
    // command compiled the whole app again. The same for the permissions, which Tauri writes itself while this script runs: they
    // are newer than its start, so the second command in a new checkout compiled the app again.
    let attributes = tauri_build::Attributes::new()
        .app_manifest(commands.permissions_path_pattern("./permissions/**/*"))
        .windows_attributes(tauri_build::WindowsAttributes::new().app_manifest(MANIFEST))
        .capabilities_path_pattern("./capabilities/**/*");
    tauri_build::try_build(attributes)?;
    Ok(())
}
