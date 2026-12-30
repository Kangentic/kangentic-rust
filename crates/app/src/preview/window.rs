//! The window of a preview, as far as it differs from the app's.

use std::io::BufRead;
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};
use std::{fs, thread};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use kangentic_config::platform::{MinimizableWindow, show_minimized_inactive};
use kangentic_shared_domain::missing_file::is_not_found;
use serde::Deserialize;

use crate::place::project_of;
use crate::shell::{WebviewWindow, WindowEvent};
use crate::window_calls::show_without_focus;

/// The word that opens it, for the supervisor only.
pub const WINDOW: &str = "preview-window";
/// What the supervisor writes to close it.
pub const QUIT: &str = "quit";
/// What it writes when there is a newer program to start the core from.
pub const NEW_CORE: &str = "core";

/// What it writes when the app has to start again, as if a person asked for it.
pub const RESTART: &str = "restart";
/// What it writes while the page is of an earlier build, and once it is not any more.
pub const EARLIER_PAGE: &str = "earlier-page";
pub const NEWEST_PAGE: &str = "newest-page";

/// The exit code of a window that did not open, because the app has one that nobody here started. The core is that one's.
pub const OPEN_ELSEWHERE: u8 = 75;

/// Tells the page that its data goes with it.
pub const EPHEMERAL_ARGUMENT: &str = "--kangentic-ephemeral";

/// Tells the page the name of the task, which its title bar shows.
const TASK_TITLE_PREFIX: &str = "--kangentic-preview-task-title=";

/// Where `/preview` writes which task the worktree is of. The app that has the task is another one, and its data is never
/// opened for this. The name does not begin with `preview-`, as the files of one running preview do (`files.rs`).
const TASK_FILE: [&str; 2] = [".kangentic", "task-of-preview.json"];

/// What the title says behind the name.
const OF_EARLIER_PAGE: &str = "earlier page, the new one is being built";

/// What stands in the file. Either can be missing.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct TaskOfWorktree {
    number: Option<u64>,
    title: Option<String>,
}

/// The task that a window names. Only a preview does: the app that somebody works in keeps its name.
pub fn task_of_window(checkout: Option<&Path>, is_preview: bool) -> Option<String> {
    checkout.filter(|_| is_preview).and_then(name_of_task)
}

/// The task that this worktree is of, as `#<number> - <title>`. With less in the file, or none, it is the number or the name of the
/// folder. `None` for a checkout that is no worktree. A file that cannot be read costs the title, and never the window.
fn name_of_task(checkout: &Path) -> Option<String> {
    let [folder, name] = TASK_FILE;
    let file = checkout.join(folder).join(name);
    let said = match fs::read_to_string(&file) {
        Ok(text) => serde_json::from_str(&text).map_err(|error| error.to_string()),
        Err(error) if is_not_found(&error) => Ok(TaskOfWorktree::default()),
        Err(error) => Err(error.to_string()),
    };
    let task = said.unwrap_or_else(|error| {
        eprintln!("kangentic-app: {name} does not say which task this is: {error}");
        TaskOfWorktree::default()
    });
    words_for(checkout, task)
}

fn words_for(checkout: &Path, task: TaskOfWorktree) -> Option<String> {
    project_of(checkout)?;
    let folder = checkout.file_name()?.to_string_lossy();
    let own_number = folder.parse::<u64>().ok();
    // The file of a task whose worktree was here before.
    let is_of_another = own_number.is_some() && task.number.is_some() && task.number != own_number;
    let task = if is_of_another {
        TaskOfWorktree::default()
    } else {
        task
    };
    let title = task.title.as_deref().map(str::trim);
    let title = title.filter(|title| !title.is_empty());
    Some(match (task.number.or(own_number), title) {
        (Some(number), Some(title)) => format!("#{number} - {title}"),
        (Some(number), None) => format!("#{number}"),
        (None, Some(title)) => title.to_owned(),
        (None, None) => folder.into_owned(),
    })
}

