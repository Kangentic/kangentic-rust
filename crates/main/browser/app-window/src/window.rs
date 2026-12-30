//! What Tauri asks a window and its page.

use std::any::Any;

use raw_window_handle::{HandleError, WindowHandle};
use serde_json::{Value, json};
#[cfg(target_os = "macos")]
use tao::platform::macos::WindowExtMacOS as _;
#[cfg(target_os = "linux")]
use tao::platform::unix::WindowExtUnix as _;
#[cfg(windows)]
use tao::platform::windows::WindowExtWindows as _;
use tao::window::{Fullscreen, Window};
use tauri_runtime::dpi::{PhysicalPosition, PhysicalSize, Position, Rect, Size};
use tauri_runtime::monitor::Monitor;
use tauri_runtime::webview::{DetachedWebview, PendingWebview};
use tauri_runtime::window::{
    CursorIcon, DetachedWindow, PendingWindow, RawWindow, WebviewEvent, WindowEvent, WindowId,
    WindowSizeConstraints,
};
use tauri_runtime::{
    Cookie, Error, Icon, ProgressBarState, ResizeDirection, Result, UserAttentionType, UserEvent,
    WebviewDispatch, WindowDispatch,
};
use tauri_utils::config::Color;
use tauri_utils::{Theme, TitleBarStyle};
use url::Url;

use crate::builder::Builder;
use crate::runtime::{Message, Way, Windows, no_second_page, screen_with};
use crate::shapes::{
    Picture, attention_of, constraints_of, cursor_of, direction_of, middle_of, monitor_from,
    progress_of, theme_from, theme_of,
};
use crate::system;

/// What the app never asks of its own page.
fn not_here<A>() -> Result<A> {
    Err(Error::FailedToSendMessage)
}

/// Tauri's end of a window.
#[derive(Debug, Clone)]
pub struct WindowCalls<T: UserEvent> {
    id: WindowId,
    way: Way<T>,
}

impl<T: UserEvent> WindowCalls<T> {
    pub const fn new(id: WindowId, way: Way<T>) -> Self {
        Self { id, way }
    }

    fn ask<A: Send + 'static>(
        &self,
        work: impl FnOnce(&Window) -> A + Send + 'static,
    ) -> Result<A> {
        self.way.ask(self.id, work)
    }

    fn tell(&self, work: impl FnOnce(&Window) + Send + 'static) -> Result<()> {
        self.way.tell(self.id, work)
    }
}

impl<T: UserEvent> WindowDispatch<T> for WindowCalls<T> {
    type Runtime = Windows<T>;
    type WindowBuilder = Builder;

