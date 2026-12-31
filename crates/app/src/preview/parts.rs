//! Which of the programs of a preview runs a file. One program is all of them, so no list of the compiler tells them apart.
//!
//! A new core takes the place of the old one behind the open window. The window itself goes on with the code it was opened
//! with, until the app restarts. So does the supervisor, until the next preview. A file that two of them run counts for the one
//! that is harder to change.

/// Who has to start again before a change of a file is there. The page is not in it: what it runs, the compiler has listed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum RunBy {
    /// No program of a preview, or only the page.
    Nobody,
    Core,
    Window,
    /// It opens the preview and holds it together.
    Preview,
}

use RunBy::{Core, Nobody, Preview, Window};

/// The modules of `crates/app/src`. One with a `/` after it is `name.rs` and all in its folder. What it does not name fails the
/// test below.
const OF_THE_APP: [(&str, RunBy); 50] = [
    ("bridge.rs", Window),
    ("clean/", Nobody),
    ("command.rs", Window),
    ("compiler.rs", Preview),
    ("compiler/", Preview),
    ("displays.rs", Window),
    ("error.rs", Window),
    ("first_board.rs", Nobody),
    ("first_link.rs", Nobody),
    ("first_look.rs", Window),
    ("for_specs.rs", Nobody),
    ("held_file.rs", Window),
    ("last_word.rs", Window),
    ("left_out.rs", Preview),
    ("lib.rs", Nobody),
    ("live/", Preview),
    ("mac_app.rs", Window),
    ("main.rs", Window),
    ("menu_click.rs", Window),
    ("nothing_to_see.rs", Nobody),
    ("only_window.rs", Window),
    ("opened_later.rs", Window),
    ("own_browser.rs", Window),
    ("package.rs", Nobody),
    ("package/", Nobody),
    ("page_linker.rs", Preview),
    ("page_log.rs", Nobody),
    ("page_recovery.rs", Window),
    ("page_step.rs", Preview),
    ("page_step/", Preview),
    ("pages.rs", Window),
    // The window runs one file of the preview, and the core two.
    ("preview/agents.rs", Preview),
    ("preview/window.rs", Window),
    ("preview/", Preview),
    // It opens an installed app again.
    ("relauncher.rs", Nobody),
    ("root.rs", Nobody),
    ("screen/", Nobody),
    ("shell.rs", Window),
    ("taskbar.rs", Window),
    ("terminal_host.rs", Core),
    ("unpacked.rs", Window),
    ("webkit/", Window),
    ("window.rs", Window),
    ("window/", Window),
    ("window_calls.rs", Window),
    ("window_calls/", Window),
    ("window_crashes.rs", Window),
    ("window_files.rs", Window),
    ("window_menu.rs", Window),
    // `window_closes.rs` and `window_panes.rs`.
    ("window_", Window),
];

/// What the window has from other crates and lives by. Of the others it takes single functions and types, which seldom change,
/// so a change there counts for the core.
const OF_THE_WINDOW: [&str; 13] = [
    // `page_logged.rs` and `start_list.rs` beside these are the core's.
    "crates/shared/app-link/src/dev",
    "crates/shared/app-link/src/messages",
    "crates/shared/app-link/src/pane_messages",
    "crates/shared/app-link/src/window_arguments",
    "crates/shared/app-link/src/window_messages",
    // The folder of the browser, and the panes of a window that WebKit draws.
    "crates/main/core/src/browser/panes/without_windows",
    // And `windows.rs`.
    "crates/main/startup/src/windows",
    "crates/main/browser/app-window/",
    "crates/main/browser/pane/",
    "crates/main/browser/chromium/",
    "crates/main/program/",
    "crates/shared/core-link/",
    "crates/main/browser/pane-link/",
];

/// `name` is the path in the checkout, with `/`.
pub fn run_by(name: &str) -> RunBy {
    let is_test =
        name.contains("/tests/") || name.ends_with("tests.rs") || name.contains("/examples/");
    if is_test {
        return Nobody;
    }
    if let Some(module) = name.strip_prefix("crates/app/src/") {
        return of_module(module).unwrap_or(Window);
    }
    if OF_THE_WINDOW.iter().any(|folder| name.starts_with(folder)) {
        return Window;
    }
    Core
}

/// The libraries that draw, or say to a screen what to draw.
const DRAWN_WITH: [&str; 9] = [
    "crates/libraries/charts/",
    "crates/libraries/color-picker/",
    "crates/libraries/diff-editor/",
    "crates/libraries/drag/",
    "crates/libraries/flow-canvas/",
    "crates/libraries/graph-view/",
    "crates/libraries/markdown/",
    "crates/libraries/page/",
    "crates/libraries/virtual-list/",
];

/// Whether somebody who saves this file looks for it on the page. The program takes a few functions from these crates too.
pub fn shows_in_page(name: &str) -> bool {
    name.starts_with("crates/renderer/") || DRAWN_WITH.iter().any(|folder| name.starts_with(folder))
}

