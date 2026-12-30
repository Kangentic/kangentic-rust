//! Every chart of `cases.json`, one at a time, to point at by hand. `examples/original` shows the same with Recharts.

mod cases;
mod charts;

use std::rc::Rc;

use cases::Case;
use charts::AnyChart;
use dioxus::prelude::*;
use kangentic_page::faults::{Faults, provide_faults};
use kangentic_page_counters as _;

const STYLES: &str = "
html, body { height: 100%; margin: 0; font: 14px sans-serif; }
#tools { position: absolute; top: 400px; left: 0; font-size: 9px; }
#tools button { font-size: 9px; padding: 0; }
#frame { position: absolute; top: 60px; left: 80px; }
.tip { padding: 6px 10px; border: 1px solid gray; font-size: 12px; background: Canvas; white-space: nowrap; }
";

fn main() {
    dioxus::launch(Page);
}

#[component]
fn Page() -> Element {
    // A test fails on an error it did not expect, so no chart can tell a fault unseen.
    provide_faults(Faults::new(|part, fault| {
        web_sys::console::error_1(&format!("fault {part} {fault}").into());
    }));
    let known = use_hook(|| {
        cases::all()
            .iter()
            .cloned()
            .map(Rc::new)
            .collect::<Vec<_>>()
    });
    let mut chosen = use_signal(|| None::<Rc<Case>>);
    let mut state = use_signal(|| 0);
    let mut moves = use_signal(|| false);
    let mut lit = use_signal(|| false);
    let mut opened = use_signal(Vec::<String>::new);
    let on_open = use_callback(move |index: usize| opened.write().push(index.to_string()));
    let rows = use_memo(move || chosen().map(|case| (Rc::new(case.rows(state())), case)));
    rsx! {
        style { {STYLES} }
        div { id: "tools",
            for case in known {
                button {
                    key: "{case.name}",
                    onclick: {
                        let case = Rc::clone(&case);
                        move |_| {
                            chosen.set(Some(Rc::clone(&case)));
                            state.set(0);
                            opened.set(Vec::new());
                        }
                    },
                    "{case.name}"
                }
            }
            button { id: "none", onclick: move |_| chosen.set(None), "no chart" }
            button { id: "next", onclick: move |_| state += 1, "next values" }
            button { id: "moves", onclick: move |_| moves.toggle(),
                if moves() { "it moves" } else { "it does not move" }
            }
            button { id: "lit", onclick: move |_| lit.toggle(),
                if lit() { "one is lit" } else { "none is lit" }
            }
        }
        output { id: "opened", {opened.read().join(" ")} }
        for (rows, case) in rows() {
            div {
                id: "frame",
                key: "{case.name}",
                width: "{case.width}px",
                height: "{case.height}px",
                AnyChart { case: Rc::clone(&case), rows, moves: moves(), lit: lit(), on_open }
            }
        }
    }
}
