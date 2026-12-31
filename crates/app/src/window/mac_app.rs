//! What an app of macOS is beside its window: its menu, and its life in the Dock. Nobody has run this on a Mac.

use std::process::Command;
use std::sync::Arc;

use block2::RcBlock;
use kangentic_agent_common::Platform;
use kangentic_startup::windows::{ApplicationSubmenu, application_menu};
use objc2_app_kit::{
    NSWorkspace, NSWorkspaceDidWakeNotification, NSWorkspaceWillPowerOffNotification,
    NSWorkspaceWillSleepNotification,
};
use objc2_foundation::{NSDistributedNotificationCenter, ns_string};

use crate::window::pages::{MAIN, Pages};
use crate::window::shell::menu::{Menu, MenuBuilder, Submenu, SubmenuBuilder};
use crate::window::shell::{AppHandle, Manager as _, RunEvent, Wry};
use crate::window_messages::{SystemEvent, SystemTold};

/// Without it Tauri gives the app a menu of its own, whose Cmd+W closes the window. In the original that key is the app's.
///
/// Electron's Edit menu also has Paste and Match Style, Delete and Speech, which Tauri has no entries for.
pub fn menu(app: &AppHandle) -> tauri::Result<Menu<Wry>> {
    let submenus = application_menu(Platform::MacOs).into_iter().flatten();
    let submenus: Vec<_> = submenus
        .map(|submenu| submenu_of(app, submenu))
        .collect::<tauri::Result<_>>()?;
    let mut menu = MenuBuilder::new(app);
    for submenu in &submenus {
        menu = menu.item(submenu);
    }
    menu.build()
}

fn submenu_of(app: &AppHandle, submenu: ApplicationSubmenu) -> tauri::Result<Submenu<Wry>> {
    match submenu {
        ApplicationSubmenu::App => {
            let menu = SubmenuBuilder::new(app, &app.package_info().name).about(None);
            let menu = menu.separator().services().separator();
            let menu = menu.hide().hide_others().show_all().separator();
            menu.quit().build()
        }
        ApplicationSubmenu::Edit => {
            let menu = SubmenuBuilder::new(app, "Edit").undo().redo().separator();
            menu.cut().copy().paste().select_all().build()
        }
        ApplicationSubmenu::Window => {
            let menu = SubmenuBuilder::new(app, "Window").minimize().maximize();
            menu.separator().bring_all_to_front().build()
        }
    }
}

/// Passes on to the core that the computer sleeps, wakes, shuts down or was unlocked, for as long as the program runs.
/// Call it on the main thread. The core does not hear it by itself, because it has no loop of AppKit.
///
/// The computer does not wait for the core's answer before it sleeps. In the original the time is written down by then.
pub fn hear_the_system(pages: &Arc<Pages>) {
    let hears = |event| {
        let pages = Arc::clone(pages);
        RcBlock::new(move |_| pages.say(&SystemTold { event }))
    };
    let workspace = NSWorkspace::sharedWorkspace().notificationCenter();
    // SAFETY: AppKit has these names for as long as the program runs.
    let told = unsafe {
        [
            (NSWorkspaceWillSleepNotification, SystemEvent::Sleeps),
            (NSWorkspaceDidWakeNotification, SystemEvent::Wakes),
            (NSWorkspaceWillPowerOffNotification, SystemEvent::ShutsDown),
        ]
    };
    for (name, event) in told {
        // SAFETY: no object and no queue are asked for, and what the block holds may be used on any thread. The center
        // keeps the block and what it answers.
        unsafe {
            workspace.addObserverForName_object_queue_usingBlock(
                Some(name),
                None,
                None,
                &hears(event),
            )
        };
    }
    let unlocked = ns_string!("com.apple.screenIsUnlocked");
    let hears = hears(SystemEvent::Unlocked);
    let everybody = NSDistributedNotificationCenter::defaultCenter();
    // SAFETY: as above.
    unsafe {
        everybody.addObserverForName_object_queue_usingBlock(Some(unlocked), None, None, &hears)
    };
}

/// Hears the life of the program. With `stays` it goes on without a window, as `window-all-closed` does nothing on macOS
/// in the original.
pub fn live_in_dock(app: &AppHandle, event: &RunEvent, stays: bool) {
    match event {
        // Only the last window asks without a code. Quit in the menu does not come here.
        RunEvent::ExitRequested {
            code: None, api, ..
        } if stays => api.prevent_exit(),
        // The original makes the window anew. Here a window is a program of its own, and the core knows one that comes
        // back. The new program waits until this one has let go of its place.
        RunEvent::Reopen { .. } if stays && app.get_webview_window(MAIN).is_none() => {
            let started = std::env::current_exe().and_then(|program| {
                let mut again = Command::new(program);
                again.args(std::env::args_os().skip(1));
                again.spawn()
            });
            match started {
                Ok(_) => app.exit(0),
                Err(error) => eprintln!("kangentic-app: cannot open the window again: {error}"),
            }
        }
        // The panes' browser is in this program there.
        RunEvent::Exit => kangentic_chromium_pane::end_with_app(),
        _ => {}
    }
}
