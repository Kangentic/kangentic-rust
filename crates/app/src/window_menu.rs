//! The system's own menu on a right click: Copy, Paste and Select All, and another one over a picture. The page tells of
//! the click when nothing in it took it (`screen/system_menu.rs`).

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use kangentic_app_core::windows::{
    ImageMenuAction, ImageMenuEntry, TextMenuAction, TextMenuEntry, TextMenuPage, image_menu, text_menu,
};
use kangentic_i18n::{Locale, set_language};
use kangentic_shared_types::Number;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::{AppHandle, Manager as _, WebviewWindow};

use crate::menu_click::MenuClick;
use crate::window_calls::KeptClipboard;

type Error = Box<dyn std::error::Error + Send + Sync>;

#[derive(Debug, Clone, Copy)]
enum Pick {
    Text(TextMenuAction),
    Picture(ImageMenuAction),
}

/// An entry of either menu. None is a line between two.
type Entry = Option<(Pick, String, Option<&'static str>, bool)>;

fn entries(click: &MenuClick) -> Vec<Entry> {
    if click.picture.is_some() {
        let entries = image_menu().into_iter().map(|entry| match entry {
            ImageMenuEntry::Separator => None,
            ImageMenuEntry::Item {
                action,
                label,
                accelerator,
            } => Some((Pick::Picture(action), label, accelerator, true)),
        });
        return entries.collect();
    }
    let entries = text_menu(click.can_paste).into_iter().map(|entry| match entry {
        TextMenuEntry::Separator => None,
        TextMenuEntry::Item {
            action,
            label,
            accelerator,
            is_enabled,
        } => Some((Pick::Text(action), label, Some(accelerator), is_enabled)),
    });
    entries.collect()
}

struct ClickedPage<'a>(&'a WebviewWindow);

impl TextMenuPage for ClickedPage<'_> {
    fn run_script(&self, script: &str) {
        if let Err(error) = self.0.eval(script) {
            eprintln!("kangentic-app: the menu's script did not run: {error}");
        }
    }

    fn paste(&self) {
        if let Err(error) = paste(self.0) {
            eprintln!("kangentic-app: could not paste: {error}");
        }
    }
}

/// `webContents.paste()`. A script of the page may not paste, and the browser around it may.
#[cfg(windows)]
fn paste(page: &WebviewWindow) -> tauri::Result<()> {
    use webview2_com::CallDevToolsProtocolMethodCompletedHandler;
    use windows::core::h;

    page.with_webview(|webview| {
        let done = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(|_, _| Ok(())));
        // SAFETY: this is the web view's thread, and WebView2 keeps its own reference to the handler.
        let sent = unsafe {
            webview.controller().CoreWebView2().and_then(|view| {
                view.CallDevToolsProtocolMethod(
                    h!("Input.dispatchKeyEvent"),
                    h!(r#"{"type":"rawKeyDown","commands":["paste"]}"#),
                    &done,
                )
            })
        };
        if let Err(error) = sent {
            eprintln!("kangentic-app: could not paste: {error}");
        }
    })
}

/// WebKit asks the person first, or does nothing.
#[cfg(not(windows))]
fn paste(page: &WebviewWindow) -> tauri::Result<()> {
    page.eval("document.execCommand('paste')")
}

/// `nativeImage.createFromDataURL`. None for an address that is no picture in itself.
fn picture_in(address: &str) -> Option<Vec<u8>> {
    let (about, data) = address.strip_prefix("data:")?.split_once(',')?;
    about.ends_with(";base64").then(|| STANDARD.decode(data).ok())?
}

fn run(pick: Pick, page: &WebviewWindow, click: &MenuClick) {
    match pick {
        Pick::Text(action) => action.run(&ClickedPage(page), Number::new(click.x), Number::new(click.y)),
        Pick::Picture(action) => match action.script() {
            Some(script) => ClickedPage(page).run_script(script),
            None => {
                let picture = click.picture.as_deref().and_then(picture_in);
                // As in the original, one that cannot be read is not copied, and nobody hears of it.
                if let Some(picture) = picture {
                    let _ = page.state::<KeptClipboard>().write_picture(&picture);
                }
            }
        },
    }
}

fn show(page: &WebviewWindow, click: MenuClick) -> Result<(), Error> {
    // This program has no language of its own.
    if let Some(language) = Locale::from_code(&click.language) {
        set_language(language);
    }
    let app: &AppHandle = page.app_handle();
    let menu = Menu::new(app)?;
    let mut picks = Vec::new();
    for entry in entries(&click) {
        let Some((pick, label, accelerator, is_enabled)) = entry else {
            menu.append(&PredefinedMenuItem::separator(app)?)?;
            continue;
        };
        let item = MenuItem::new(app, label, is_enabled, accelerator)?;
        menu.append(&item)?;
        picks.push((item.id().clone(), pick));
    }
    let (clicked, shown) = (page.clone(), menu.clone());
    // It takes the place of the one for this window's last menu, and keeps this menu until then.
    page.on_menu_event(move |_, event| {
        let _ = &shown;
        if let Some((_, pick)) = picks.iter().find(|(id, _)| id == event.id()) {
            run(*pick, &clicked, &click);
        }
    });
    Ok(page.popup_menu(&menu)?)
}

/// Not on the thread of the windows, because the menu waits there until it is gone.
#[tauri::command(async)]
pub fn system_menu(click: MenuClick, page: WebviewWindow) {
    if let Err(error) = show(&page, click) {
        eprintln!("kangentic-app: the menu does not open: {error}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels(click: &MenuClick) -> Vec<String> {
        let entries = entries(click).into_iter();
        entries
            .map(|entry| entry.map_or_else(|| "-".to_owned(), |(_, label, ..)| label))
            .collect()
    }

    #[test]
    fn a_picture_has_a_menu_of_its_own() {
        let mut click = MenuClick::default();
        assert_eq!(labels(&click), ["Copy", "Paste", "-", "Select All"]);
        click.picture = Some(String::new());
        assert_eq!(labels(&click), ["Copy Image", "Copy", "-", "Select All"]);
    }

    #[test]
    fn only_a_picture_in_its_address_is_copied() {
        assert_eq!(picture_in("data:image/png;base64,aGk=").unwrap(), b"hi");
        assert_eq!(picture_in("data:image/svg+xml,<svg/>"), None);
        assert_eq!(picture_in("https://example.com/a.png"), None);
    }
}
