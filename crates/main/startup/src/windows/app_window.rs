//! How a window of the app looks before its page draws, where it opens, and its title (`window-utils.ts`).
//!
//! The settings are read from the text of the settings file, not from the settings store: a window needs them before
//! the store exists. A value nobody saved therefore has no default here, except for the theme.

use std::sync::LazyLock;

use kangentic_agent_common::Platform;
use kangentic_config::config::Values;
use kangentic_pop_out::{Display, PopOutWindow, Rect, SavedBounds, WindowError};
use kangentic_shared_types::{AppConfig, Number, OrUnknown, PopOutKind, ThemeChoice, ThemeMode};
use regex::Regex;
use serde_json::{Map, Value, json};

/// The color without a settings file, or with a theme nobody knows.
const FALLBACK_BACKGROUND: &str = "#18181b";

/// The taskbar identity of a build for developers. Not the original's `com.kangentic.dev`: the port has its own.
pub const DEV_PROCESS_APP_ID: &str = "com.kangentic.port.dev";
/// Of its windows. It differs from the process, or Windows shows the icon of the program file.
pub const DEV_WINDOW_APP_ID: &str = "com.kangentic.port.dev.window";

/// What JavaScript takes for true.
fn is_truthy(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null | Value::Bool(false)) => false,
        Some(Value::Number(number)) => number.as_f64() != Some(0.0),
        Some(Value::String(text)) => !text.is_empty(),
        Some(_) => true,
    }
}

/// `resolveBackgroundColor()`: the color of the theme, for a window whose page has not drawn yet.
#[must_use]
pub fn window_background_color(
    settings_file: Option<&str>,
    system_prefers_dark: bool,
) -> &'static str {
    let Some(saved) = settings_file.and_then(|text| serde_json::from_str::<Value>(text).ok())
    else {
        return FALLBACK_BACKGROUND;
    };
    if saved.is_null() {
        return FALLBACK_BACKGROUND;
    }
    let defaults = AppConfig::default();
    let theme = |key: &str, default: OrUnknown<ThemeMode>| match saved.get(key) {
        None | Some(Value::Null) => default,
        Some(value) => OrUnknown::from_text(value.as_str().unwrap_or_default()),
    };
    let follows = saved
        .get("themeFollowsSystem")
        .filter(|follows| !follows.is_null());
    let choice = ThemeChoice {
        theme: theme("theme", defaults.theme),
        theme_follows_system: follows.map_or(defaults.theme_follows_system, |follows| {
            is_truthy(Some(follows))
        }),
        theme_light: theme("themeLight", defaults.theme_light),
        theme_dark: theme("themeDark", defaults.theme_dark),
    };
    choice
        .resolve(system_prefers_dark)
        .known()
        .map_or(FALLBACK_BACKGROUND, |theme| theme.background())
}

/// `resolveIconPath()`. A packaged app has the icon beside its other resources.
#[must_use]
pub fn icon_path(platform: Platform, packaged_resources: Option<&str>, app_folder: &str) -> String {
    let file = if platform.is_windows() {
        "icon.ico"
    } else {
        "icon.png"
    };
    match packaged_resources {
        Some(resources) => platform.join(&[resources, file]),
        None => platform.join(&[
            app_folder,
            "node_modules",
            "@kangentic",
            "branding",
            "resources",
            "desktop",
            file,
        ]),
    }
}

/// Whether [`DEV_WINDOW_APP_ID`] has to be set on a window: `applyDevTaskbarIdentity(window)`. Only Windows has such
/// an identity, and a packaged app has the one of its installer.
#[must_use]
pub fn needs_dev_taskbar_identity(platform: Platform, is_packaged: bool) -> bool {
    platform.is_windows() && !is_packaged
}

/// `resolveRendererIndexPath(viteName)`. `main_folder` is where the original's main bundle lies.
#[must_use]
pub fn renderer_index_path(
    platform: Platform,
    main_folder: &str,
    vite_name: &str,
    exists: impl FnOnce(&str) -> bool,
) -> String {
    let standalone = platform.join(&[main_folder, &format!("renderer/{vite_name}/index.html")]);
    if exists(&standalone) {
        return standalone;
    }
    platform.join(&[main_folder, &format!("../renderer/{vite_name}/index.html")])
}

