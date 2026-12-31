//! The windows beside the main one: `pop-out-window-manager.ts` over the window's program.
//!
//! The core decides which windows there are, and gives each page its number. The window's program makes them
//! (`window_messages.rs`), and says what happens to them.

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;

use kangentic_agent_common::Platform;
use kangentic_config::config::ConfigManager;
use kangentic_ipc_task_handlers::app::PageEvent;
use kangentic_ipc_task_handlers::pop_out::{Desk as Displays, OpenerWindow, PopOutMessages};
use kangentic_pop_out::{
    Display, MessageTarget, NewWindow, OpenContext, PopOutApp, PopOutPage, PopOutServices,
    PopOutWindow, PopOutWindowManager, Rect, SavedBounds, WindowError, WindowEvent, WindowSystem,
    display_matching,
};
use kangentic_program::displays::{as_displays, place, rect};
use kangentic_shared_types::{Number, PopOutKind, ipc};
use kangentic_startup::windows::{
    pop_out_bounds_change, saved_pop_out_bounds, window_background_color,
};
use serde_json::{Value, json};

use crate::desk::Desk;
use crate::dev::IS_DEV;
use crate::messages::MAIN_PAGE;
use crate::outside::LogUntilQuit;
use crate::reports;
use crate::shared::Shared;
use crate::startup::app_program::facts;
use crate::window_arguments::PAGE_ARGUMENT_PREFIX;
use crate::window_messages::{
    BrowserProcess, Desks, Happened, OpenedWindow, Place, WindowAct, WindowCall,
};
use kangentic_window::desktop::Desktop;

/// `popOutWindowManager`, before the main window told it anything.
pub fn manager(desk: &Desk, desktop: &Desktop) -> Rc<PopOutWindowManager> {
    let windows = Rc::new(WindowsOfProgram::new(desktop.clone()));
    let app = AppOfPopOuts {
        windows: Rc::clone(&windows),
        configs: desk.configs.clone(),
    };
    let manager = PopOutWindowManager::new(PopOutServices {
        windows: Rc::clone(&windows) as Rc<dyn WindowSystem>,
        app: Rc::new(app),
        timers: Rc::clone(&desk.timers),
        reports: Arc::new(LogUntilQuit(Arc::clone(&desk.quitting))),
        platform: Platform::current(),
        is_dev_build: IS_DEV,
    });
    let (pushes, link, main) = (
        desk.pushes.clone(),
        desktop.link.clone(),
        desktop.link.clone(),
    );
    let opened_in_background = IS_DEV && facts().launch.in_background;
    let quitting = Arc::clone(&desk.quitting);
    manager.configure(OpenContext {
        dev_server_url: None,
        vite_name: "main_window".to_owned(),
        preload_path: String::new(),
        on_open_set_changed: Box::new(move |keys| {
            pushes.send_to(MAIN_PAGE, ipc::POPOUT_CHANGED, &[json!(keys)]);
        }),
        can_prewarm: Box::new(move || link.standing(None).is_some() && !quitting.is_set()),
        stay_in_background: opened_in_background.then(|| {
            Box::new(move || main.standing(None).is_some_and(|main| main.minimized))
                as Box<dyn Fn() -> bool>
        }),
    });
    let of_events = Rc::downgrade(&manager);
    desktop.on_happened(Rc::new(move |page, what| {
        let Some(page) = page else { return };
        let event = match what {
            Happened::StartedLoading => {
                windows.loading.borrow_mut().insert(page);
                WindowEvent::StartedNavigation {
                    is_main_frame: true,
                    is_same_document: false,
                }
            }
            Happened::Hears => {
                windows.loading.borrow_mut().remove(&page);
                WindowEvent::FinishedLoading
            }
            Happened::Moved => WindowEvent::Moved,
            Happened::Resized => WindowEvent::Resized,
            Happened::Blurred => WindowEvent::Blurred,
            Happened::Closed => {
                windows.loading.borrow_mut().remove(&page);
                WindowEvent::Closed
            }
        };
        if let Some(manager) = of_events.upgrade() {
            manager.window_event(page, event);
        }
    }));
    let of_crashes = Rc::downgrade(&manager);
    desktop.on_crashed(Rc::new(move |gone| {
        if let (Some(page), Some(manager)) = (gone.page, of_crashes.upgrade())
            && gone.what == BrowserProcess::Page
        {
            manager.window_event(page, WindowEvent::RendererGone);
        }
    }));
    manager
}

/// What the pages ask of these windows. It hears from then on which pages went.
pub fn messages(shared: &Shared) -> Rc<PopOutMessages> {
    let messages = Rc::new(PopOutMessages {
        windows: Rc::new(Rc::clone(&shared.pop_outs)),
        desk: Rc::new(WindowsOfProgram::new(shared.desktop.clone())),
        main_window: Rc::new(shared.window.clone()),
        open: Rc::new(shared.projects.open.clone()),
        sessions: Rc::clone(&shared.agents.sessions),
    });
    let (heard, desktop) = (Rc::clone(&messages), shared.desktop.clone());
    shared.desktop.on_happened(Rc::new(move |page, what| {
        if what == Happened::StartedLoading {
            heard.page_event(
                page.unwrap_or_else(|| desktop.main_page_id()),
                PageEvent::Navigated,
            );
        }
    }));
    messages
}

