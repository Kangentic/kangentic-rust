//! Where a dropped file is on this computer. `window_files.rs` of the window answers, and the original asks
//! `webUtils.getPathForFile`, which answers at once.

use futures_channel::oneshot;
use futures_util::future::LocalBoxFuture;
use kangentic_ui_kit::link::ask_window;
use serde_json::json;
use wasm_bindgen::JsCast as _;
use wasm_bindgen_futures::spawn_local;
use web_sys::File;

/// Asks the window's program, which knows the files that were dropped and copied. A browser tells a page only their names.
/// Empty for a file that is on no disk. It asks at once, so that the page may let go of the drop before the answer is there.
pub fn path_for_file(file: &File) -> LocalBoxFuture<'static, String> {
    let event = web_sys::window().map(|window| window.event());
    let is_pasted = event
        .and_then(|event| event.dyn_into::<web_sys::Event>().ok())
        .is_some_and(|event| event.type_() == "paste");
    let given = [
        ("name", json!(file.name())),
        ("size", json!(file.size())),
        ("modified", json!(file.last_modified())),
        ("isPasted", json!(is_pasted)),
    ];
    let (answers, answered) = oneshot::channel();
    // At once, and not when somebody waits for it: the window knows only the last drop.
    spawn_local(async move {
        let path = ask_window("file_path", &given)
            .await
            .unwrap_or_else(|error| {
                tracing::debug!(%error, "the window does not say where a file is");
                String::new()
            });
        // Nobody waits any more when the terminal has gone.
        let _ = answers.send(path);
    });
    Box::pin(async move { answered.await.unwrap_or_default() })
}
