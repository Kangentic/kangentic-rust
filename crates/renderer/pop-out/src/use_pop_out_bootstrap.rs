//! What every window does as it starts. The original also loads its stores again after a live update of the
//! code. Here a live update keeps them.

use kangentic_artifact_viewer::bridge::messages::{config, gpu_health};
use kangentic_shared_types::PopOutDescriptor;

use super::app::{PopOutApp, use_pop_out_app};
use super::surface_registry;
use kangentic_ui_stores_board::screen::{Life, use_effect_after_children};

pub(super) fn reload_config(app: &PopOutApp) {
    let loaded = app.stores.load_config();
    let window = app.clone();
    drop(app.start(async move {
        if let Err(error) = loaded.await {
            tracing::error!(error = error.message, "the config could not be loaded");
            window.report("config", &error);
        }
    }));
}

/// Keeps the settings as they are in the file.
pub(super) fn follow_config(app: &PopOutApp, life: &Life) {
    reload_config(app);
    let window = app.clone();
    app.hear(life, move |_: config::OnChanged| reload_config(&window));
}

fn load_terminal_graphics_support(app: &PopOutApp) {
    let status = app.ask(gpu_health::ReadStatus {});
    let window = app.clone();
    drop(app.start(async move {
        match status.await {
            Ok(status) => window.webgl.set_graphics_support(&status),
            Err(error) => tracing::warn!(
                error = error.message,
                "the graphics status could not be read"
            ),
        }
    }));
}

/// Starts the stores a window of this kind needs, once.
pub(super) fn use_pop_out_bootstrap(descriptor: &PopOutDescriptor) {
    let app = use_pop_out_app();
    let descriptor = descriptor.clone();
    use_effect_after_children((), move |()| {
        let life = Life::default();
        follow_config(&app, &life);
        load_terminal_graphics_support(&app);
        surface_registry::bootstrap(&app, &descriptor, &life);
        life.end_on_drop()
    });
}
