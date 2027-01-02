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
const OF_THE_APP: [(&str, RunBy); 17] = [
    ("command.rs", Window),
    ("error.rs", Window),
    ("for_specs.rs", Nobody),
    ("lib.rs", Nobody),
    ("main.rs", Window),
    ("menu_click.rs", Window),
    ("opened_later.rs", Window),
    // Every program of the app has it, and the window is the hardest of them to change.
    ("own_hypot.rs", Window),
    ("page/", Nobody),
    ("screen/", Nobody),
    ("terminal_host.rs", Core),
    ("tooling/clean/", Nobody),
    ("tooling/package/", Nobody),
    // The window runs one file of the preview, and the core two.
    ("tooling/preview/agents.rs", Preview),
    ("tooling/preview/window.rs", Window),
    ("tooling/", Preview),
    ("window/", Window),
];

/// What the window has from other crates and lives by. Of the others it takes single functions and types, which seldom change,
/// so a change there counts for the core.
const OF_THE_WINDOW: [&str; 14] = [
    // `page_logged.rs` and `start_list.rs` beside these are the core's.
    "crates/shared/app-link/src/dev",
    "crates/shared/app-link/src/messages",
    "crates/shared/app-link/src/pane_messages",
    "crates/shared/app-link/src/window_arguments",
    "crates/main/window-link/",
    // The folder of the browser, and the panes of a window that WebKit draws.
    "crates/main/browser/window-panes/src/without_windows",
    // And `windows.rs`.
    "crates/main/startup/src/windows",
    "crates/main/browser/app-window/",
    "crates/main/browser/pane/",
    "crates/main/browser/chromium/",
    "crates/main/program/",
    "crates/shared/core-link/",
    "crates/shared/run-guard/src/held_file",
    "crates/main/browser/pane-link/",
];

/// This crate. The supervisor and what starts it run it.
const OF_THE_PREVIEW: &str = "crates/port-tools/preview/";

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
    if name.starts_with(OF_THE_PREVIEW) {
        return Preview;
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

/// The page that shows an artifact. The program has it inside and serves it, so no window of the app draws it.
const SERVED: &str = "crates/renderer/artifact-page/";

/// Whether somebody who saves this file looks for it on the page. The program takes a few functions from these crates too.
pub fn shows_in_page(name: &str) -> bool {
    let is_drawn = name.starts_with("crates/renderer/") && !name.starts_with(SERVED);
    is_drawn || DRAWN_WITH.iter().any(|folder| name.starts_with(folder))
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
    use std::path::{Path, PathBuf};

    use super::*;

    fn checkout() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
    }

    /// A folder that was moved would be of nobody, and no build says so.
    #[test]
    fn the_folders_of_other_crates_are_there() {
        let checkout = checkout();
        for folder in OF_THE_WINDOW
            .iter()
            .chain(&DRAWN_WITH)
            .chain([&OF_THE_PREVIEW])
        {
            let is_there =
                checkout.join(folder).is_dir() || checkout.join(format!("{folder}.rs")).is_file();
            assert!(is_there, "{folder} is not there");
        }
        for file in [
            "crates/renderer/components/board/src/lanes/swimlane.rs",
            "crates/libraries/drag/src/lib.rs",
        ] {
            assert!(checkout.join(file).is_file(), "{file} is not there");
            assert!(shows_in_page(file), "{file}");
        }
        for file in [
            "crates/libraries/mcp-server/src/lib.rs",
            "crates/main/git/core/src/lib.rs",
            "crates/renderer/artifact-page/src/main.rs",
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
        modules_in(&checkout().join("crates/app/src"), "", &mut modules);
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
        let source = checkout().join("crates/app/src");
        let mut modules = Vec::new();
        modules_in(&source, "", &mut modules);
        // It asks this one for single functions, and all else in it is the supervisor's.
        let asked = ["tooling/preview"];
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
                let path = after.split(|letter: char| {
                    !letter.is_ascii_lowercase() && letter != '_' && letter != ':'
                });
                let names = path.take(1).flat_map(|path| path.split(':'));
                let names: Vec<_> = names.filter(|name| !name.is_empty()).collect();
                let path = names.join("/");
                if asked.iter().any(|asked| path.starts_with(asked)) {
                    continue;
                }
                let used = names[0];
                // Or `main.rs` names it for another crate.
                let elsewhere = format!("/src/{used}");
                let is_the_windows = of_module(&format!("{path}.rs")) == Some(Window)
                    || of_module(&format!("{used}.rs")) == Some(Window)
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
                "crates/main/browser/window-panes/src/without_windows.rs",
                Window,
            ),
            ("crates/app/src/tooling/preview.rs", Preview),
            ("crates/main/core/src/tests/one.rs", Nobody),
            ("crates/app/src/window/calls/system.rs", Window),
            ("crates/app/src/window/files.rs", Window),
            ("crates/app/src/tooling/preview/window.rs", Window),
            ("crates/app/src/tooling/preview/supervisor.rs", Preview),
            ("crates/port-tools/preview/src/front.rs", Preview),
            ("crates/shared/run-guard/src/held_file.rs", Window),
            ("crates/app/src/screen/app.rs", Nobody),
            ("crates/app/src/not_there_yet.rs", Window),
            ("crates/main/window-link/src/lib.rs", Window),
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
