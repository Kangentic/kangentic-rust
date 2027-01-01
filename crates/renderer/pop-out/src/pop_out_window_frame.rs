use dioxus::prelude::*;
use kangentic_shared_domain::pop_out::pop_out_surface;
use kangentic_shared_types::PopOutKind;
use kangentic_ui_kit::IconData;
use kangentic_ui_kit::icon::{
    ACTIVITY, BRAIN, CHART_COLUMN, FILE_DIFF, GIT_BRANCH, GLOBE, SQUARE_TERMINAL, STICKY_NOTE,
    TERMINAL, WORKFLOW,
};

use super::app::{use_pop_out_app, window_closing};
use super::pop_out_title_bar::PopOutTitleBar;
use kangentic_ui_stores_board::screen::{Screens, use_effect_after_children, use_effect_on};

pub(super) const fn surface_icon(kind: PopOutKind) -> IconData {
    match kind {
        PopOutKind::Stats => CHART_COLUMN,
        PopOutKind::Changes => GIT_BRANCH,
        PopOutKind::Browser => GLOBE,
        PopOutKind::Monitor => ACTIVITY,
        PopOutKind::ChangesFile => FILE_DIFF,
        PopOutKind::KnowledgeGraph => BRAIN,
        PopOutKind::CommandTerminal => SQUARE_TERMINAL,
        PopOutKind::Workflows => WORKFLOW,
        PopOutKind::Shell => TERMINAL,
        PopOutKind::TaskDetail => STICKY_NOTE,
    }
}

/// What every window of its own has around its surface: a title bar, the window's title, and Escape to close.
#[component]
pub fn PopOutWindowFrame(
    kind: PopOutKind,
    title: Option<String>,
    /// The title the system shows, when it is not the one in the title bar.
    document_title: Option<String>,
    /// The surface draws the title bar itself.
    #[props(default)]
    owns_title_bar: bool,
    /// Escape closes the window unless this says otherwise.
    request_close: Option<Callback>,
    children: Element,
) -> Element {
    let app = use_pop_out_app();
    let display_title = title.unwrap_or_else(|| pop_out_surface(kind).title.show());
    let os_title = document_title.unwrap_or_else(|| display_title.clone());
    let page = app.page.clone();
    use_effect_on(os_title, move |title| page.set_title(title));
    // After the listeners of the surface: one that takes Escape has marked the event by then.
    use_effect_after_children(request_close, {
        let app = app.clone();
        move |request_close| {
            let (request_close, window) = (*request_close, app.clone());
            let screens = Screens::here();
            app.page.on_key_down(Box::new(move |press| {
                let _screens = screens.enter();
                // Held down it is one press. What its first one took back is all it does, and it never goes on to close
                // the window.
                if press.key() != "Escape"
                    || press.is_repeat()
                    || press.is_escape_owned_elsewhere()
                    || window.page.has_window_in_a_layer()
                {
                    return;
                }
                match request_close {
                    Some(request_close) => request_close(()),
                    None => window.close_this_window(),
                }
            }))
        }
    });
    let page = app.page.clone();
    use_effect_on((), move |()| {
        let closing = window_closing();
        page.on_before_unload(Box::new(move || closing.mark()))
    });
    rsx! {
        div { class: "h-screen flex flex-col bg-surface",
            if !owns_title_bar {
                PopOutTitleBar { icon: surface_icon(kind), title: display_title }
            }
            div { class: "flex-1 min-h-0 flex flex-col overflow-hidden", {children} }
        }
    }
}