    fn run_on_main_thread<F: FnOnce() + Send + 'static>(&self, work: F) -> Result<()> {
        self.way.run(work)
    }

    fn on_window_event<F: Fn(&WindowEvent) + Send + 'static>(&self, listener: F) -> u32 {
        self.way.listen(self.id, listener)
    }

    fn scale_factor(&self) -> Result<f64> {
        self.ask(Window::scale_factor)
    }

    fn inner_position(&self) -> Result<PhysicalPosition<i32>> {
        self.ask(|window| window.inner_position().ok())?
            .ok_or(Error::FailedToSendMessage)
    }

    fn outer_position(&self) -> Result<PhysicalPosition<i32>> {
        self.ask(|window| window.outer_position().ok())?
            .ok_or(Error::FailedToSendMessage)
    }

    fn inner_size(&self) -> Result<PhysicalSize<u32>> {
        self.ask(Window::inner_size)
    }

    fn outer_size(&self) -> Result<PhysicalSize<u32>> {
        self.ask(Window::outer_size)
    }

    fn is_fullscreen(&self) -> Result<bool> {
        self.ask(|window| window.fullscreen().is_some())
    }

    fn is_minimized(&self) -> Result<bool> {
        self.ask(Window::is_minimized)
    }

    fn is_maximized(&self) -> Result<bool> {
        self.ask(Window::is_maximized)
    }

    fn is_focused(&self) -> Result<bool> {
        self.ask(Window::is_focused)
    }

    fn is_decorated(&self) -> Result<bool> {
        self.ask(Window::is_decorated)
    }

    fn is_resizable(&self) -> Result<bool> {
        self.ask(Window::is_resizable)
    }

    fn is_maximizable(&self) -> Result<bool> {
        self.ask(Window::is_maximizable)
    }

    fn is_minimizable(&self) -> Result<bool> {
        self.ask(Window::is_minimizable)
    }

    fn is_closable(&self) -> Result<bool> {
        self.ask(Window::is_closable)
    }

    fn is_visible(&self) -> Result<bool> {
        self.ask(Window::is_visible)
    }

    fn is_enabled(&self) -> Result<bool> {
        self.ask(system::is_enabled)
    }

    fn is_always_on_top(&self) -> Result<bool> {
        self.ask(Window::is_always_on_top)
    }

    fn title(&self) -> Result<String> {
        self.ask(Window::title)
    }

    fn current_monitor(&self) -> Result<Option<Monitor>> {
        self.ask(|window| window.current_monitor().as_ref().map(monitor_from))
    }

    fn primary_monitor(&self) -> Result<Option<Monitor>> {
        self.ask(|window| window.primary_monitor().as_ref().map(monitor_from))
    }

    fn monitor_from_point(&self, x: f64, y: f64) -> Result<Option<Monitor>> {
        self.ask(move |window| window.monitor_from_point(x, y).as_ref().map(monitor_from))
    }

    fn available_monitors(&self) -> Result<Vec<Monitor>> {
        self.ask(|window| {
            let monitors = window.available_monitors();
            monitors.map(|monitor| monitor_from(&monitor)).collect()
        })
    }

    /// Only on the thread of the windows, which GTK belongs to. The same goes for the next one.
    #[cfg(target_os = "linux")]
    fn gtk_window(&self) -> Result<gtk::ApplicationWindow> {
        self.way.here(self.id, |window| window.gtk_window().clone())
    }

    #[cfg(target_os = "linux")]
    fn default_vbox(&self) -> Result<gtk::Box> {
        self.way
            .here(self.id, |window| window.default_vbox().cloned())?
            .ok_or(Error::FailedToSendMessage)
    }

    fn window_handle(&self) -> std::result::Result<WindowHandle<'_>, HandleError> {
        let number = self.ask(system::number_of).ok().flatten();
        let handle = number.and_then(system::handle_from);
        let handle = handle.ok_or(HandleError::Unavailable)?;
        // SAFETY: on Windows and Linux it is a number, and the system refuses one whose window is gone. On macOS it is the
        // view of a window that the app has open, and as with Tauri's own runtime nobody keeps it past that.
        Ok(unsafe { WindowHandle::borrow_raw(handle) })
    }

    fn theme(&self) -> Result<Theme> {
        self.ask(|window| theme_from(window.theme()))
    }

    fn center(&self) -> Result<()> {
        self.tell(|window| {
            if let Some(monitor) = window.current_monitor() {
                window.set_outer_position(middle_of(window.outer_size(), &monitor));
            }
        })
    }

    fn request_user_attention(&self, kind: Option<UserAttentionType>) -> Result<()> {
        self.tell(move |window| window.request_user_attention(kind.map(attention_of)))
    }

    fn create_window<F: Fn(RawWindow<'_>) + Send + 'static>(
        &mut self,
        pending: PendingWindow<T, Windows<T>>,
        made: Option<F>,
    ) -> Result<DetachedWindow<T, Windows<T>>> {
        self.way.create(pending, made)
    }

    fn create_webview(
        &mut self,
        _: PendingWebview<T, Windows<T>>,
    ) -> Result<DetachedWebview<T, Windows<T>>> {
        Err(no_second_page())
    }

    fn set_resizable(&self, resizable: bool) -> Result<()> {
        self.tell(move |window| window.set_resizable(resizable))
    }

    /// The system keeps only its own controls from the user, and the page is a window of the browser's.
    fn set_enabled(&self, enabled: bool) -> Result<()> {
        if let Ok(page) = self.way.page(self.id) {
            let ignored = json!({ "ignore": !enabled });
            // It fails for a page that is gone, and nobody clicks into that one.
            page.with(move |pane| drop(pane.send(None, "Input.setIgnoreInputEvents", ignored)));
        }
        self.tell(move |window| system::set_enabled(window, enabled))
    }

    fn set_maximizable(&self, maximizable: bool) -> Result<()> {
        self.tell(move |window| window.set_maximizable(maximizable))
    }

    fn set_minimizable(&self, minimizable: bool) -> Result<()> {
        self.tell(move |window| window.set_minimizable(minimizable))
    }

    fn set_closable(&self, closable: bool) -> Result<()> {
        self.tell(move |window| window.set_closable(closable))
    }

    fn set_title<S: Into<String>>(&self, title: S) -> Result<()> {
        let title = title.into();
        self.tell(move |window| window.set_title(&title))
    }

    fn maximize(&self) -> Result<()> {
        self.tell(|window| window.set_maximized(true))
    }

    fn unmaximize(&self) -> Result<()> {
        self.tell(|window| window.set_maximized(false))
    }

    fn minimize(&self) -> Result<()> {
        self.tell(|window| window.set_minimized(true))
    }

    fn unminimize(&self) -> Result<()> {
        self.tell(|window| window.set_minimized(false))
    }

    fn show(&self) -> Result<()> {
        self.tell(|window| window.set_visible(true))
    }

    fn hide(&self) -> Result<()> {
        self.tell(|window| window.set_visible(false))
    }

    fn close(&self) -> Result<()> {
        self.way.send(Message::Close(self.id))
    }

    fn destroy(&self) -> Result<()> {
        self.way.send(Message::Destroy(self.id))
    }

    fn set_decorations(&self, decorations: bool) -> Result<()> {
        self.tell(move |window| window.set_decorations(decorations))
    }

    #[cfg(windows)]
    fn set_shadow(&self, shadow: bool) -> Result<()> {
        self.tell(move |window| window.set_undecorated_shadow(shadow))
    }

    /// The window manager draws it.
    #[cfg(not(windows))]
    fn set_shadow(&self, _: bool) -> Result<()> {
        Ok(())
    }

    fn set_always_on_bottom(&self, always_on_bottom: bool) -> Result<()> {
        self.tell(move |window| window.set_always_on_bottom(always_on_bottom))
    }

    fn set_always_on_top(&self, always_on_top: bool) -> Result<()> {
        self.tell(move |window| window.set_always_on_top(always_on_top))
    }

    fn set_visible_on_all_workspaces(&self, visible: bool) -> Result<()> {
        self.tell(move |window| window.set_visible_on_all_workspaces(visible))
    }

    fn set_background_color(&self, color: Option<Color>) -> Result<()> {
        self.tell(move |window| window.set_background_color(color.map(Into::into)))
    }

    fn set_content_protected(&self, protected: bool) -> Result<()> {
        self.tell(move |window| window.set_content_protection(protected))
    }

    fn set_size(&self, size: Size) -> Result<()> {
        self.tell(move |window| window.set_inner_size(size))
    }

    fn set_min_size(&self, size: Option<Size>) -> Result<()> {
        self.tell(move |window| window.set_min_inner_size(size))
    }

    fn set_max_size(&self, size: Option<Size>) -> Result<()> {
        self.tell(move |window| window.set_max_inner_size(size))
    }

    fn set_size_constraints(&self, limits: WindowSizeConstraints) -> Result<()> {
        self.tell(move |window| window.set_inner_size_constraints(constraints_of(limits)))
    }

    fn set_position(&self, position: Position) -> Result<()> {
        self.tell(move |window| window.set_outer_position(position))
    }

    fn set_fullscreen(&self, fullscreen: bool) -> Result<()> {
        self.tell(move |window| {
            window.set_fullscreen(fullscreen.then_some(Fullscreen::Borderless(None)));
        })
    }

    fn set_fullscreen_on_monitor(&self, position: PhysicalPosition<f64>) -> Result<()> {
        self.tell(move |window| {
            if let Some(monitor) = screen_with(window, position) {
                window.set_fullscreen(Some(Fullscreen::Borderless(Some(monitor))));
            }
        })
    }

    fn set_focus(&self) -> Result<()> {
        self.tell(Window::set_focus)
    }

    fn set_focusable(&self, focusable: bool) -> Result<()> {
        self.tell(move |window| window.set_focusable(focusable))
    }

    fn set_icon(&self, icon: Icon<'_>) -> Result<()> {
        let picture = Picture::of(icon)?;
        self.tell(move |window| window.set_window_icon(picture.icon()))
    }

    fn set_skip_taskbar(&self, skip: bool) -> Result<()> {
        self.tell(move |window| system::set_skip_taskbar(window, skip))
    }

    // Here and in the four below that drop an answer: the window manager refuses, and Tauri has no word for that.
    fn set_cursor_grab(&self, grab: bool) -> Result<()> {
        self.tell(move |window| drop(window.set_cursor_grab(grab)))
    }

    fn set_cursor_visible(&self, visible: bool) -> Result<()> {
        self.tell(move |window| window.set_cursor_visible(visible))
    }

    fn set_cursor_icon(&self, cursor: CursorIcon) -> Result<()> {
        self.tell(move |window| window.set_cursor_icon(cursor_of(cursor)))
    }

    fn set_cursor_position<P: Into<Position>>(&self, position: P) -> Result<()> {
        let position = position.into();
        self.tell(move |window| drop(window.set_cursor_position(position)))
    }

    fn set_ignore_cursor_events(&self, ignore: bool) -> Result<()> {
        self.tell(move |window| drop(window.set_ignore_cursor_events(ignore)))
    }

    fn start_dragging(&self) -> Result<()> {
        self.tell(|window| drop(window.drag_window()))
    }

    fn start_resize_dragging(&self, direction: ResizeDirection) -> Result<()> {
        self.tell(move |window| drop(window.drag_resize_window(direction_of(direction))))
    }

    fn set_badge_count(&self, count: Option<i64>, desktop_file: Option<String>) -> Result<()> {
        self.tell(move |window| system::set_badge_count(window, count, desktop_file))
    }

    #[cfg(windows)]
    fn set_overlay_icon(&self, icon: Option<Icon<'_>>) -> Result<()> {
        let picture = icon.map(Picture::of).transpose()?;
        self.tell(move |window| {
            let icon = picture.and_then(|picture| picture.icon());
            window.set_overlay_icon(icon.as_ref());
        })
    }

    /// Windows alone has it.
    #[cfg(not(windows))]
    fn set_overlay_icon(&self, _: Option<Icon<'_>>) -> Result<()> {
        Ok(())
    }

    /// macOS alone has these three.
    #[cfg(not(target_os = "macos"))]
    fn set_badge_label(&self, _: Option<String>) -> Result<()> {
        Ok(())
    }

    #[cfg(not(target_os = "macos"))]
    fn set_title_bar_style(&self, _: TitleBarStyle) -> Result<()> {
        Ok(())
    }

    #[cfg(not(target_os = "macos"))]
    fn set_traffic_light_position(&self, _: Position) -> Result<()> {
        Ok(())
    }

    #[cfg(target_os = "macos")]
    fn set_badge_label(&self, label: Option<String>) -> Result<()> {
        self.tell(move |window| window.set_badge_label(label))
    }

    #[cfg(target_os = "macos")]
    fn set_title_bar_style(&self, style: TitleBarStyle) -> Result<()> {
        self.tell(move |window| system::set_title_bar(window, style))
    }

    #[cfg(target_os = "macos")]
    fn set_traffic_light_position(&self, position: Position) -> Result<()> {
        self.tell(move |window| window.set_traffic_light_inset(position))
    }

    #[cfg(target_os = "macos")]
    fn set_simple_fullscreen(&self, enable: bool) -> Result<()> {
        self.tell(move |window| {
            window.set_simple_fullscreen(enable);
        })
    }

    fn set_progress_bar(&self, progress: ProgressBarState) -> Result<()> {
        self.tell(move |window| window.set_progress_bar(progress_of(progress)))
    }

    fn set_theme(&self, theme: Option<Theme>) -> Result<()> {
        self.tell(move |window| window.set_theme(theme.map(theme_of)))
    }
}