/// The name of the task for the page. It is base64, so nothing in a title counts as more than a letter on the way.
pub fn task_title_argument(name: &str) -> String {
    format!("{TASK_TITLE_PREFIX}{}", STANDARD.encode(name))
}

/// The title that a word of the supervisor asks for, and `None` for a word that is about something else.
fn title_after(word: &str, name: &str) -> Option<String> {
    match word {
        EARLIER_PAGE => Some(format!("{name} ({OF_EARLIER_PAGE})")),
        NEWEST_PAGE => Some(name.to_owned()),
        _ => None,
    }
}

/// What the supervisor can ask of the core.
pub struct OfTheCore {
    pub renew: Box<dyn Fn() + Send>,
    pub restart: Box<dyn Fn() + Send>,
}

/// Takes a new core when the supervisor says so. Closes the window when it says that, or is gone. It closes as if a person
/// did it, so the page has its last word. `name` is the title that the window opened with.
pub fn hear_the_supervisor(window: &WebviewWindow, name: String, core: OfTheCore) {
    let window = window.clone();
    thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            let Ok(line) = line else { break };
            match line.trim() {
                QUIT => break,
                NEW_CORE => (core.renew)(),
                RESTART => (core.restart)(),
                word => {
                    let named = title_after(word, &name).map(|title| window.set_title(&title));
                    if let Some(Err(error)) = named {
                        eprintln!("kangentic-app: the window keeps its title: {error}");
                    }
                }
            }
        }
        if let Err(error) = window.close() {
            eprintln!("kangentic-app: the window does not close: {error}");
        }
    });
}

/// Opens it in the taskbar, and the program in front keeps the keyboard.
pub fn show_minimized(window: &WebviewWindow) {
    show_minimized_inactive(&Arc::new(Hidden(window.clone())));
}

struct Hidden(WebviewWindow);

impl MinimizableWindow for Hidden {
    fn is_destroyed(&self) -> bool {
        false
    }

    #[cfg(windows)]
    fn native_handle(&self) -> Option<isize> {
        self.0.hwnd().ok().map(|handle| handle.0 as isize)
    }

    #[cfg(not(windows))]
    fn native_handle(&self) -> Option<isize> {
        None
    }

    /// For a system that cannot do it in one step. The library's own `show` could give it the keyboard.
    fn minimize(&self) {
        if let Err(error) = show_without_focus(&self.0, false, true) {
            eprintln!("kangentic-app: the window was not shown: {error}");
        }
    }

    /// After it was restored. The library's own `show` would give it the keyboard whoever restored it.
    fn show_inactive(&self) {
        if let Err(error) = show_without_focus(&self.0, false, false) {
            eprintln!("kangentic-app: the window was not shown: {error}");
        }
    }

