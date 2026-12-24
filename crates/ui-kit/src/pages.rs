//! Example pages: one screen on its own, with made-up data and a fake core.
//!
//! A screen crate lists its pages, and `cargo run -p kangentic-app -- live --pages <crate>` shows them
//! with live updates. The rest of the app does not have to exist for that.

use dioxus::prelude::*;

use crate::Styles;

/// One example page.
#[derive(Clone, Copy)]
pub struct Page {
    /// Its address, after `?page=`. Small letters and dashes.
    pub name: &'static str,
    pub show: fn() -> Element,
}

/// Shows the page the address names, or a list of them all.
#[component]
pub fn Pages(pages: ReadSignal<Vec<Page>>) -> Element {
    let name = use_hook(address);
    use_hook(dress_body);
    let pages = pages.read();
    let shown = match pages.iter().find(|page| page.name == name) {
        Some(page) => {
            let Page { show: Show, .. } = *page;
            rsx! { Show {} }
        }
        None => rsx! {
            ul { class: "p-4 space-y-1 text-sm text-fg",
                for page in pages.iter() {
                    li {
                        a {
                            class: "text-accent-fg underline",
                            href: "?page={page.name}",
                            {page.name}
                        }
                    }
                }
            }
        },
    };
    rsx! {
        Styles {}
        {shown}
    }
}

/// Gives the page the classes the app's own page has.
fn dress_body() {
    let body = web_sys::window().and_then(|window| window.document()?.body());
    if let Some(body) = body {
        body.set_class_name("bg-surface text-fg overflow-hidden");
    }
}

/// `?page=<name>` of the address, or nothing.
fn address() -> String {
    let search = web_sys::window().and_then(|window| window.location().search().ok());
    let search = search.unwrap_or_default();
    search
        .trim_start_matches('?')
        .split('&')
        .find_map(|part| part.strip_prefix("page="))
        .unwrap_or_default()
        .to_owned()
}
