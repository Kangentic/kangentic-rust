use std::cell::RefCell;
use std::rc::Rc;

use dioxus::prelude::*;

use crate::Tooltip;
use crate::page::{self, SizeWatch, use_element_ref};

#[derive(Debug, Clone, PartialEq, Default)]
pub struct TabItem {
    pub id: String,
    pub label: String,
    pub icon: Option<Element>,
    pub badge: Option<Element>,
}

/// The ids of a tab and of the panel it shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TabIds {
    pub tab_id: String,
    pub panel_id: String,
}

#[must_use]
pub fn tab_ids(id_prefix: &str, tab_id: &str) -> TabIds {
    TabIds {
        tab_id: format!("{id_prefix}-tab-{tab_id}"),
        panel_id: format!("{id_prefix}-panel-{tab_id}"),
    }
}

/// How the row fits when it is narrow.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabsFit {
    /// The tabs that are not picked shrink to their icons, and then the row scrolls.
    IconsThenScroll,
}

/// The tabs as far as they decide the row's width.
type Shape = Vec<(String, String, bool)>;

/// A row of tabs. The caller draws the panel.
#[component]
pub fn Tabs(
    tabs: Vec<TabItem>,
    #[props(into)] selected_id: String,
    onselect: EventHandler<String>,
    #[props(into)] aria_label: String,
    #[props(into)] id_prefix: String,
    /// At the right end of the row.
    trailing: Option<Element>,
    test_id: Option<String>,
    fit: Option<TabsFit>,
) -> Element {
    let list = use_element_ref();
    let mut collapsed = use_signal(|| None::<Shape>);
    // How wide the row is with every name in it.
    let names_width = use_hook(|| Rc::new(RefCell::new(None::<(Shape, i32)>)));
    let watch = use_hook(|| Rc::new(RefCell::new(None::<SizeWatch>)));
    let shape: Shape = tabs
        .iter()
        .map(|tab| (tab.id.clone(), tab.label.clone(), tab.badge.is_some()))
        .collect();
    let icons_only = fit.is_some() && collapsed().as_ref() == Some(&shape);

    let selected = selected_id.clone();
    use_effect({
        let list = list.clone();
        use_reactive!(|fit, shape, icons_only, selected| {
            watch.borrow_mut().take();
            let Some(row) = list.get().filter(|_| fit.is_some()) else {
                return;
            };
            let names_width = Rc::clone(&names_width);
            let measured = row.clone();
            let resized = move || {
                let available = measured.client_width();
                if !icons_only {
                    let needed = measured.scroll_width();
                    *names_width.borrow_mut() = Some((shape.clone(), needed));
                    if needed > available + 1 {
                        collapsed.set(Some(shape.clone()));
                    }
                    return;
                }
                let fits = matches!(&*names_width.borrow(), Some((of, width)) if *of == shape && available >= *width);
                if fits {
                    collapsed.set(None);
                }
            };
            *watch.borrow_mut() = SizeWatch::new(resized);
            if let Some(watch) = &*watch.borrow() {
                watch.watch(&row);
            }
            if icons_only && row.scroll_width() > row.client_width() {
                let picked = page::all_in(&row, ":scope > [role=\"tab\"][aria-selected=\"true\"]");
                if let Some(picked) = picked.first() {
                    page::scroll_to_nearest(picked);
                }
            }
            // The row is measured again for another tab, because the picked one is wider.
            let _ = selected;
        })
    });

    let ids: Vec<String> = tabs.iter().map(|tab| tab.id.clone()).collect();
    let current = tabs.iter().position(|tab| tab.id == selected_id);
    let keydown = {
        let list = list.clone();
        move |event: KeyboardEvent| {
            let count = ids.len();
            let next = match event.key() {
                Key::ArrowRight => current.map_or(0, |current| current + 1) % count.max(1),
                Key::ArrowLeft => current.map_or(count.saturating_sub(2), |current| {
                    (current + count - 1) % count
                }),
                Key::Home => 0,
                Key::End => count.saturating_sub(1),
                _ => return,
            };
            event.prevent_default();
            let Some(id) = ids.get(next) else {
                return;
            };
            onselect.call(id.clone());
            let buttons = list
                .get()
                .map(|list| page::all_in(&list, ":scope > [role=\"tab\"]"));
            if let Some(button) = buttons.and_then(|buttons| buttons.get(next).cloned()) {
                page::focus(&button);
            }
        }
    };
    let list_class = match (fit, icons_only) {
        (None, _) => "flex h-full items-stretch gap-0.5",
        (Some(_), true) => {
            "flex h-full min-w-0 flex-1 items-stretch gap-0.5 overflow-x-auto [scrollbar-width:none]"
        }
        (Some(_), false) => "flex h-full min-w-0 flex-1 items-stretch gap-0.5 overflow-hidden",
    };
    rsx! {
        div {
            class: "flex h-10 flex-shrink-0 items-center gap-0.5 border-b border-edge pl-2 pr-2.5",
            "data-testid": test_id.clone(),
            div {
                onmounted: move |event| list.keep(&event),
                role: "tablist",
                "aria-label": aria_label,
                class: list_class,
                onkeydown: keydown,
                "data-fit-icons-only": fit.map(|_| icons_only.to_string()),
                for tab in tabs {
                    Tab {
                        key: "{tab.id}",
                        selected: tab.id == selected_id,
                        ids: tab_ids(&id_prefix, &tab.id),
                        test_id: test_id.as_ref().map(|test_id| format!("{test_id}-{}", tab.id)),
                        icon_alone: icons_only && tab.id != selected_id && tab.icon.is_some(),
                        tab,
                        onselect,
                    }
                }
            }
            if let Some(trailing) = trailing {
                div { class: "ml-auto flex items-center", {trailing} }
            }
        }
    }
}

#[component]
fn Tab(
    tab: TabItem,
    selected: bool,
    icon_alone: bool,
    ids: TabIds,
    test_id: Option<String>,
    onselect: EventHandler<String>,
) -> Element {
    let padding = if icon_alone { "px-2.5" } else { "px-3" };
    let look = if selected {
        "border-accent font-semibold text-fg"
    } else {
        "border-transparent text-fg-muted hover:text-fg-secondary"
    };
    let class = format!(
        "flex flex-shrink-0 items-center gap-[7px] whitespace-nowrap border-b-2 pt-0.5 text-[13px] transition-colors focus:outline-none focus-visible:ring-1 focus-visible:ring-inset focus-visible:ring-accent {padding} {look}"
    );
    rsx! {
        Tooltip {
            label: if icon_alone { tab.label.clone() } else { String::new() },
            draw: move |tip: Vec<Attribute>| {
                let id = tab.id.clone();
                rsx! {
                    button {
                        r#type: "button",
                        role: "tab",
                        id: ids.tab_id.clone(),
                        "aria-selected": "{selected}",
                        "aria-controls": ids.panel_id.clone(),
                        "aria-label": icon_alone.then(|| tab.label.clone()),
                        tabindex: if selected { "0" } else { "-1" },
                        onclick: move |_| onselect.call(id.clone()),
                        class: class.clone(),
                        "data-testid": test_id.clone(),
                        ..tip,
                        {tab.icon.clone()}
                        if !icon_alone {
                            {tab.label.clone()}
                            {tab.badge.clone()}
                        }
                    }
                }
            },
        }
    }
}
