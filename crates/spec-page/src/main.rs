//! See the head of `lib.rs`.

#[cfg(target_family = "wasm")]
mod page {
    use base64::Engine as _;
    use base64::engine::general_purpose::STANDARD;
    use dioxus::prelude::*;
    use js_sys::{Array, Function, JSON, Reflect};
    use kangentic_app::{COMPUTER_ARGUMENT_PREFIX, Root, WINDOW_ARGUMENTS, launch, use_page_stores, use_resize_in_progress};
    use kangentic_shared_domain::i18n::LOCALE_ARGUMENT_PREFIX;
    use kangentic_shared_domain::pop_out::{POPOUT_ARG_PREFIX, POPOUT_WARM_ARG_PREFIX};
    use kangentic_spec_page::on_window;
    use kangentic_spec_page::page_stores::PageStores;
    use kangentic_ui_app::app_window::AppStores;
    use wasm_bindgen::{JsCast as _, JsValue};

    fn stores(page: &AppStores) -> PageStores {
        PageStores {
            board: page.board.clone(),
            backlog: page.backlog.clone(),
            configs: page.configs.clone(),
            projects: page.projects.clone(),
            replica: page.replica.clone(),
            sessions: page.sessions.clone(),
            pop_outs: page.pop_outs.clone(),
            toasts: page.toasts.clone(),
            workflows: page.workflows.clone(),
            workflows_page: page.workflows_page.clone(),
            windows: page.window.parts.windows.clone(),
            monitor: page.monitor.clone(),
            usage_dashboard: page.usage_dashboard.clone(),
            knowledge_graph: page.knowledge_graph.clone(),
            dictation: page.dictation.clone(),
            announcements: page.announcements.clone(),
            accounts: page.accounts.clone(),
        }
    }

    #[component]
    pub fn SpecRoot() -> Element {
        rsx! {
            Root {}
            Stores {}
        }
    }

    /// Drawn after the root, which makes the stores.
    #[component]
    fn Stores() -> Element {
        let page = use_page_stores();
        let is_resizing = use_resize_in_progress();
        use_hook(|| on_window::show(&stores(&page), &page.window.parts.failures, is_resizing));
        rsx! {}
    }

    /// What `window.electronAPI[group]` has under a name, and what it answers when that is a function.
    fn said(group: &str, name: &str) -> Option<JsValue> {
        let window = JsValue::from(web_sys::window()?);
        let api = Reflect::get(&window, &"electronAPI".into()).ok()?;
        let group = Reflect::get(&api, &group.into()).ok()?;
        let member = Reflect::get(&group, &name.into()).ok()?;
        match member.dyn_ref::<Function>() {
            Some(function) => function.call0(&group).ok(),
            None => Some(member),
        }
    }

    /// `window.electronAPI[name]`, for a text that stands beside the groups.
    fn text_of_api(name: &str) -> Option<String> {
        let window = JsValue::from(web_sys::window()?);
        let api = Reflect::get(&window, &"electronAPI".into()).ok()?;
        Reflect::get(&api, &name.into()).ok()?.as_string()
    }

    /// A spec sets on the mock what this window is. The main process of the original writes the same as arguments.
    fn window_arguments() -> Vec<String> {
        let descriptor = said("popOut", "getDescriptor").filter(JsValue::is_object);
        let descriptor = descriptor.and_then(|descriptor| JSON::stringify(&descriptor).ok());
        let warm_kind = said("popOut", "warmKind").and_then(|kind| kind.as_string());
        let locale = said("language", "getBootLocale").and_then(|locale| locale.as_string());
        let computer = text_of_api("platform").zip(text_of_api("arch"));
        let after = |prefix: &str, value: Option<String>| value.map(|value| format!("{prefix}{value}"));
        [
            after(
                POPOUT_ARG_PREFIX,
                descriptor.map(|text| STANDARD.encode(String::from(text))),
            ),
            after(POPOUT_WARM_ARG_PREFIX, warm_kind),
            after(LOCALE_ARGUMENT_PREFIX, locale),
            after(
                COMPUTER_ARGUMENT_PREFIX,
                computer.map(|(platform, arch)| format!("{platform}-{arch}")),
            ),
        ]
        .into_iter()
        .flatten()
        .collect()
    }

    pub fn start() {
        kangentic_ui_kit::make_room_for_patches();
        if let Some(window) = web_sys::window() {
            let arguments: Array = window_arguments().into_iter().map(JsValue::from).collect();
            // A plain window takes any new name.
            let _ = Reflect::set(&window, &WINDOW_ARGUMENTS.into(), &arguments);
        }
        launch(SpecRoot);
    }
}

#[cfg(target_family = "wasm")]
fn main() {
    page::start();
}

#[cfg(not(target_family = "wasm"))]
fn main() {
    println!("This is a page. Play it with: node scripts/port-spec.mjs <group>");
}