/// The window library, at the other end of the line.
pub struct WindowsOfProgram {
    desktop: Desktop,
    /// The pages that do not hear the core yet.
    loading: Rc<RefCell<HashSet<u32>>>,
}

impl WindowsOfProgram {
    pub fn new(desktop: Desktop) -> Self {
        let loading = Rc::default();
        Self { desktop, loading }
    }

    fn desks(&self) -> Result<Desks, WindowError> {
        let desks = self.desktop.link.ask_now(WindowCall::Displays);
        desks.map_err(|error| WindowError(error.to_string()))
    }
}

impl WindowSystem for WindowsOfProgram {
    fn create(&self, window: NewWindow) -> Result<Rc<dyn PopOutWindow>, WindowError> {
        let link = &self.desktop.link;
        if !link.has_window() {
            return Err(WindowError("no window is open".to_owned()));
        }
        let page = self.desktop.next_page();
        let (width, height) = window.size;
        // Without a place of its own it opens in the middle, and an agent can ask where it is before it says so.
        let (x, y) = window.position.unwrap_or_else(|| {
            let displays = self.displays().unwrap_or_default();
            displays.first().map_or((0.0, 0.0), |display| {
                let area = display.work_area;
                (
                    (area.x + (area.width - width) / 2.0).round(),
                    (area.y + (area.height - height) / 2.0).round(),
                )
            })
        });
        self.loading.borrow_mut().insert(page);
        let mut arguments = window.additional_arguments;
        arguments.push(format!("{PAGE_ARGUMENT_PREFIX}{page}"));
        let opened = OpenedWindow {
            page,
            title: window.title,
            position: window.position,
            size: window.size,
            min_size: (
                f64::from(window.min_size.width),
                f64::from(window.min_size.height),
            ),
            background: window.background_color,
            arguments,
            popup: None,
        };
        link.open_window(
            opened,
            Place {
                x,
                y,
                width,
                height,
            },
        );
        Ok(Rc::new(WindowBeside {
            desktop: self.desktop.clone(),
            page,
            loading: Rc::clone(&self.loading),
        }))
    }

    fn displays(&self) -> Result<Vec<Display>, WindowError> {
        Ok(as_displays(&self.desks()?))
    }

    fn work_area_matching(&self, bounds: Rect) -> Result<Rect, WindowError> {
        let displays = self.displays()?;
        let (_, display) = display_matching(&displays, bounds)
            .ok_or_else(|| WindowError("there is no display".to_owned()))?;
        Ok(display.work_area)
    }

    fn display_platform(&self) -> String {
        self.desks().map(|desks| desks.platform).unwrap_or_default()
    }
}

impl Displays for WindowsOfProgram {
    fn window_of(&self, page_id: u32) -> Option<OpenerWindow> {
        let standing = self.desktop.standing_of(page_id)?;
        Some(OpenerWindow::At(rect(standing.bounds)))
    }

    fn primary_display(&self) -> Rect {
        let displays = self.displays().unwrap_or_default();
        displays
            .first()
            .map_or(rect(Place::default()), |display| display.bounds)
    }
}

/// One window beside the main one.
struct WindowBeside {
    desktop: Desktop,
    page: u32,
    loading: Rc<RefCell<HashSet<u32>>>,
}

impl WindowBeside {
    fn tell(&self, call: WindowCall) {
        if !self.is_destroyed() {
            self.desktop.link.tell(call);
        }
    }

    fn act(&self, act: WindowAct) {
        let page = Some(self.page);
        self.tell(WindowCall::OnWindow { page, act });
    }

    fn put_at(&self, to: Place) {
        let page = self.page;
        self.tell(WindowCall::SetPlace { page, place: to });
        self.desktop.link.placed(page, to);
    }
}

impl MessageTarget for WindowBeside {
    fn is_destroyed(&self) -> bool {
        self.desktop.link.standing(Some(self.page)).is_none()
    }

    fn send(&self, channel: &str, values: &[Value]) {
        self.desktop.send_to(self.page, channel, values);
    }
}

impl PopOutWindow for WindowBeside {
    fn web_contents_id(&self) -> u32 {
        self.page
    }

    fn is_minimized(&self) -> bool {
        let standing = self.desktop.link.standing(Some(self.page));
        standing.is_some_and(|now| now.minimized)
    }

    fn is_maximized(&self) -> bool {
        let standing = self.desktop.link.standing(Some(self.page));
        standing.is_some_and(|now| now.maximized)
    }

    fn restore(&self) {
        self.act(WindowAct::Restore);
    }

    fn focus(&self) {
        self.act(WindowAct::Focus);
    }

    fn show(&self) {
        self.act(WindowAct::Show);
    }

