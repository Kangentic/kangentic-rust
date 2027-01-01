//! What the artifacts and the first steps take from the other screens.

use dioxus::prelude::*;
use futures_util::future::LocalBoxFuture;
use kangentic_shared_types::{Number, Swimlane};
use kangentic_ui_app::hooks::use_onboarding_progress::{
    build_swimlane_signature, resolve_auto_spawn_lane, use_onboarding_progress,
};
use kangentic_ui_app::hooks::use_terminal::theme::resolve_terminal_background;
use kangentic_ui_artifacts::app::{AgentTerminal, Elsewhere, Storage};
use kangentic_ui_artifacts::guest::GuestPage;
use kangentic_ui_artifacts::onboarding::walkthrough_steps::OnboardingProgress;
use kangentic_ui_changes::line_comment_field;
use kangentic_ui_stores::{Shared, Subscription};
use kangentic_ui_stores_board::screen::ask;
use kangentic_ui_terminal::context_bar::context_bar_pill::PILL;
use kangentic_ui_terminal::context_bar::elapsed_time::ElapsedTime;
use kangentic_window_api::messages::local_artifacts::{
    OnImportProgress, OnLiveLinkEscape, OnSettingsRequested,
};
use wasm_bindgen_futures::spawn_local;
use web_sys::HtmlTextAreaElement;

use super::pop_out::CONFIG;
use super::terminals::{DrawerTerminal, image_paste};
use crate::pane_messages::ExpectPane;
use crate::screen::app::{App, Links};
use crate::screen::desktop::file_paths::path_for_file;
use crate::screen::guest_page::GuestPageView;

impl Elsewhere for Links {
    fn is_any_overlay_open(&self) -> bool {
        self.app().windows.overlays.is_any_overlay_open()
    }

    fn path_for_file(&self, file: &web_sys::File) -> LocalBoxFuture<'static, String> {
        path_for_file(file)
    }

    fn on_live_link_escape(&self, run: Box<dyn Fn(Number)>) -> Subscription {
        let windows = &self.app().windows;
        windows.hear(move |push: OnLiveLinkEscape| run(push.web_contents_id))
    }

    fn on_settings_requested(&self, run: Box<dyn Fn()>) -> Subscription {
        self.app().windows.hear(move |_: OnSettingsRequested| run())
    }

    fn guest_page(&self, page: GuestPage) -> Element {
        rsx! {
            GuestPageView { page }
        }
    }

    fn expect_guest_page(&self, partition: &'static str) -> Subscription {
        let core = self.app().core.clone();
        let tell = move |is_expected| {
            let partition = partition.to_owned();
            // A page that is not made ahead is made when it is drawn.
            drop(ask(
                &core,
                spawn_local,
                ExpectPane {
                    partition,
                    is_expected,
                },
            ));
        };
        tell(true);
        Subscription::new(move || tell(false))
    }

    fn agent_terminal(&self, terminal: AgentTerminal) -> Element {
        let configs = CONFIG.read();
        let mut agents = configs.agent_list.iter();
        let agent = agents.find(|agent| Some(&agent.name) == terminal.agent_name.as_ref());
        rsx! {
            DrawerTerminal {
                session_id: terminal.session_id,
                shell: terminal.shell,
                paste_image_capability: image_paste(agent),
            }
        }
    }

    fn elapsed_time(&self, started_at: String) -> Element {
        rsx! {
            ElapsedTime { started_at }
        }
    }

    fn pill_class(&self) -> &'static str {
        PILL
    }

    fn terminal_background(&self) -> String {
        let colors = &CONFIG.read().config.terminal.colors;
        resolve_terminal_background(Some(colors)).to_owned()
    }

    fn is_arrival_claimed(&self, session_id: &str) -> bool {
        self.app().around.is_arrival_claimed(session_id)
    }

    fn fit_textarea(&self, area: &HtmlTextAreaElement) {
        line_comment_field::fit_textarea(area);
    }

    fn use_onboarding_progress(&self) -> OnboardingProgress {
        use kangentic_shared_types::OnboardingStepKey as Step;
        let progress = use_onboarding_progress();
        OnboardingProgress::of(|step| match step {
            Step::DefaultsChosen => progress.defaults_chosen,
            Step::BoardShaped => progress.board_shaped,
            Step::TaskCreated => progress.task_created,
            Step::DraggedToAutoSpawnLane => progress.dragged_to_auto_spawn_lane,
            Step::TaskDetailOpened => progress.task_detail_opened,
        })
    }

    fn auto_spawn_lane(&self, swimlanes: &[Shared<Swimlane>]) -> Option<Shared<Swimlane>> {
        resolve_auto_spawn_lane(swimlanes)
    }

    fn swimlane_signature(&self, swimlanes: &[Shared<Swimlane>]) -> String {
        build_swimlane_signature(swimlanes)
    }
}

/// How much of a dropped file is in. The original follows it while one import runs, and the store finds the import
/// by its id.
pub fn follow_imports(app: &App) -> Subscription {
    let artifacts = app.stores.local_artifacts.clone();
    app.windows.hear(move |push: OnImportProgress| {
        artifacts.set(|state| state.apply_import_progress(&push.progress));
    })
}

/// The page's `localStorage`.
pub struct PageStorage;

impl Storage for PageStorage {
    fn read(&self, key: &str) -> Option<String> {
        let storage = web_sys::window()?.local_storage().ok()??;
        storage.get_item(key).ok()?
    }

    fn write(&self, key: &str, value: &str) {
        let storage = web_sys::window().and_then(|window| window.local_storage().ok()?);
        if let Some(storage) = storage {
            // A full or forbidden storage loses the value, as the trait says.
            let _ = storage.set_item(key, value);
        }
    }
}
