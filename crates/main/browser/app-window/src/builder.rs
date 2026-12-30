//! What a window is made with.

use std::fmt;
use std::sync::Arc;

#[cfg(target_os = "linux")]
use gtk::glib::{object::IsA, thread_guard::ThreadGuard};
#[cfg(target_os = "linux")]
use gtk::prelude::*;
use tao::event_loop::EventLoopWindowTarget;
#[cfg(target_os = "macos")]
use tao::platform::macos::WindowBuilderExtMacOS as _;
#[cfg(target_os = "linux")]
use tao::platform::unix::WindowBuilderExtUnix as _;
#[cfg(windows)]
use tao::platform::windows::WindowBuilderExtWindows as _;
use tao::window::{Fullscreen, Window, WindowBuilder as TaoBuilder};
#[cfg(target_os = "macos")]
use tauri_runtime::dpi::Position;
use tauri_runtime::dpi::{LogicalPosition, LogicalSize, LogicalUnit, PhysicalSize, Size};
use tauri_runtime::window::{WindowBuilder, WindowBuilderBase, WindowSizeConstraints};
use tauri_runtime::{Error, Icon, Result};
use tauri_utils::Theme;
#[cfg(target_os = "macos")]
use tauri_utils::TitleBarStyle;
use tauri_utils::config::{Color, PreventOverflowConfig, WindowConfig};
#[cfg(windows)]
use windows::Win32::Foundation::HWND;

use crate::shapes::{Picture, constraints_of, middle_of, monitor_at, theme_of};
use crate::system::{self, work_area};

type Step = Arc<dyn Fn(TaoBuilder) -> TaoBuilder + Send + Sync>;

/// Tauri makes it on any thread, and the library's own belongs to the thread of the windows. So this one keeps what to do
/// with that one.
#[derive(Clone, Default)]
pub struct Builder {
    steps: Vec<Step>,
    #[cfg(target_os = "linux")]
    over: Option<Arc<ThreadGuard<gtk::Window>>>,
    in_the_middle: bool,
    /// How far from the edge of the screen's free part it has to stay.
    margin: Option<Size>,
    theme: Option<Theme>,
    has_icon: bool,
}

impl fmt::Debug for Builder {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("Builder").finish_non_exhaustive()
    }
}

impl Builder {
    fn with(mut self, step: impl Fn(TaoBuilder) -> TaoBuilder + Send + Sync + 'static) -> Self {
        self.steps.push(Arc::new(step));
        self
    }

    /// Only on the thread of the windows.
    pub fn build<E: 'static>(self, target: &EventLoopWindowTarget<E>) -> Result<Window> {
        let mut builder = self
            .steps
            .iter()
            .fold(TaoBuilder::new(), |builder, step| step(builder));
        #[cfg(target_os = "linux")]
        if let Some(over) = &self.over {
            if !over.is_owner() {
                return Err(Error::CreateWindow);
            }
            builder = builder.with_transient_for(over.get_ref());
        }
        let is_placed = self.in_the_middle || self.margin.is_some();
        let monitor = match builder.window.position {
            Some(position) if is_placed => monitor_at(target.available_monitors(), position),
            _ => target.primary_monitor(),
        };
        if let Some(monitor) = monitor.filter(|_| is_placed) {
            let scale = monitor.scale_factor();
            let wanted = builder.window.inner_size;
            let wanted = wanted.unwrap_or_else(|| PhysicalSize::new(800, 600).into());
            let limits = builder.window.inner_size_constraints;
            let mut size = limits.clamp(wanted, scale).to_physical::<u32>(scale);
            if let Some(margin) = self.margin {
                let margin = margin.to_physical::<u32>(scale);
                let free = work_area(&monitor).size;
                size.width = size.width.min(free.width.saturating_sub(margin.width));
                size.height = size.height.min(free.height.saturating_sub(margin.height));
                builder = builder.with_inner_size(size);
            }
            if self.in_the_middle {
                builder = builder.with_position(middle_of(size, &monitor));
            }
        }
        // On the screen it was put on, and not on the first one.
        if let (Some(position), Some(_)) = (builder.window.position, &builder.window.fullscreen)
            && let Some(monitor) = monitor_at(target.available_monitors(), position)
        {
            builder = builder.with_fullscreen(Some(Fullscreen::Borderless(Some(monitor))));
        }
        let position = builder.window.position;
        let window = builder.build(target).map_err(|error| {
            eprintln!("kangentic-app-window: cannot make a window: {error}");
            Error::CreateWindow
        })?;
        system::made(&window, position);
        Ok(window)
    }
}

impl WindowBuilderBase for Builder {}

impl WindowBuilder for Builder {
    fn new() -> Self {
        Self::default().with(system::plain).focused(true)
    }

