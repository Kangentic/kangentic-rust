//! What a person does in the page of a pane: the two buttons on the side of a mouse, which talk and go back, and that they
//! pressed anything at all, which takes the page back from an agent. The original hears both with Electron's `input-event`.
//! A pane has no such event, so a script in the page tells them.
//!
//! The script lives in a world of its own. The page sees neither it nor the function it tells with, and only a real press
//! counts, so no page can start dictation. A frame of another site has a process of its own, and is not heard.

use kangentic_browser_pane::Pane;
use serde_json::{Value, json};

const WORLD: &str = "app-side-buttons";
const TELL: &str = "tellSideButton";

/// `pointerdown` is heard too, because a page that cancels it gets no `mousedown`. `buttons` says what is held, so the
/// second of the two tells nothing.
///
/// `input` is for any press and any key, and says no more. One in 200 ms is enough: a page stays the agent's for 400 ms after
/// its last call, so a press that counts never hides behind one that does not.
const SCRIPT: &str = r"(() => {
  const sides = [[8, 'back'], [16, 'forward']];
  let held = 0;
  let last = -200;
  const input = (event) => {
    if (!event.isTrusted || event.timeStamp - last < 200) return;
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
  for (const name of ['pointerdown', 'mousedown', 'pointerup', 'mouseup']) addEventListener(name, heard, true);
  for (const name of ['pointerdown', 'mousedown', 'keydown']) addEventListener(name, input, true);
  document.addEventListener('mouseleave', () => now(0));
})()";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Back,
    Forward,
}

/// What a side button did over a page. One that is held comes up when the pointer leaves, or when another page comes: the
/// old one cannot tell any more, and the new one never saw it go down.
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

/// Tells `run` each of them, until the pane is gone or `run` answers false. Call it before the pane loads its first page: the
/// script is in every page that comes after this.
pub fn hear_page_input(
    pane: &dyn Pane,
    mut run: impl FnMut(PageInput) -> bool + Send + 'static,
) -> impl Future<Output = ()> + Send + 'static {
    let events = pane.events(&["Runtime.bindingCalled", "Page.frameNavigated"]);
    let script = json!({ "source": SCRIPT, "worldName": WORLD });
    let binding = json!({ "name": TELL, "executionContextName": WORLD });
    // A browser that refuses one of them leaves the buttons without effect, and nothing else. A script is only run while
    // `Page` is on.
    drop(pane.send(None, "Page.enable", json!({})));
    drop(pane.send(None, "Runtime.addBinding", binding));
    drop(pane.send(None, "Page.addScriptToEvaluateOnNewDocument", script));
    async move {
        // A pane that is gone has none.
        let Ok(mut events) = events.await else { return };
        let mut held = Vec::new();
        while let Some(event) = events.recv().await {
            let told = if &*event.method == "Page.frameNavigated" {
                let is_whole_page = event.params.pointer("/frame/parentId").is_none();
                let gone = if is_whole_page {
                    std::mem::take(&mut held)
                } else {
                    Vec::new()
                };
                let up = |side| PageInput::Side(SidePress { side, is_down: false });
                gone.into_iter().map(up).collect()
            } else {
                Vec::from_iter(PageInput::read(&event.params))
            };
            for input in told {
                if let PageInput::Side(press) = input {
                    held.retain(|side| *side != press.side);
                    if press.is_down {
                        held.push(press.side);
                    }
                }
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
        let told = |name: &str, payload: &str| PageInput::read(&json!({ "name": name, "payload": payload }));
        let press = |side, is_down| Some(PageInput::Side(SidePress { side, is_down }));
        assert_eq!(told(TELL, "down back"), press(Side::Back, true));
        assert_eq!(told(TELL, "up forward"), press(Side::Forward, false));
        assert_eq!(told(TELL, "input"), Some(PageInput::Any));
        assert_eq!(told(TELL, "down left"), None);
        assert_eq!(told(TELL, "down"), None);
        assert_eq!(told("another", "down back"), None);
    }
}
