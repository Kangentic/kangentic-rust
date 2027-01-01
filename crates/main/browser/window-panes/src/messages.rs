//! What a page of the app asks about the pages of its Browser panes. In the original its elements do these by themselves.

use std::sync::Arc;
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use image::ImageReader;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_browser_pane::{Pane, still_picture};
use kangentic_browser_sessions::registry::guests::GuestPage as _;
use kangentic_ipc_handlers::register_all::messages::Answers;
use kangentic_ipc_task_lifecycle::app::Failure;
use serde_json::{Value, json};
use tokio::time::timeout;

use super::shown::{ShownPane, ShownPanes};
use kangentic_app_link::pane_messages::{
    ActOnPane, CapturePane, ExpectPane, LoadInPane, OpenPane, PageAct, PaneImage, PaneStill,
    RunInPane, Wheel,
};
use kangentic_window::desktop::Desktop;

/// A page that hangs answers nothing. The pages of the app wait less for what they need sooner.
const PAGE_LIMIT: Duration = Duration::from_secs(30);

/// A picture that comes later than this is of no use, because the app's own dialog is waiting for it.
const STILL_LIMIT: Duration = Duration::from_millis(400);

/// In the words of Electron, for a pane that is gone.
const GONE: &str = "Object has been destroyed";

/// The panes, and which window a page of the app is.
#[derive(Clone)]
pub struct PaneMessages {
    pub panes: Arc<ShownPanes>,
    pub desktop: Desktop,
}

impl PaneMessages {
    fn window_of(&self, page_id: u32) -> Option<u32> {
        (page_id != self.desktop.main_page_id()).then_some(page_id)
    }

    fn pane(&self, page_id: u32, key: u64) -> Result<Arc<ShownPane>, Failure> {
        let pane = self.panes.of_page(self.window_of(page_id), key);
        pane.ok_or_else(|| Failure::from(GONE))
    }
}

pub fn answer(to: &mut impl Answers, part: &PaneMessages) {
    let this = part.clone();
    to.answer(move |page, asked: OpenPane| {
        let this = this.clone();
        Box::pin(async move {
            let window = this.window_of(page.id);
            let opened = this.panes.open(window, asked).await;
            opened.map_err(|error| Failure::from(error.to_string()))
        })
    });
    let this = part.clone();
    to.answer(move |page, asked: ExpectPane| {
        let window = this.window_of(page.id);
        this.panes
            .expect(window, asked.partition, asked.is_expected);
        Box::pin(async { Ok(()) })
    });
    let this = part.clone();
    to.answer(move |page, asked: ActOnPane| {
        let pane = this.pane(page.id, asked.key);
        Box::pin(async move {
            // A page that is gone needs no answer to a click on its toolbar.
            if let Ok(pane) = pane {
                act(&pane, asked.act);
            }
            Ok(())
        })
    });
    let this = part.clone();
    to.answer(move |page, asked: LoadInPane| {
        let pane = this.pane(page.id, asked.key);
        Box::pin(async move { Ok(pane?.page.load(&asked.url).await?) })
    });
    let this = part.clone();
    to.answer(move |page, asked: CapturePane| {
        let pane = this.pane(page.id, asked.key);
        Box::pin(async move { capture(&**pane?.page.pane()).await })
    });
    let this = part.clone();
    to.answer(move |page, asked: PaneStill| {
        let pane = this.pane(page.id, asked.key);
        Box::pin(async move {
            let picture = still_picture(&**pane?.page.pane(), STILL_LIMIT).await;
            // Without one the page shows nothing in its place.
            Ok(picture.ok().map(|png| data_url(&png)))
        })
    });
    let this = part.clone();
    to.answer(move |page, asked: RunInPane| {
        let pane = this.pane(page.id, asked.key);
        Box::pin(async move { run(&**pane?.page.pane(), &asked.script).await })
    });
}

fn data_url(png: &str) -> String {
    format!("data:image/png;base64,{png}")
}

fn act(shown: &ShownPane, act: PageAct) {
    let pane = shown.page.pane();
    match act {
        // It fails only for a page that is gone.
        PageAct::Reload => drop(shown.page.reload()),
        PageAct::Back => drop(pane.go_back()),
        PageAct::Forward => drop(pane.go_forward()),
        // Neither does such a page scroll any more.
        PageAct::Wheel(wheel) => drop(pane.send(None, "Input.dispatchMouseEvent", turned(wheel))),
        PageAct::Zoom(factor) => shown.guest.page.set_zoom_factor(factor),
        PageAct::Focus => drop(pane.focus()),
        PageAct::TabInto { backward } => drop(pane.tab_into(backward)),
        PageAct::Close => shown.close(),
    }
}

fn turned(wheel: Wheel) -> Value {
    // The browser's number for Shift.
    let shift = 8;
    json!({
        "type": "mouseWheel",
        "x": wheel.x,
        "y": wheel.y,
        "deltaX": wheel.delta_x,
        "deltaY": wheel.delta_y,
        "modifiers": if wheel.shift { shift } else { 0 },
    })
}

async fn capture(pane: &dyn Pane) -> Result<PaneImage, Failure> {
    let png = still_picture(pane, PAGE_LIMIT).await?;
    let bytes = STANDARD.decode(&png)?;
    let picture = ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format()?;
    let (width, height) = picture.into_dimensions()?;
    Ok(PaneImage {
        data_url: data_url(&png),
        width: width.into(),
        height: height.into(),
    })
}

/// `executeJavaScript(script)`: the value of the script, or of the promise that it is.
async fn run(pane: &dyn Pane, script: &str) -> Result<Value, Failure> {
    let asked = json!({
        "expression": script,
        "awaitPromise": true,
        "returnByValue": true,
        "userGesture": false,
    });
    let answered = timeout(PAGE_LIMIT, pane.send(None, "Runtime.evaluate", asked)).await;
    // By this name a page of the app tells a wait that is over from a page that refused.
    let mut answered =
        answered.map_err(|_| Caught::named("TimeoutError", "The page did not answer"))??;
    if let Some(thrown) = answered.get("exceptionDetails") {
        let words = thrown
            .pointer("/exception/description")
            .or_else(|| thrown.get("text"))
            .and_then(Value::as_str);
        return Err(words.unwrap_or("Script failed to execute").into());
    }
    let value = answered.pointer_mut("/result/value").map(Value::take);
    Ok(value.unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_turn_with_shift_goes_sideways_in_the_browser() {
        let wheel = Wheel {
            x: 1.0,
            y: 2.0,
            delta_x: 0.0,
            delta_y: 100.0,
            shift: true,
        };
        let sent = turned(wheel);
        assert_eq!(sent["modifiers"], 8);
        assert_eq!(sent["deltaY"], 100.0);
    }
}
