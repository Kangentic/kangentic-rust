//! What a person does in the page of a pane: the two buttons on the side of a mouse, which talk and go back, and that they
//! pressed anything at all, which takes the page back from an agent. The original hears both with Electron's `input-event`.
//! A pane has no such event, so a script in the page tells them.
//!
//! The script lives in a world of its own. The page sees neither it nor the function it tells with, and only a real press
//! counts, so no page can start dictation. A frame of another site has a process of its own, and is not heard.
//!
//! The browser takes the function into a new document only while `Runtime` is on, and it is on only while an agent has the
//! page. So each new document is given it here. A frame without an address keeps its first document and never navigates, so a
//! new frame counts as one too. `document.open()` takes every listener off a document, so the script runs in it once more.

use std::sync::Arc;

use kangentic_browser_pane::Pane;
use serde_json::{Value, json};

const WORLD: &str = "app-side-buttons";
const TELL: &str = "tellSideButton";

/// `pointerdown` is heard too, because a page that cancels it gets no `mousedown`. `buttons` says what is held, so the
/// second of the two tells nothing.
///
/// `input` is for any press and any key, and says no more. One press is a `pointerdown` and a `mousedown` of the same time, and
/// is told once. A key that stays down is told every 200 ms.
///
/// It can run twice in one document, and the second run takes the place of the first.
const SCRIPT: &str = r"(() => {
  globalThis.hearing?.abort();
  globalThis.hearing = new AbortController();
  const { signal } = globalThis.hearing;
  const sides = [[8, 'back'], [16, 'forward']];
  let held = 0;
  let last = -200;
  const input = (event) => {
    if (!event.isTrusted || event.timeStamp === last || (event.repeat && event.timeStamp - last < 200)) return;
    last = event.timeStamp;
    tellSideButton('input');
  };
  const now = (buttons) => {
    for (const [bit, name] of sides) {
      if ((buttons & bit) !== (held & bit)) tellSideButton((buttons & bit ? 'down ' : 'up ') + name);
    }
    held = buttons & 24;
  };
  const heard = (event) => { if (event.isTrusted) now(event.buttons); };
  for (const name of ['pointerdown', 'mousedown', 'pointerup', 'mouseup']) addEventListener(name, heard, { capture: true, signal });
  for (const name of ['pointerdown', 'mousedown', 'keydown']) addEventListener(name, input, { capture: true, signal });
  document.addEventListener('mouseleave', (event) => { if (event.isTrusted) now(0); }, { signal });
})()";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Back,
    Forward,
}

/// What a side button did over a page. One that is held comes up when the pointer leaves, as in the original, and when another
/// page comes, where the original waits for the button. The old page cannot tell any more, and the new one never saw it go
/// down, so the microphone would stay open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SidePress {
    pub side: Side,
    pub is_down: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PageInput {
    Side(SidePress),
    /// Any button or key went down, a side button too.
    Any,
}

impl PageInput {
    fn read(params: &Value) -> Option<Self> {
        if params["name"] != TELL {
            return None;
        }
        let payload = params["payload"].as_str()?;
        if payload == "input" {
            return Some(Self::Any);
        }
        let (phase, side) = payload.split_once(' ')?;
        Some(Self::Side(SidePress {
            side: match side {
                "back" => Side::Back,
                "forward" => Side::Forward,
                _ => return None,
            },
            is_down: phase == "down",
        }))
    }
}

/// The side buttons that are down over a page.
#[derive(Default)]
struct Held(Vec<Side>);

impl Held {
    /// What an event of the pane says that somebody did.
    fn hear(&mut self, method: &str, params: &Value) -> Vec<PageInput> {
        if method == "Page.frameAttached" {
            return Vec::new();
        }
        // A page that is opened to be written anew has lost what it knew of the buttons too.
        if matches!(method, "Page.frameNavigated" | "Page.documentOpened") {
            if params.pointer("/frame/parentId").is_some() {
                return Vec::new();
            }
            let up = |side| {
                PageInput::Side(SidePress {
                    side,
                    is_down: false,
                })
            };
            return self.0.drain(..).map(up).collect();
        }
        let told = PageInput::read(params);
        if let Some(PageInput::Side(press)) = told {
            self.0.retain(|side| *side != press.side);
            if press.is_down {
                self.0.push(press.side);
            }
        }
        told.into_iter().collect()
    }
}

/// Gives the function that the script tells with to the documents that are there now.
fn give_function(pane: &dyn Pane) {
    let binding = json!({ "name": TELL, "executionContextName": WORLD });
    // A browser that refuses it leaves the buttons without effect, and nothing else.
    drop(pane.send(None, "Runtime.addBinding", binding));
}

