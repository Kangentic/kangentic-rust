//! What the artifacts and the first steps take from the other screens.

use dioxus::prelude::*;
use kangentic_shared_types::{PastedImageCapability, Swimlane};
use kangentic_ui_app::hooks::use_onboarding_progress::{
    build_swimlane_signature, resolve_auto_spawn_lane, use_onboarding_progress,
};
use kangentic_ui_app::hooks::use_terminal::theme::resolve_terminal_background;
use kangentic_ui_artifacts::app::{AgentTerminal, Elsewhere, Storage};
use kangentic_ui_artifacts::guest::GuestPage;
use kangentic_ui_artifacts::onboarding::walkthrough_steps::OnboardingProgress;
use kangentic_ui_stores::Shared;
use kangentic_ui_terminals::context_bar_pill::PILL;
use kangentic_ui_terminals::elapsed_time::ElapsedTime;
use web_sys::HtmlTextAreaElement;

use super::app::Links;
use super::terminals::DrawerTerminal;
use super::to_come::{self, ToCome};

impl Elsewhere for Links {
    fn is_any_overlay_open(&self) -> bool {
        self.app().windows.overlays.is_any_overlay_open()
    }

    // Only the program around the page could tell, and it does not yet.
    fn path_for_file(&self, _: &web_sys::File) -> Option<String> {
        None
    }

    fn guest_page(&self, _: GuestPage) -> Element {
        rsx! {
            ToCome {}
        }
    }

    fn agent_terminal(&self, terminal: AgentTerminal) -> Element {
        let configs = self.app().stores.configs.get();
        let mut agents = configs.agent_list.iter();
        let agent = agents.find(|agent| Some(&agent.name) == terminal.agent_name.as_ref());
        rsx! {
            DrawerTerminal {
                session_id: terminal.session_id,
                shell: terminal.shell,
                paste_image_capability: agent.map(|agent| PastedImageCapability {
                    pasted_image_native_extensions: agent.pasted_image_native_extensions.clone(),
                    pasted_image_reference_template: agent.pasted_image_reference_template.clone(),
                }),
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
        let state = self.app().stores.configs.get();
        resolve_terminal_background(Some(&state.config.terminal.colors)).to_owned()
    }

    fn is_arrival_claimed(&self, session_id: &str) -> bool {
        self.app().around.is_arrival_claimed(session_id)
    }

    fn fit_textarea(&self, area: &HtmlTextAreaElement) {
        to_come::fit_textarea(area);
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