/// `computeWindowTitle(appLabel, cwd, ...)`. An app that runs in the worktree of a task names the task, by the first
/// of these: its title in a preview, its number from the board, the name of the folder. The two are asked only when
/// they are needed.
#[must_use]
pub fn computed_window_title(
    app_label: &str,
    folder: Option<&str>,
    preview_task_title: impl FnOnce() -> Option<String>,
    worktree_task_number: impl FnOnce() -> Option<i64>,
) -> String {
    static WORKTREE: LazyLock<Option<Regex>> =
        LazyLock::new(|| Regex::new(r"\.kangentic/worktrees/([^/]+)").ok());

    let folder = folder.map(|folder| folder.replace('\\', "/"));
    let worktree = folder
        .as_deref()
        .and_then(|folder| WORKTREE.as_ref()?.captures(folder)?.get(1))
        .map(|name| name.as_str());
    let Some(worktree) = worktree else {
        return app_label.to_owned();
    };
    if let Some(title) = preview_task_title().filter(|title| !title.is_empty()) {
        return title;
    }
    if let Some(number) = worktree_task_number() {
        return format!("{app_label} - #{number}");
    }
    let is_number = worktree.bytes().all(|byte| byte.is_ascii_digit());
    format!(
        "{app_label} - {}{worktree}",
        if is_number { "#" } else { "" }
    )
}

/// The settings where windows open again in their old place.
fn settings_with_places(settings_file: Option<&str>) -> Option<Map<String, Value>> {
    let Value::Object(settings) = serde_json::from_str(settings_file?).ok()? else {
        return None;
    };
    is_truthy(settings.get("restoreWindowPosition")).then_some(settings)
}

/// A saved place that is large enough and still on a display. One without a number in it is on none.
fn usable_place(place: &Value, least: (f64, f64), displays: &[Display]) -> Option<Rect> {
    let number = |key: &str| place.get(key).and_then(Value::as_f64);
    let place = Rect {
        x: number("x")?,
        y: number("y")?,
        width: number("width")?,
        height: number("height")?,
    };
    if place.width < least.0 || place.height < least.1 {
        return None;
    }
    displays
        .iter()
        .any(|display| {
            let screen = display.bounds;
            place.x < screen.x + screen.width
                && place.x + place.width > screen.x
                && place.y < screen.y + screen.height
                && place.y + place.height > screen.y
        })
        .then_some(place)
}

/// `resolveWindowBounds()`: where the main window was left.
#[must_use]
pub fn saved_window_bounds(
    settings_file: Option<&str>,
    displays: &[Display],
) -> Option<SavedBounds> {
    let settings = settings_with_places(settings_file)?;
    Some(SavedBounds {
        bounds: usable_place(settings.get("windowBounds")?, (400.0, 300.0), displays)?,
        maximized: is_truthy(settings.get("windowMaximized")),
    })
}

/// `resolvePopOutBounds(kind)`
#[must_use]
pub fn saved_pop_out_bounds(
    settings_file: Option<&str>,
    kind: PopOutKind,
    displays: &[Display],
) -> Option<SavedBounds> {
    let settings = settings_with_places(settings_file)?;
    let saved = settings.get("popOutBounds")?.get(kind.as_str())?;
    Some(SavedBounds {
        bounds: usable_place(saved.get("bounds")?, (320.0, 240.0), displays)?,
        maximized: is_truthy(saved.get("maximized")),
    })
}