fn of_module(module: &str) -> Option<RunBy> {
    let is_in = |name: &str| match name.strip_suffix('/') {
        Some(folder) => {
            let rest = module.strip_prefix(folder);
            rest.is_some_and(|rest| rest == ".rs" || rest.starts_with('/'))
        }
        None => module == name || (!name.ends_with(".rs") && module.starts_with(name)),
    };
    let found = OF_THE_APP.iter().find(|(name, _)| is_in(name));
    found.map(|(_, by)| *by)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use super::*;

    /// A folder that was moved would be of nobody, and no build says so.
    #[test]
    fn the_folders_of_other_crates_are_there() {
        let checkout = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        for folder in OF_THE_WINDOW.iter().chain(&DRAWN_WITH) {
            let is_there =
                checkout.join(folder).is_dir() || checkout.join(format!("{folder}.rs")).is_file();
            assert!(is_there, "{folder} is not there");
        }
        for file in [
            "crates/renderer/components/board/src/swimlane.rs",
            "crates/libraries/drag/src/lib.rs",
        ] {
            assert!(checkout.join(file).is_file(), "{file} is not there");
            assert!(shows_in_page(file), "{file}");
        }
        for file in [
            "crates/libraries/mcp-server/src/lib.rs",
            "crates/main/git/core/src/lib.rs",
        ] {
            assert!(checkout.join(file).is_file(), "{file} is not there");
            assert!(!shows_in_page(file), "{file}");
        }
        let libraries = fs::read_dir(checkout.join("crates/libraries")).unwrap();
        for library in libraries.flatten() {
            let manifest =
                fs::read_to_string(library.path().join("Cargo.toml")).unwrap_or_default();
            let name = format!(
                "crates/libraries/{}/",
                library.file_name().to_string_lossy()
            );
            let draws = manifest.lines().any(|line| line.starts_with("dioxus"));
            assert!(
                !draws || shows_in_page(&name),
                "{name} draws and is not listed"
            );
        }
    }

    fn modules_in(folder: &Path, inside: &str, found: &mut Vec<String>) {
        for entry in fs::read_dir(folder).unwrap().flatten() {
            let name = format!("{inside}{}", entry.file_name().to_string_lossy());
            if entry.path().is_dir() {
                modules_in(&entry.path(), &format!("{name}/"), found);
            } else if name.ends_with(".rs") {
                found.push(name);
            }
        }
    }

    /// A module that nobody has sorted would leave the window with old code, and nobody would hear of it.
    #[test]
    fn every_module_of_the_app_is_sorted_and_every_name_is_a_module() {
        let mut modules = Vec::new();
        modules_in(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
            "",
            &mut modules,
        );
        for module in &modules {
            assert!(
                of_module(module).is_some(),
                "say in `OF_THE_APP` who runs {module}"
            );
        }
        for (name, _) in OF_THE_APP {
            assert!(
                modules.iter().any(|module| module.starts_with(name)),
                "{name} is gone"
            );
        }
    }

    /// The window says `crate::<module>` for what it runs.
    #[test]
    fn what_a_file_of_the_window_uses_is_the_windows_too() {
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut modules = Vec::new();
        modules_in(&source, "", &mut modules);
        // It asks this one for single functions, and all else in it is the supervisor's.
        let asked = ["preview"];
        for module in modules
            .iter()
            .filter(|module| of_module(module) == Some(Window))
        {
            // It names every command.
            if module == "main.rs" || module == "command.rs" {
                continue;
            }
            let text = fs::read_to_string(source.join(module)).unwrap();
            let own = text.split("#[cfg(test)]\nmod tests").next().unwrap();
            let code = own.lines().filter(|line| !line.trim().starts_with("//"));
            for after in code.flat_map(|line| line.split("crate::").skip(1)) {
                let used = after
                    .split(|letter: char| !letter.is_ascii_lowercase() && letter != '_')
                    .next()
                    .unwrap();
                if asked.contains(&used) {
                    continue;
                }
                // Or `main.rs` names it for another crate.
                let elsewhere = format!("/src/{used}");
                let is_the_windows = of_module(&format!("{used}.rs")) == Some(Window)
                    || OF_THE_WINDOW.iter().any(|name| {
                        name.ends_with(&elsewhere)
                            || source
                                .join("../../..")
                                .join(name)
                                .join(format!("src/{used}.rs"))
                                .is_file()
                    });
                assert!(is_the_windows, "{module} uses {used}");
            }
        }
    }

    #[test]
    fn a_file_counts_for_the_one_that_is_harder_to_change() {
        for (name, by) in [
            ("crates/main/core/src/startup/quit.rs", Core),
            ("crates/main/core/src/lib.rs", Core),
            (
                "crates/main/core/src/browser/panes/without_windows.rs",
                Window,
            ),
            ("crates/app/src/preview.rs", Preview),
            ("crates/main/core/src/tests/one.rs", Nobody),
            ("crates/app/src/window_calls/system.rs", Window),
            ("crates/app/src/window_files.rs", Window),
            ("crates/app/src/preview/window.rs", Window),
            ("crates/app/src/preview/supervisor.rs", Preview),
            ("crates/app/src/screen/app.rs", Nobody),
            ("crates/app/src/not_there_yet.rs", Window),
            ("crates/shared/app-link/src/window_messages.rs", Window),
            ("crates/shared/app-link/src/start_list.rs", Core),
            ("crates/main/program/src/place.rs", Window),
            ("crates/main/browser/pane-link/src/server.rs", Window),
            ("crates/main/startup/src/windows.rs", Window),
            ("crates/main/startup/src/windows/menu.rs", Window),
            ("crates/main/startup/src/quit.rs", Core),
            ("crates/main/git/core/src/lib.rs", Core),
        ] {
            assert_eq!(run_by(name), by, "{name}");
        }
    }
}
