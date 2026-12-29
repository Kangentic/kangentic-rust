//! The picker in a page that can be scrolled, with hidden buttons that a test presses by script. `examples/original/main.tsx`
//! is the library with the same. What the picker tells is written down in `data-told` of the page.

use dioxus::prelude::*;
use kangentic_color_picker::HexColorPicker;
use kangentic_page::page;
use kangentic_page_counters as _;

const STYLES: &str = "
body { margin: 0; width: 2000px; height: 2000px; }
#stage { margin: 40px 60px; width: 260px; }
#stage.gone { display: none; }
.wide { width: 100% !important; }
";

const CONTROLS: [&str; 12] = [
    "red", "short", "green", "grey", "none", "below", "refuse", "away", "one", "two", "gone",
    "shown",
];

fn main() {
    dioxus::launch(Page);
}

fn told(word: &str) {
    let root = page::document().and_then(|document| document.document_element());
    if let Some(root) = root {
        let before = root.get_attribute("data-told").unwrap_or_default();
        // Fails only for a name that is none.
        let _ = root.set_attribute("data-told", &format!("{before}{word}\n"));
    }
}

#[component]
fn Page() -> Element {
    let mut color = use_signal(|| "#3b82f6".to_owned());
    let mut refuses = use_signal(|| false);
    let mut count = use_signal(|| 1);
    let mut stage = use_signal(|| "");
    let mut control = move |name: &str| match name {
        "red" => color.set("#ff0000".to_owned()),
        "short" => color.set("#F00".to_owned()),
        "green" => color.set("#00ff00".to_owned()),
        "grey" => color.set("#808080".to_owned()),
        "none" => color.set("red".to_owned()),
        "below" => color.set("#-1-2-3".to_owned()),
        "refuse" => refuses.toggle(),
        "away" => count.set(0),
        "one" => count.set(1),
        "two" => count.set(2),
        "gone" => stage.set("gone"),
        _ => stage.set(""),
    };
    rsx! {
        style { {STYLES} }
        div { id: "controls", style: "display: none;",
            for name in CONTROLS {
                button { key: "{name}", r#type: "button", id: name, onclick: move |_| control(name) }
            }
        }
        div { id: "stage", class: stage(),
            for index in 0..count() {
                HexColorPicker {
                    key: "{index}",
                    color: color(),
                    class: "wide",
                    onchange: move |hex: String| {
                        told(&hex);
                        if !refuses() {
                            color.set(hex);
                        }
                    },
                }
            }
        }
    }
}