    fn show_inactive(&self) {
        self.act(WindowAct::ShowInactive);
    }

    fn show_minimized_inactive(&self) {
        self.act(WindowAct::ShowMinimized);
    }

    fn maximize(&self) {
        self.act(WindowAct::Maximize);
    }

    /// The window's program gives each window the app's icon.
    fn set_icon(&self, _path: &str) {}

    fn set_title(&self, title: &str) -> Result<(), WindowError> {
        let (page, title) = (self.page, title.to_owned());
        self.tell(WindowCall::SetTitle { page, title });
        Ok(())
    }

    fn set_background_color(&self, color: &str) -> Result<(), WindowError> {
        let (page, color) = (self.page, color.to_owned());
        self.tell(WindowCall::SetBackground { page, color });
        Ok(())
    }

    fn bounds(&self) -> Result<Rect, WindowError> {
        let standing = self.desktop.link.standing(Some(self.page));
        let standing =
            standing.ok_or_else(|| WindowError("Object has been destroyed".to_owned()))?;
        Ok(rect(standing.bounds))
    }

    fn set_bounds(&self, bounds: Rect) -> Result<(), WindowError> {
        self.put_at(place(bounds));
        Ok(())
    }

    fn set_position(&self, x: f64, y: f64) -> Result<(), WindowError> {
        let now = self.bounds()?;
        self.put_at(place(Rect { x, y, ..now }));
        Ok(())
    }

    /// It opens with its page. What happens to it is heard later, from the line.
    fn load(&self, _page: PopOutPage) {}

    fn is_loading_main_frame(&self) -> bool {
        self.loading.borrow().contains(&self.page)
    }

    fn close(&self) {
        self.act(WindowAct::Close);
    }

    fn destroy(&self) {
        self.act(WindowAct::Destroy);
        self.desktop.link.destroyed(self.page);
    }
}

struct AppOfPopOuts {
    windows: Rc<WindowsOfProgram>,
    configs: ConfigManager,
}

impl AppOfPopOuts {
    /// The places and the theme. The original reads them from the file, where its last save already is. Here that save can
    /// still wait for the disk.
    fn saved(&self) -> Option<String> {
        serde_json::to_string(&*self.configs.load()).ok()
    }
}

impl PopOutApp for AppOfPopOuts {
    fn icon_path(&self) -> String {
        String::new()
    }

    fn background_color(&self) -> String {
        let main = self.windows.desktop.link.standing(None);
        let prefers_dark = main.is_some_and(|main| main.dark);
        window_background_color(self.saved().as_deref(), prefers_dark).to_owned()
    }

    fn renderer_index_path(&self, vite_name: &str) -> String {
        vite_name.to_owned()
    }

    fn saved_bounds(&self, kind: PopOutKind) -> Option<SavedBounds> {
        let displays = self.windows.displays().ok()?;
        saved_pop_out_bounds(self.saved().as_deref(), kind, &displays)
    }

    fn save_bounds(&self, kind: PopOutKind, window: &dyn PopOutWindow) {
        // The original keeps the display's number and never reads it.
        let display_at = |bounds| {
            let displays = self.windows.displays()?;
            let number = display_matching(&displays, bounds).map_or(0, |(number, _)| number);
            Ok(Number::from(u32::try_from(number).unwrap_or_default()))
        };
        match pop_out_bounds_change(&self.configs.load(), kind, window, display_at) {
            Ok(Some(change)) => {
                // It is written without anybody waiting for the answer.
                drop(self.configs.save_later(&change));
            }
            Ok(None) => {}
            Err(error) => tracing::error!("[pop-out] The place of {kind} was not saved: {error}"),
        }
    }

    /// Only the start's `Program` gives the windows of a development build an identity of their own.
    fn apply_dev_taskbar_identity(&self, _window: &dyn PopOutWindow) {}

    fn mirror_renderer_console(&self, _window: &dyn PopOutWindow) {}

    /// The browser of the window's program has the menu.
    /// As in `app_program.rs`.
    fn show_text_context_menu(&self, _window: &dyn PopOutWindow, _params: &Value) {}

    fn is_error_reporting_active(&self) -> bool {
        reports::here().is_some_and(|reports| reports.reporting.is_active())
    }

    /// It counts nothing either.
    fn track_pop_out_opened(&self) {}
}

#[cfg(test)]
mod tests {
    use kangentic_pop_out::OpenOptions;

    use super::*;
    use crate::artifacts::design_app::gone::gone;

    // runs-here: it makes the parts that know the agents, and starts none of them.
    #[tokio::test]
    async fn no_window_opens_beside_a_main_one_that_is_gone() {
        let gone = gone().await;
        let windows = &gone.shared.pop_outs;
        let of = json!({ "kind": "browser", "params": { "taskId": "t", "projectId": "p" } });
        let of = serde_json::from_value(of).unwrap();
        let refused = windows.open(of, OpenOptions::default()).err().unwrap();
        assert_eq!(refused.to_string(), "no window is open");
        assert!(windows.list_open_keys().is_empty());
    }
}