    fn with_config(config: &WindowConfig) -> Self {
        let limit = |value: Option<f64>| value.map(|value| LogicalUnit::new(value).into());
        let mut window = Self::new()
            .inner_size(config.width, config.height)
            .title(config.title.clone())
            .focused(config.focus)
            .focusable(config.focusable)
            .visible(config.visible)
            .resizable(config.resizable)
            .fullscreen(config.fullscreen)
            .decorations(config.decorations)
            .maximized(config.maximized)
            .always_on_bottom(config.always_on_bottom)
            .always_on_top(config.always_on_top)
            .visible_on_all_workspaces(config.visible_on_all_workspaces)
            .content_protected(config.content_protected)
            .skip_taskbar(config.skip_taskbar)
            .theme(config.theme)
            .closable(config.closable)
            .maximizable(config.maximizable)
            .minimizable(config.minimizable)
            .transparent(config.transparent)
            .inner_size_constraints(WindowSizeConstraints {
                min_width: limit(config.min_width),
                min_height: limit(config.min_height),
                max_width: limit(config.max_width),
                max_height: limit(config.max_height),
            });
        #[cfg(target_os = "macos")]
        {
            window = window
                .hidden_title(config.hidden_title)
                .title_bar_style(config.title_bar_style);
            if let Some(place) = &config.traffic_light_position {
                window = window.traffic_light_position(LogicalPosition::new(place.x, place.y));
            }
        }
        #[cfg(windows)]
        {
            window = window
                .shadow(config.shadow)
                .drag_and_drop(config.drag_drop_enabled);
            if let Some(class) = &config.window_classname {
                window = window.window_classname(class);
            }
        }
        if let Some(color) = config.background_color {
            window = window.background_color(color);
        }
        if let (Some(x), Some(y)) = (config.x, config.y) {
            window = window.position(x, y);
        }
        if config.center {
            window = window.center();
        }
        match &config.prevent_overflow {
            Some(PreventOverflowConfig::Enable(true)) => window.prevent_overflow(),
            Some(PreventOverflowConfig::Margin(margin)) => window.prevent_overflow_with_margin(
                PhysicalSize::new(margin.width, margin.height).into(),
            ),
            _ => window,
        }
    }

    fn center(mut self) -> Self {
        self.in_the_middle = true;
        self
    }

    fn position(self, x: f64, y: f64) -> Self {
        self.with(move |builder| builder.with_position(LogicalPosition::new(x, y)))
    }

    fn inner_size(self, width: f64, height: f64) -> Self {
        self.with(move |builder| builder.with_inner_size(LogicalSize::new(width, height)))
    }

    fn min_inner_size(self, width: f64, height: f64) -> Self {
        self.with(move |builder| builder.with_min_inner_size(LogicalSize::new(width, height)))
    }

    fn max_inner_size(self, width: f64, height: f64) -> Self {
        self.with(move |builder| builder.with_max_inner_size(LogicalSize::new(width, height)))
    }

    fn inner_size_constraints(self, limits: WindowSizeConstraints) -> Self {
        self.with(move |builder| builder.with_inner_size_constraints(constraints_of(limits)))
    }

    fn prevent_overflow(self) -> Self {
        self.prevent_overflow_with_margin(PhysicalSize::new(0, 0).into())
    }

    fn prevent_overflow_with_margin(mut self, margin: Size) -> Self {
        self.margin = Some(margin);
        self
    }

    fn resizable(self, resizable: bool) -> Self {
        self.with(move |builder| builder.with_resizable(resizable))
    }

    fn maximizable(self, maximizable: bool) -> Self {
        self.with(move |builder| builder.with_maximizable(maximizable))
    }

    fn minimizable(self, minimizable: bool) -> Self {
        self.with(move |builder| builder.with_minimizable(minimizable))
    }

    fn closable(self, closable: bool) -> Self {
        self.with(move |builder| builder.with_closable(closable))
    }

    fn title<S: Into<String>>(self, title: S) -> Self {
        let title = title.into();
        self.with(move |builder| builder.with_title(title.clone()))
    }

    fn fullscreen(self, fullscreen: bool) -> Self {
        self.with(move |builder| {
            builder.with_fullscreen(fullscreen.then_some(Fullscreen::Borderless(None)))
        })
    }

    fn focused(self, focused: bool) -> Self {
        self.with(move |builder| builder.with_focused(focused))
    }

    fn focusable(self, focusable: bool) -> Self {
        self.with(move |builder| builder.with_focusable(focusable))
    }

    fn maximized(self, maximized: bool) -> Self {
        self.with(move |builder| builder.with_maximized(maximized))
    }

    fn visible(self, visible: bool) -> Self {
        self.with(move |builder| builder.with_visible(visible))
    }

