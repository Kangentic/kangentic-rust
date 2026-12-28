//! The menus of the system that a right click opens (`native-context-menu.ts`, `text-context-menu.ts`), and the menu of
//! the app itself.

use std::sync::{Arc, Mutex};

use kangentic_agent_common::Platform;
use kangentic_devtools::server::app::{NativeMenu, NativeMenuKind};
use kangentic_i18n::t;
use kangentic_shared_types::Number;

use crate::lock;

/// A menu in the bar at the top of the screen, with the entries the system gives it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApplicationSubmenu {
    App,
    /// It makes Cmd+C, Cmd+V and Cmd+A work in a page.
    Edit,
    Window,
}

/// What `Menu.setApplicationMenu` of `index.ts` is given. Only macOS has a menu: the app draws its own title bar.
#[must_use]
pub fn application_menu(platform: Platform) -> Option<[ApplicationSubmenu; 3]> {
    use ApplicationSubmenu::{App, Edit, Window};
    (platform == Platform::MacOs).then_some([App, Edit, Window])
}

/// A menu the window library built.
pub trait OpenMenu: Send + Sync {
    /// Shows it at the mouse. `closed` runs when it is gone, whether the user picked something or not.
    fn popup(&self, closed: Box<dyn FnOnce() + Send>);

    fn close_popup(&self);
}

struct Shown {
    menu: Arc<dyn OpenMenu>,
    record: NativeMenu,
}

/// The one menu that is open. The page cannot see such a menu, so the inspection server asks here.
#[derive(Default)]
pub struct NativeMenus(Mutex<Option<Arc<Shown>>>);

impl NativeMenus {
    /// `showNativeContextMenu(menu, kind)`. `labels` are those of its entries, without the lines between them.
    /// `opened_at` is now, in milliseconds.
    pub fn show(
        self: &Arc<Self>,
        menu: Arc<dyn OpenMenu>,
        kind: NativeMenuKind,
        labels: Vec<String>,
        opened_at: i64,
    ) {
        let shown = Arc::new(Shown {
            menu: menu.clone(),
            record: NativeMenu {
                kind,
                labels,
                opened_at,
            },
        });
        *lock(&self.0) = Some(shown.clone());
        let menus = self.clone();
        menu.popup(Box::new(move || {
            let mut open = lock(&menus.0);
            // Another menu may have opened since.
            if open.as_ref().is_some_and(|open| Arc::ptr_eq(open, &shown)) {
                *open = None;
            }
        }));
    }

    /// `currentNativeContextMenu()`
    #[must_use]
    pub fn current(&self) -> Option<NativeMenu> {
        lock(&self.0).as_ref().map(|open| open.record.clone())
    }

    /// `closeNativeContextMenu()`. False when none was open.
    pub fn close(&self) -> bool {
        let open = lock(&self.0).take();
        // The menu tells that it closed from inside this call, so the lock is free by now.
        open.inspect(|open| open.menu.close_popup()).is_some()
    }
}

/// The page the click was in.
pub trait TextMenuPage {
    /// Runs a script in the page, and waits for nothing.
    fn run_script(&self, script: &str);