/// `savePopOutBounds(kind, window, configManager)`: the change to save, from the settings as they are now. The places
/// of the other kinds are in it, because the settings store replaces the whole list. `display_at` answers the number of
/// the display that holds most of a place.
///
/// # Errors
/// When the window library does not say where the window is.
pub fn pop_out_bounds_change(
    settings: &Values,
    kind: PopOutKind,
    window: &dyn PopOutWindow,
    display_at: impl FnOnce(Rect) -> Result<Number, WindowError>,
) -> Result<Option<Values>, WindowError> {
    if window.is_destroyed() || window.is_minimized() {
        return Ok(None);
    }
    let mut places = match settings.get("popOutBounds") {
        Some(Value::Object(places)) => places.clone(),
        _ => Map::new(),
    };
    if window.is_maximized() {
        // Its size now is the display's. The place it goes back to is the one saved before.
        let Some(Value::Object(place)) = places.get_mut(kind.as_str()) else {
            return Ok(None);
        };
        place.insert("maximized".to_owned(), json!(true));
    } else {
        let bounds = window.bounds()?;
        let place = json!({
            "bounds": {
                "x": Number::new(bounds.x),
                "y": Number::new(bounds.y),
                "width": Number::new(bounds.width),
                "height": Number::new(bounds.height),
            },
            "displayId": display_at(bounds)?,
            "maximized": false,
        });
        places.insert(kind.as_str().to_owned(), place);
    }
    Ok(Some(Map::from_iter([(
        "popOutBounds".to_owned(),
        Value::Object(places),
    )])))
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_pop_out::{MessageTarget, PopOutPage};
    use kangentic_port_fixtures::load;

    fn rect(place: &Value) -> Rect {
        let number = |key: &str| place[key].as_f64().unwrap();
        Rect {
            x: number("x"),
            y: number("y"),
            width: number("width"),
            height: number("height"),
        }
    }

    fn displays(places: &[Value]) -> Vec<Display> {
        places
            .iter()
            .map(|place| Display {
                bounds: rect(place),
                work_area: rect(place),
            })
            .collect()
    }

    fn answer(saved: Option<SavedBounds>) -> Value {
        saved.map_or(Value::Null, |saved| {
            json!({
                "x": Number::new(saved.bounds.x),
                "y": Number::new(saved.bounds.y),
                "width": Number::new(saved.bounds.width),
                "height": Number::new(saved.bounds.height),
                "maximized": saved.maximized,
            })
        })
    }

    #[test]
    fn paints_the_color_of_the_theme() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "window-background") {
            let file: Option<String> = case.argument(0);
            case.assert_returns(&window_background_color(file.as_deref(), case.argument(1)));
        }
    }

    #[test]
    fn opens_where_the_window_was_left() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "window-bounds") {
            let file: Option<String> = case.argument(0);
            let displays = displays(&case.argument::<Vec<Value>>(1));
            let kind = PopOutKind::Changes;
            case.assert_returns(&json!([
                answer(saved_window_bounds(file.as_deref(), &displays)),
                answer(saved_pop_out_bounds(file.as_deref(), kind, &displays)),
            ]));
        }
    }

    #[test]
    fn names_the_task_whose_worktree_it_runs_in() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "window-title") {
            let folder: Option<String> = case.argument(1);
            let mut asked = Vec::new();
            let mut asked_number = false;
            let title = computed_window_title(
                &case.argument::<String>(0),
                folder.as_deref(),
                || {
                    asked.push("title");
                    case.argument(2)
                },
                || {
                    asked_number = true;
                    case.argument(3)
                },
            );
            if asked_number {
                asked.push("number");
            }
            case.assert_returns(&json!({ "title": title, "asked": asked }));
        }
    }

    #[test]
    fn finds_the_icon_and_the_page() {
        for (platform, recording) in [
            (Platform::Windows, "window-files-win32"),
            (Platform::MacOs, "window-files-darwin"),
            (Platform::Linux, "window-files-linux"),
        ] {
            for case in load(env!("CARGO_MANIFEST_DIR"), recording) {
                let is_packaged: bool = case.argument(0);
                let icon = icon_path(platform, is_packaged.then_some("/res"), "/mock/app");
                case.assert_returns(&json!({
                    // The recording ran where paths are joined with the separator of this computer.
                    "icon": icon.replace('\\', "/"),
                    "identity": needs_dev_taskbar_identity(platform, is_packaged),
                }));
            }
        }
        let page = |has_standalone| {
            renderer_index_path(Platform::Linux, "/app/main", "main_window", |_| {
                has_standalone
            })
        };
        assert_eq!(page(true), "/app/main/renderer/main_window/index.html");
        assert_eq!(page(false), "/app/renderer/main_window/index.html");
    }

    struct FakeWindow {
        state: String,
        bounds: Rect,
    }

    impl MessageTarget for FakeWindow {
        fn is_destroyed(&self) -> bool {
            self.state == "destroyed"
        }

        fn send(&self, _: &str, _: &[Value]) {}
    }

    impl PopOutWindow for FakeWindow {
        fn web_contents_id(&self) -> u32 {
            1
        }

        fn is_minimized(&self) -> bool {
            self.state == "minimized"
        }

        fn is_maximized(&self) -> bool {
            self.state == "maximized"
        }

        fn restore(&self) {}
        fn focus(&self) {}
        fn show(&self) {}
        fn show_inactive(&self) {}
        fn show_minimized_inactive(&self) {}
        fn maximize(&self) {}
        fn set_icon(&self, _: &str) {}

        fn set_title(&self, _: &str) -> Result<(), WindowError> {
            Ok(())
        }

        fn set_background_color(&self, _: &str) -> Result<(), WindowError> {
            Ok(())
        }

        fn bounds(&self) -> Result<Rect, WindowError> {
            Ok(self.bounds)
        }

        fn set_bounds(&self, _: Rect) -> Result<(), WindowError> {
            Ok(())
        }

        fn set_position(&self, _: f64, _: f64) -> Result<(), WindowError> {
            Ok(())
        }

        fn load(&self, _: PopOutPage) {}

        fn is_loading_main_frame(&self) -> bool {
            false
        }

        fn close(&self) {}
        fn destroy(&self) {}
    }

    #[test]
    fn saves_one_place_and_keeps_the_others() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "pop-out-bounds-save") {
            let window = FakeWindow {
                state: case.argument(0),
                bounds: Rect {
                    x: 200.0,
                    y: 300.0,
                    width: 1000.0,
                    height: 750.0,
                },
            };
            let kind = PopOutKind::Changes;
            let change =
                pop_out_bounds_change(&case.argument(1), kind, &window, |_| Ok(Number::new(7.0)));
            case.assert_returns(&change.unwrap());
        }
    }
}