    fn transparent(self, transparent: bool) -> Self {
        self.with(move |builder| builder.with_transparent(transparent))
    }

    fn decorations(self, decorations: bool) -> Self {
        self.with(move |builder| builder.with_decorations(decorations))
    }

    fn always_on_bottom(self, always_on_bottom: bool) -> Self {
        self.with(move |builder| builder.with_always_on_bottom(always_on_bottom))
    }

    fn always_on_top(self, always_on_top: bool) -> Self {
        self.with(move |builder| builder.with_always_on_top(always_on_top))
    }

    fn visible_on_all_workspaces(self, visible: bool) -> Self {
        self.with(move |builder| builder.with_visible_on_all_workspaces(visible))
    }

    fn content_protected(self, protected: bool) -> Self {
        self.with(move |builder| builder.with_content_protection(protected))
    }

    fn icon(mut self, icon: Icon<'_>) -> Result<Self> {
        let picture = Picture::of(icon)?;
        self.has_icon = true;
        Ok(self.with(move |builder| builder.with_window_icon(picture.icon())))
    }

    fn skip_taskbar(self, skip: bool) -> Self {
        self.with(move |builder| system::skip_taskbar(builder, skip))
    }

    #[cfg(windows)]
    fn window_classname<S: Into<String>>(self, class: S) -> Self {
        let class = class.into();
        self.with(move |builder| builder.with_window_classname(class.clone()))
    }

    #[cfg(windows)]
    fn no_redirection_bitmap(self, without: bool) -> Self {
        self.with(move |builder| builder.with_no_redirection_bitmap(without))
    }

    #[cfg(windows)]
    fn shadow(self, shadow: bool) -> Self {
        self.with(move |builder| builder.with_undecorated_shadow(shadow))
    }

    #[cfg(windows)]
    fn owner(self, owner: HWND) -> Self {
        let owner = owner.0 as isize;
        self.with(move |builder| builder.with_owner_window(owner))
    }

    #[cfg(windows)]
    fn parent(self, parent: HWND) -> Self {
        let parent = parent.0 as isize;
        self.with(move |builder| builder.with_parent_window(parent))
    }

    #[cfg(windows)]
    fn drag_and_drop(self, enabled: bool) -> Self {
        self.with(move |builder| builder.with_drag_and_drop(enabled))
    }

    /// Windows alone has it, as the next one.
    #[cfg(not(windows))]
    fn window_classname<S: Into<String>>(self, _: S) -> Self {
        self
    }

    #[cfg(not(windows))]
    fn no_redirection_bitmap(self, _: bool) -> Self {
        self
    }

    /// The window manager draws it.
    #[cfg(not(windows))]
    fn shadow(self, _: bool) -> Self {
        self
    }

    /// Only on the thread of the windows.
    #[cfg(target_os = "macos")]
    fn parent(self, parent: *mut std::ffi::c_void) -> Self {
        let parent = parent as usize;
        self.with(move |builder| builder.with_parent_window(parent as *mut _))
    }

    #[cfg(target_os = "macos")]
    fn title_bar_style(self, style: TitleBarStyle) -> Self {
        self.with(move |builder| system::title_bar(builder, style))
    }

    #[cfg(target_os = "macos")]
    fn traffic_light_position<P: Into<Position>>(self, position: P) -> Self {
        let position = position.into();
        self.with(move |builder| builder.with_traffic_light_inset(position))
    }

    #[cfg(target_os = "macos")]
    fn hidden_title(self, hidden: bool) -> Self {
        self.with(move |builder| builder.with_title_hidden(hidden))
    }

    /// Windows with the same one become tabs of each other.
    #[cfg(target_os = "macos")]
    fn tabbing_identifier(self, identifier: &str) -> Self {
        let identifier = identifier.to_owned();
        self.with(move |builder| {
            builder
                .with_automatic_window_tabbing(true)
                .with_tabbing_identifier(&identifier)
        })
    }

    /// Only on the thread of the windows, and [`Self::build`] fails after another one called it.
    #[cfg(target_os = "linux")]
    fn transient_for(mut self, over: &impl IsA<gtk::Window>) -> Self {
        self.over = Some(Arc::new(ThreadGuard::new(over.clone().upcast())));
        self
    }

    fn theme(mut self, theme: Option<Theme>) -> Self {
        self.theme = theme;
        self.with(move |builder| builder.with_theme(theme.map(theme_of)))
    }

    fn has_icon(&self) -> bool {
        self.has_icon
    }

    fn get_theme(&self) -> Option<Theme> {
        self.theme
    }

    fn background_color(self, color: Color) -> Self {
        self.with(move |builder| builder.with_background_color(color.into()))
    }
}