/// Tauri's end of a page. It fills its window, so its place and size are the window's.
#[derive(Debug, Clone)]
pub struct PageCalls<T: UserEvent> {
    id: WindowId,
    way: Way<T>,
}

impl<T: UserEvent> PageCalls<T> {
    pub const fn new(id: WindowId, way: Way<T>) -> Self {
        Self { id, way }
    }
}

impl<T: UserEvent> WebviewDispatch<T> for PageCalls<T> {
    type Runtime = Windows<T>;

    fn run_on_main_thread<F: FnOnce() + Send + 'static>(&self, work: F) -> Result<()> {
        self.way.run(work)
    }

    /// It would hear of dropped files, and the page takes those itself.
    fn on_webview_event<F: Fn(&WebviewEvent) + Send + 'static>(&self, _: F) -> u32 {
        0
    }

    /// Tauri offers it for its own runtime alone. [`crate::page`] has the page.
    fn with_webview<F: FnOnce(Box<dyn Any>) + Send + 'static>(&self, _: F) -> Result<()> {
        not_here()
    }

    // Tauri asks for the three in a debug build alone.
    #[cfg(debug_assertions)]
    fn open_devtools(&self) {}

    #[cfg(debug_assertions)]
    fn close_devtools(&self) {}

    #[cfg(debug_assertions)]
    fn is_devtools_open(&self) -> Result<bool> {
        Ok(false)
    }

    fn url(&self) -> Result<String> {
        let page = self.way.page(self.id)?;
        Ok(page.address())
    }

    fn bounds(&self) -> Result<Rect> {
        Ok(Rect {
            position: PhysicalPosition::new(0, 0).into(),
            size: self.size()?.into(),
        })
    }

    fn position(&self) -> Result<PhysicalPosition<i32>> {
        Ok(PhysicalPosition::new(0, 0))
    }

    fn size(&self) -> Result<PhysicalSize<u32>> {
        self.way.ask(self.id, Window::inner_size)
    }

    fn navigate(&self, _: Url) -> Result<()> {
        not_here()
    }

    fn reload(&self) -> Result<()> {
        self.way.page(self.id)?.with(|pane| drop(pane.reload()));
        Ok(())
    }

    fn print(&self) -> Result<()> {
        not_here()
    }

    fn close(&self) -> Result<()> {
        not_here()
    }

    fn set_bounds(&self, _: Rect) -> Result<()> {
        not_here()
    }

    fn set_size(&self, _: Size) -> Result<()> {
        not_here()
    }

    fn set_position(&self, _: Position) -> Result<()> {
        not_here()
    }

    fn set_focus(&self) -> Result<()> {
        self.way.page(self.id)?.with(|pane| drop(pane.focus()));
        Ok(())
    }

    fn hide(&self) -> Result<()> {
        not_here()
    }

    fn show(&self) -> Result<()> {
        not_here()
    }

    fn eval_script<S: Into<String>>(&self, script: S) -> Result<()> {
        self.way.page(self.id)?.eval(script.into());
        Ok(())
    }

    fn eval_script_with_callback<S: Into<String>>(
        &self,
        _: S,
        _: impl Fn(String) + Send + 'static,
    ) -> Result<()> {
        not_here()
    }

    fn reparent(&self, _: WindowId) -> Result<()> {
        not_here()
    }

    fn cookies_for_url(&self, _: Url) -> Result<Vec<Cookie<'static>>> {
        not_here()
    }

    fn cookies(&self) -> Result<Vec<Cookie<'static>>> {
        not_here()
    }

    fn set_cookie(&self, _: Cookie<'_>) -> Result<()> {
        not_here()
    }

    fn delete_cookie(&self, _: Cookie<'_>) -> Result<()> {
        not_here()
    }

    fn set_auto_resize(&self, _: bool) -> Result<()> {
        Ok(())
    }

    fn set_zoom(&self, factor: f64) -> Result<()> {
        self.way
            .page(self.id)?
            .with(move |pane| drop(pane.set_zoom(factor)));
        Ok(())
    }

    /// What shows where the page has drawn nothing, also while it loads again.
    fn set_background_color(&self, color: Option<Color>) -> Result<()> {
        let wanted = background(color);
        self.way.page(self.id)?.with(move |pane| {
            // It fails for a page that is gone, which shows no color.
            drop(pane.send(None, "Emulation.setDefaultBackgroundColorOverride", wanted));
        });
        Ok(())
    }

    fn clear_all_browsing_data(&self) -> Result<()> {
        not_here()
    }
}

/// As the `DevTools` take it. Without a color the page has the one it was made with.
fn background(color: Option<Color>) -> Value {
    color.map_or_else(
        || json!({}),
        |Color(red, green, blue, alpha)| {
            let alpha = f64::from(alpha) / 255.0;
            json!({ "color": { "r": red, "g": green, "b": blue, "a": alpha } })
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_color_reaches_the_page_in_the_words_of_the_devtools() {
        assert_eq!(
            background(Some(Color(250, 128, 3, 255))),
            json!({ "color": { "r": 250, "g": 128, "b": 3, "a": 1.0 } })
        );
        assert_eq!(background(None), json!({}));
    }
}
