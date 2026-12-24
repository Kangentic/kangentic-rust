//! Trying the portal and the tooltip.

use dioxus::prelude::*;
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::portal::Portal;

#[component]
pub fn Spike() -> Element {
    let mut log = use_signal(Vec::<String>::new);
    let mut rows = use_signal(|| vec![1, 2, 3]);
    let mut shown = use_signal(|| true);
    let mut menu = use_signal(|| false);
    let mut say = move |text: &str| log.write().push(text.to_owned());
    rsx! {
        div { class: "p-10 space-y-4", id: "spike",
            button { id: "add", onclick: move |_| { let next = rows().into_iter().max().unwrap_or_default() + 1; rows.write().push(next); }, "Add" }
            button { id: "insert", onclick: move |_| { let next = rows().into_iter().max().unwrap_or_default() + 1; rows.write().insert(1, next); }, "Insert" }
            button { id: "remove", onclick: move |_| { rows.write().remove(1); }, "Remove" }
            button { id: "toggle", onclick: move |_| shown.toggle(), "Toggle" }
            ul { id: "rows",
                for row in rows() {
                    Tooltip { key: "{row}", label: "Row {row}", detail: "More",
                        draw: move |tip: Vec<Attribute>| rsx! {
                            button { id: "row-{row}", class: "mr-4", onclick: move |_| say("row"), ..tip, "Row {row}" }
                        }
                    }
                }
            }
            if shown() {
                div { id: "outer",
                    Tooltip { label: "Outer",
                        draw: move |tip: Vec<Attribute>| rsx! {
                            div { id: "nest", class: "p-6 bg-surface-raised w-60", ..tip,
                                Tooltip { label: "Inner",
                                    draw: move |tip: Vec<Attribute>| rsx! {
                                        button { id: "inner", "aria-label": "Named", ..tip, "in" }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            div { id: "menu-parent", onclick: move |_| say("parent"),
                button { id: "menu", onclick: move |_| menu.toggle(), "Menu" }
                if menu() {
                    Portal {
                        draw: move |portal: Vec<Attribute>| rsx! {
                            div { id: "menu-body", class: "fixed right-4 top-4 bg-surface-raised p-4", ..portal,
                                span { id: "menu-text", "Plain text" }
                                button { id: "menu-item", onclick: move |_| say("item"), "Item" }
                            }
                        }
                    }
                }
                span { "after" }
            }
            p { id: "log", {log().join(" ")} }
        }
    }
}