/// Runs the script in a document that was opened to be written anew.
fn hear_again(pane: &Arc<dyn Pane>, params: &Value) -> impl Future<Output = ()> + Send + use<> {
    // The browser gives the world it has by this name in the frame.
    let world = json!({ "frameId": params["frame"]["id"], "worldName": WORLD });
    let world = pane.send(None, "Page.createIsolatedWorld", world);
    // Whoever waits for the page must not keep it open.
    let pane = Arc::downgrade(pane);
    async move {
        // A frame that is gone has none, and nobody presses in it.
        let Ok(world) = world.await else { return };
        let script = json!({ "expression": SCRIPT, "contextId": world["executionContextId"] });
        if let Some(pane) = pane.upgrade() {
            // Refused, the buttons stay without effect in this document, and nothing else.
            drop(pane.send(None, "Runtime.evaluate", script));
        }
    }
}

/// Tells `run` each of them, until the pane is gone or `run` answers false. Call it before the pane loads its first page: the
/// script is in every page that comes after this.
pub fn hear_page_input(
    pane: &Arc<dyn Pane>,
    mut run: impl FnMut(PageInput) -> bool + Send + 'static,
) -> impl Future<Output = ()> + Send + 'static {
    let events = pane.events(&[
        "Runtime.bindingCalled",
        "Page.frameNavigated",
        "Page.frameAttached",
        "Page.documentOpened",
    ]);
    let script = json!({ "source": SCRIPT, "worldName": WORLD });
    // A browser that refuses one of them leaves the buttons without effect, and nothing else. A script is only run while
    // `Page` is on.
    drop(pane.send(None, "Page.enable", json!({})));
    give_function(&**pane);
    // Refused, it is as above.
    drop(pane.send(None, "Page.addScriptToEvaluateOnNewDocument", script));
    // Whoever waits for the page's events must not keep it open.
    let pane = Arc::downgrade(pane);
    async move {
        // A pane that is gone has none.
        let Ok(mut events) = events.await else { return };
        let mut held = Held::default();
        while let Some(event) = events.recv().await {
            // A frame has its own document too.
            if matches!(&*event.method, "Page.frameNavigated" | "Page.frameAttached")
                && let Some(pane) = pane.upgrade()
            {
                give_function(&*pane);
            }
            if &*event.method == "Page.documentOpened"
                && let Some(pane) = pane.upgrade()
            {
                // On its own: a page that does not answer must not keep the next press from being heard.
                tokio::spawn(hear_again(&pane, &event.params));
            }
            for input in held.hear(&event.method, &event.params) {
                if !run(input) {
                    return;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_only_its_own_message() {
        let told = |name: &str, payload: &str| {
            PageInput::read(&json!({ "name": name, "payload": payload }))
        };
        let press = |side, is_down| Some(PageInput::Side(SidePress { side, is_down }));
        assert_eq!(told(TELL, "down back"), press(Side::Back, true));
        assert_eq!(told(TELL, "up forward"), press(Side::Forward, false));
        assert_eq!(told(TELL, "input"), Some(PageInput::Any));
        assert_eq!(told(TELL, "down left"), None);
        assert_eq!(told(TELL, "down"), None);
        assert_eq!(told("another", "down back"), None);
    }

    #[test]
    fn a_held_button_comes_up_with_another_page_and_not_with_a_frame() {
        let press = |side, is_down| PageInput::Side(SidePress { side, is_down });
        let mut held = Held::default();
        let tell = |held: &mut Held, payload: &str| {
            held.hear(
                "Runtime.bindingCalled",
                &json!({ "name": TELL, "payload": payload }),
            )
        };
        let page = json!({ "frame": { "id": "1" } });
        let frame = json!({ "frame": { "id": "2", "parentId": "1" } });
        assert_eq!(tell(&mut held, "down back"), [press(Side::Back, true)]);
        assert_eq!(
            tell(&mut held, "down forward"),
            [press(Side::Forward, true)]
        );
        assert_eq!(tell(&mut held, "up back"), [press(Side::Back, false)]);
        assert_eq!(held.hear("Page.frameNavigated", &frame), []);
        assert_eq!(
            held.hear("Page.frameNavigated", &page),
            [press(Side::Forward, false)]
        );
        assert_eq!(held.hear("Page.frameNavigated", &page), []);
        assert_eq!(
            held.hear("Page.frameAttached", &json!({ "frameId": "3" })),
            []
        );
        tell(&mut held, "down back");
        assert_eq!(held.hear("Page.documentOpened", &frame), []);
        assert_eq!(
            held.hear("Page.documentOpened", &page),
            [press(Side::Back, false)]
        );
    }

    #[test]
    fn a_held_button_stays_down_while_other_things_happen() {
        let mut held = Held::default();
        let mut tell = |name: &str, payload: &str| {
            held.hear(
                "Runtime.bindingCalled",
                &json!({ "name": name, "payload": payload }),
            )
        };
        tell(TELL, "down back");
        assert_eq!(tell(TELL, "input"), [PageInput::Any]);
        assert_eq!(tell("another", "up back"), []);
        let page = json!({ "frame": { "id": "1" } });
        let up = PageInput::Side(SidePress {
            side: Side::Back,
            is_down: false,
        });
        assert_eq!(held.hear("Page.frameNavigated", &page), [up]);
    }
}
