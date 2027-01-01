//! An agent changed the design guide.

use kangentic_i18n::t;
use kangentic_shared_types::DesignGuideChangedEvent;
use kangentic_ui_stores::toasts::{Callback, NewToast};
use kangentic_ui_stores::window::ToastVariant;

use super::view::agent::open_artifacts_agent_settings::open_artifacts_agent_settings;
use crate::app::ArtifactsApp;

/// Reads the settings again, and says what changed. The main window hears every change.
pub fn receive_design_guide_changed(app: &ArtifactsApp, event: DesignGuideChangedEvent) {
    let loaded = app.configs.load_config();
    let window = app.ids.clone();
    app.start(async move {
        if let Err(error) = loaded.await {
            window.report_failure("settings", "load", &error);
        }
    });
    show_design_guide_toast(app, event);
}

/// The notice alone, for a task in a window of its own. That window reads its settings again as soon as they change.
pub fn show_design_guide_toast(app: &ArtifactsApp, event: DesignGuideChangedEvent) {
    let opens = app.clone();
    app.toasts.add_toast(NewToast {
        on_open: Some(Callback::new(move || open_artifacts_agent_settings(&opens))),
        ..NewToast::timed(
            ToastVariant::Info,
            t!("Design guide updated"),
            event.summary,
        )
    });
}