    /// Pastes as Ctrl+V does.
    fn paste(&self);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextMenuAction {
    Copy,
    Paste,
    SelectAll,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TextMenuEntry {
    Item {
        action: TextMenuAction,
        label: String,
        /// As the window library writes it.
        accelerator: &'static str,
        is_enabled: bool,
    },
    Separator,
}

/// The menu of `showTextContextMenu(webContents, params)`, which the app shows as [`NativeMenuKind::Edit`].
///
/// Copy is always enabled: the browser engine does not see what is selected in a terminal, which draws its own text.
#[must_use]
pub fn text_menu(can_paste: bool) -> [TextMenuEntry; 4] {
    let item = |action, label, accelerator, is_enabled| TextMenuEntry::Item {
        action,
        label,
        accelerator,
        is_enabled,
    };
    [
        item(
            TextMenuAction::Copy,
            t!("Copy", context: "Action"),
            "CmdOrCtrl+C",
            true,
        ),
        item(TextMenuAction::Paste, t!("Paste"), "CmdOrCtrl+V", can_paste),
        TextMenuEntry::Separator,
        item(
            TextMenuAction::SelectAll,
            t!("Select All"),
            "CmdOrCtrl+A",
            true,
        ),
    ]
}

impl TextMenuAction {
    /// What a click on the entry does. `x` and `y` are where the menu was opened, in the page. A terminal and the
    /// comparison of two files select and copy on their own, so the page hears of it as an event.
    pub fn run(self, page: &dyn TextMenuPage, x: Number, y: Number) {
        let (terminal, diff, command) = match self {
            Self::Copy => ("terminal-copy", Some("diff-copy"), Some("copy")),
            Self::Paste => ("terminal-paste", None, None),
            Self::SelectAll => (
                "terminal-select-all",
                Some("diff-select-all"),
                Some("selectAll"),
            ),
        };
        let tell = |event: &str| {
            format!(
                "window.dispatchEvent(new CustomEvent('{event}', {{ detail: {{ x: {x}, y: {y} }} }}));"
            )
        };
        let diff = diff.map_or_else(String::new, |event| {
            format!(
                " else if (el && el.closest('.monaco-diff-editor')) {{ {} }}",
                tell(event)
            )
        });
        let command = command.map_or_else(String::new, |command| {
            format!(" else {{ document.execCommand('{command}'); }}")
        });
        page.run_script(&format!(
            "(function() {{ var el = document.elementFromPoint({x}, {y}); \
             if (el && el.closest('.xterm')) {{ {} }}{diff}{command} }})()",
            tell(terminal)
        ));
        if self == Self::Paste {
            page.paste();
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageMenuAction {
    /// The picture at `srcURL`. One that cannot be read is not copied, and nobody hears of it.
    CopyImage,
    Copy,
    SelectAll,
}

impl ImageMenuAction {
    /// The script that does it in the page. The picture is copied by the app.
    #[must_use]
    pub const fn script(self) -> Option<&'static str> {
        match self {
            Self::CopyImage => None,
            Self::Copy => Some("document.execCommand('copy')"),
            Self::SelectAll => Some("document.execCommand('selectAll')"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImageMenuEntry {
    Item {
        action: ImageMenuAction,
        label: String,
        /// As the window library writes it.
        accelerator: Option<&'static str>,
    },
    Separator,
}

/// The menu over a picture in the main window, which the app shows as [`NativeMenuKind::Image`]. All of it is enabled.
#[must_use]
pub fn image_menu() -> [ImageMenuEntry; 4] {
    let item = |action, label, accelerator| ImageMenuEntry::Item {
        action,
        label,
        accelerator,
    };
    [
        item(ImageMenuAction::CopyImage, t!("Copy Image"), None),
        item(
            ImageMenuAction::Copy,
            t!("Copy", context: "Action"),
            Some("CmdOrCtrl+C"),
        ),
        ImageMenuEntry::Separator,
        item(
            ImageMenuAction::SelectAll,
            t!("Select All"),
            Some("CmdOrCtrl+A"),
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::load;
    use serde_json::{Value, json};
    use std::cell::RefCell;

    #[derive(Default)]
    struct Page(RefCell<Vec<String>>);

    impl TextMenuPage for Page {
        fn run_script(&self, script: &str) {
            self.0.borrow_mut().push(script.to_owned());
        }

        fn paste(&self) {
            self.0.borrow_mut().push("paste".to_owned());
        }
    }

    #[test]
    fn offers_and_does_what_the_original_does() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "text-menu") {
            let page = Page::default();
            let menu: Vec<Value> = text_menu(case.argument(2))
                .iter()
                .map(|entry| match entry {
                    TextMenuEntry::Separator => json!("separator"),
                    TextMenuEntry::Item {
                        action,
                        label,
                        accelerator,
                        is_enabled,
                    } => {
                        action.run(&page, case.argument(0), case.argument(1));
                        json!([label, accelerator, is_enabled])
                    }
                })
                .collect();
            case.assert_returns(&json!({ "menu": menu, "done": page.0.into_inner() }));
        }
    }

    type Closed = Box<dyn FnOnce() + Send>;

    #[derive(Default)]
    struct FakeMenu {
        closed: Mutex<Option<Closed>>,
        closes: Mutex<usize>,
    }

    impl OpenMenu for FakeMenu {
        fn popup(&self, closed: Closed) {
            *self.closed.lock().unwrap() = Some(closed);
        }

        fn close_popup(&self) {
            *self.closes.lock().unwrap() += 1;
            self.user_closes();
        }
    }

    impl FakeMenu {
        fn user_closes(&self) {
            let closed = self.closed.lock().unwrap().take();
            closed.unwrap()();
        }
    }

    #[test]
    fn only_macos_has_a_menu_of_the_app() {
        use ApplicationSubmenu::{App, Edit, Window};
        assert_eq!(application_menu(Platform::MacOs), Some([App, Edit, Window]));
        assert_eq!(application_menu(Platform::Windows), None);
        assert_eq!(application_menu(Platform::Linux), None);
    }

    /// The words and scripts of `createWindow` in `index.ts`.
    #[test]
    fn a_picture_has_its_own_menu() {
        let entries: Vec<Value> = image_menu()
            .into_iter()
            .map(|entry| match entry {
                ImageMenuEntry::Separator => json!("separator"),
                ImageMenuEntry::Item {
                    action,
                    label,
                    accelerator,
                } => json!([label, accelerator, action.script()]),
            })
            .collect();
        assert_eq!(
            entries,
            [
                json!(["Copy Image", null, null]),
                json!(["Copy", "CmdOrCtrl+C", "document.execCommand('copy')"]),
                json!("separator"),
                json!([
                    "Select All",
                    "CmdOrCtrl+A",
                    "document.execCommand('selectAll')"
                ]),
            ]
        );
    }

    #[test]
    fn knows_the_menu_that_is_open() {
        let menus = Arc::new(NativeMenus::default());
        assert!(menus.current().is_none());
        assert!(!menus.close());

        let (first, second) = (Arc::new(FakeMenu::default()), Arc::new(FakeMenu::default()));
        menus.show(
            first.clone(),
            NativeMenuKind::Image,
            vec!["Save".to_owned()],
            5,
        );
        menus.show(
            second.clone(),
            NativeMenuKind::Edit,
            vec!["Copy".to_owned()],
            9,
        );
        // The first one closes late, and the second stays known.
        first.user_closes();
        let open = menus.current().unwrap();
        assert_eq!((open.labels, open.opened_at), (vec!["Copy".to_owned()], 9));

        assert!(menus.close());
        assert_eq!(*second.closes.lock().unwrap(), 1);
        assert!(menus.current().is_none());

        menus.show(first.clone(), NativeMenuKind::Image, Vec::new(), 11);
        first.user_closes();
        assert!(menus.current().is_none());
        assert_eq!(*first.closes.lock().unwrap(), 0);
    }
}