    fn once_restored(&self, work: Box<dyn FnOnce() + Send>) {
        // The work holds the window weakly, and this keeps it.
        let (window, work) = (self.0.clone(), Mutex::new(Some(work)));
        self.0.on_window_event(move |event| {
            let changed = matches!(event, WindowEvent::Resized(_) | WindowEvent::Focused(true));
            if !changed || window.is_minimized().unwrap_or(true) {
                return;
            }
            let work = work.lock().unwrap_or_else(PoisonError::into_inner).take();
            if let Some(work) = work {
                work();
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use kangentic_artifact_viewer::bridge::window_start::WindowStart;

    use super::*;
    use crate::dev::IS_DEV;

    /// Without the tools for developers no page is one, and the launcher opens none.
    #[test]
    fn the_page_knows_that_it_is_a_preview() {
        let is_preview = WindowStart::read_in(&[EPHEMERAL_ARGUMENT], IS_DEV).is_ephemeral_preview;
        assert_eq!(is_preview, IS_DEV);
        assert!(!WindowStart::read_in::<&str>(&[], IS_DEV).is_ephemeral_preview);
    }

    /// The words for a worktree with this folder name, when the file says this. An empty text stands for no file.
    fn words(folder: &str, file: &str) -> Option<String> {
        let project = tempfile::tempdir().unwrap();
        let worktree = project.path().join(".kangentic").join("worktrees");
        words_in(&worktree.join(folder), file)
    }

    fn words_in(checkout: &Path, file: &str) -> Option<String> {
        let [folder, name] = TASK_FILE;
        fs::create_dir_all(checkout.join(folder)).unwrap();
        if !file.is_empty() {
            fs::write(checkout.join(folder).join(name), file).unwrap();
        }
        name_of_task(checkout)
    }

    #[test]
    fn a_preview_is_named_after_the_task_of_its_worktree() {
        let whole = r#"{"number":145,"title":"Drag cards faster"}"#;
        for (folder, file, expected) in [
            ("145", whole, "#145 - Drag cards faster"),
            ("145", "", "#145"),
            ("145", r#"{"number":145}"#, "#145"),
            ("145", r#"{"number":145,"title":"  "}"#, "#145"),
            (
                "145",
                r#"{"title":"Drag cards faster"}"#,
                "#145 - Drag cards faster",
            ),
            // The task that had this folder before.
            ("7", whole, "#7"),
            // It carries no number, so only the file can say one.
            ("spare_1a2b", whole, "#145 - Drag cards faster"),
            (
                "spare_1a2b",
                r#"{"title":"Drag cards faster"}"#,
                "Drag cards faster",
            ),
            ("spare_1a2b", "", "spare_1a2b"),
            ("145", "{ not json", "#145"),
            ("145", r#"{"number":"145"}"#, "#145"),
        ] {
            let found = words(folder, file);
            assert_eq!(found.as_deref(), Some(expected), "{folder}: {file}");
        }

        // UTF-16, as some shells write a file. It cannot even be read as text.
        let project = tempfile::tempdir().unwrap();
        let worktree = project.path().join(".kangentic").join("worktrees");
        let worktree = worktree.join("145");
        let [folder, name] = TASK_FILE;
        fs::create_dir_all(worktree.join(folder)).unwrap();
        fs::write(worktree.join(folder).join(name), [0xff, 0xfe, b'{', 0]).unwrap();
        assert_eq!(name_of_task(&worktree).as_deref(), Some("#145"));
    }

    #[test]
    fn the_main_checkout_has_no_task() {
        let checkout = tempfile::tempdir().unwrap();
        let file = r#"{"number":145,"title":"Drag cards faster"}"#;
        assert_eq!(words_in(checkout.path(), file), None);
    }

    #[test]
    fn a_title_reaches_the_page_letter_by_letter() {
        let title = r#"Größe "x" & 'y' for $HOME, `ls` %PATH% \ 日本"#;
        let file = serde_json::json!({ "number": 145, "title": title }).to_string();
        let name = words("145", &file).unwrap();
        assert_eq!(name, format!("#145 - {title}"));
        let start = WindowStart::read_in(&[task_title_argument(&name)], IS_DEV);
        assert_eq!(start.preview_task_title, IS_DEV.then_some(name));
    }

    #[test]
    fn only_a_preview_is_named_after_a_task() {
        let project = tempfile::tempdir().unwrap();
        let worktree = project
            .path()
            .join(".kangentic")
            .join("worktrees")
            .join("145");
        assert_eq!(
            task_of_window(Some(&worktree), true).as_deref(),
            Some("#145")
        );
        assert_eq!(task_of_window(Some(&worktree), false), None);
        assert_eq!(task_of_window(None, true), None);
    }

    #[test]
    fn an_earlier_page_is_said_behind_the_name() {
        let name = "#145 - Drag cards faster";
        let earlier = "#145 - Drag cards faster (earlier page, the new one is being built)";
        assert_eq!(title_after(EARLIER_PAGE, name).as_deref(), Some(earlier));
        assert_eq!(title_after(NEWEST_PAGE, name).as_deref(), Some(name));
        assert_eq!(title_after("a later word", name), None);
    }
}
