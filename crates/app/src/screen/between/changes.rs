//! The changes of a task: what `ui-changes` takes from the app, and the throwaway diff of a window that waits.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_diff_editor::compare::Algorithm;
use kangentic_diff_editor::page::{DiffEditor, Event, FindMemory, Options};
use kangentic_diff_editor::tokens::LanguageId;
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_ui_app::app_window::{BrowserStorePage, StorePage as _};
use kangentic_ui_app::browser_page::{BrowserPage, deep_stack};
use kangentic_ui_app::diff_viewer::DiffViewers;
use kangentic_ui_app::error_reporting::ErrorReporting;
use kangentic_ui_changes::app::{ChangesApp, ChangesParts, WindowReports};
use kangentic_ui_changes::diff_content::BrowserImages;
use kangentic_ui_changes::diff_render_options::viewer_theme;
use kangentic_ui_changes_list::outside::Outside;
use kangentic_ui_common::faults::Faults;
use kangentic_ui_common::page::mounted;
use kangentic_ui_hooks::git::use_git_work_state::GitWorkWindow;
use kangentic_ui_kit::link::Core;
use kangentic_ui_stores::Subscription;
use kangentic_ui_stores::config::Configs;
use kangentic_ui_stores_board::screen::Screens;
use kangentic_ui_utils_board::diff_scroll_memory::DiffScrollMemory;
use kangentic_ui_utils_board::renderer_failure::RendererFailures;
use kangentic_ui_utils_text::look::text_measure::mono_font_family;

use super::around::PageAround;
use crate::screen::app::use_app;

/// There is one for the whole page, so that a file keeps its place from one panel to the next.
pub fn changes_app(
    core: Core,
    configs: Configs,
    around: &Rc<PageAround>,
    failures: Rc<RendererFailures>,
    reporting: ErrorReporting,
) -> ChangesApp {
    let viewers = DiffViewers::new(
        reporting.clone(),
        Rc::new(BrowserPage),
        |error| BrowserStorePage.leave_unhandled(error),
        deep_stack,
    );
    ChangesApp::new(ChangesParts {
        core,
        window: around.clone(),
        configs,
        images: Rc::new(BrowserImages),
        scrolls: DiffScrollMemory::default(),
        elsewhere: Rc::new(WindowReports {
            reporting,
            funnel: viewers.errors,
            failures,
        }),
    })
}

impl Outside for PageAround {
    fn on_diff_changed(&self, run: Box<dyn Fn()>) -> Subscription {
        GitWorkWindow::on_diff_changed(self, Box::new(move |_| run()))
    }
}

/// The viewer of `prewarmDiffEditor`: it compares two texts once, and then `on_drawn` takes it away.
#[component]
pub fn WarmDiff(original: &'static str, modified: &'static str, on_drawn: Callback) -> Element {
    let app = use_app();
    let screens = use_hook(Screens::here);
    let faults = use_hook(Faults::here);
    let viewer = use_hook(|| Rc::new(RefCell::new(None::<DiffEditor>)));
    let mount = move |event: MountedEvent| {
        let Some(place) = mounted(&event) else {
            return;
        };
        let options = Options {
            is_side_by_side: true,
            is_inline_when_narrow: true,
            wraps: false,
            ignores_trim_whitespace: true,
            hides_unchanged: false,
            has_sticky_lines: true,
            algorithm: Algorithm::Advanced,
            max_computation_time: 5000.0,
            theme: viewer_theme(&app.stores.configs.get().shown_theme()),
            font_family: mono_font_family("").to_owned(),
        };
        let (screens, reports) = (screens.clone(), Rc::clone(&app.changes.elsewhere));
        let is_drawn = Cell::new(false);
        let faults = faults.clone();
        let told = move |event| match event {
            Event::Compared if !is_drawn.replace(true) => {
                let _screens = screens.enter();
                on_drawn.call(());
            }
            Event::Failed(error) => reports.viewer_failed(&error),
            Event::Fault(fault) => faults.tell("diff_editor", fault.word()),
            _ => {}
        };
        let language = LanguageId::new("plaintext");
        let texts = (original, modified);
        match DiffEditor::mount(
            &place,
            texts,
            language,
            options,
            &FindMemory::default(),
            told,
        ) {
            Ok(editor) => drop(viewer.replace(Some(editor))),
            Err(error) => {
                let error = CaughtError {
                    name: Some("Error".to_owned()),
                    message: error.to_string(),
                    ..CaughtError::default()
                };
                app.changes
                    .elsewhere
                    .report_renderer_failure("pop_out", "prewarm", &error);
                on_drawn.call(());
            }
        }
    };
    rsx! {
        div { style: "width:100%;height:100%", onmounted: mount }
    }
}
