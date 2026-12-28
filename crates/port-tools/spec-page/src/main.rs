//! See the head of `lib.rs`.

#[cfg(target_family = "wasm")]
mod page {
    use base64::Engine as _;
    use base64::engine::general_purpose::STANDARD;
    use dioxus::prelude::*;
    use js_sys::{Array, Function, JSON, Object, Reflect};
    use kangentic_app::{
        COMPUTER_ARGUMENT_PREFIX, PageTerminals, Root, WINDOW_ARGUMENTS, launch, use_page_stores,
        use_page_terminals,
    };
    use kangentic_shared_domain::i18n::LOCALE_ARGUMENT_PREFIX;
    use kangentic_shared_domain::pop_out::{POPOUT_ARG_PREFIX, POPOUT_WARM_ARG_PREFIX};
    use kangentic_spec_page::on_window;
    use kangentic_spec_page::page_stores::PageStores;
    use kangentic_ui_app::app_window::AppStores;
    use kangentic_ui_stores::project_cache::ProjectCache;
    use serde::Serialize;
    use wasm_bindgen::{JsCast as _, JsValue, closure::Closure};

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
        let terminals = use_page_terminals();
        use_hook(|| {
            let modules = test_modules(terminals, page.configs.project_cache().clone());
            on_window::show(&stores(&page), &modules, &page);
        });
        rsx! {}
    }

    /// A plain object, which takes any new name.
    fn object<const COUNT: usize>(members: [(&str, JsValue); COUNT]) -> Object {
        let object = Object::new();
        for (name, member) in members {
            let _ = Reflect::set(&object, &name.into(), &member);
        }
        object
    }

    fn told<T: Serialize>(value: &T) -> JsValue {
        let text = serde_json::to_string(value).unwrap_or_default();
        JSON::parse(&text).unwrap_or(JsValue::NULL)
    }

    /// The parts of the original's `__kangenticTestModules` that need the app's own. `test_modules.rs` adds the others.
    /// A case that asks for another module, or for another function of these, fails at that name.
    fn test_modules(terminals: PageTerminals, projects: ProjectCache) -> Object {
        let PageTerminals { webgl, is_resizing } = terminals;
        let is_resizing = Closure::<dyn Fn() -> bool>::new(is_resizing).into_js_value();
        let report = {
            let webgl = webgl.clone();
            Closure::<dyn Fn() -> JsValue>::new(move || told(&webgl.report())).into_js_value()
        };
        let attach = on_window::attach_webgl_renderer(webgl.clone());
        let reserve = Closure::<dyn Fn(String) -> JsValue>::new(move |key: String| {
            let reserved = webgl.reserve_context(&key);
            Closure::once_into_js(move || drop(reserved))
        })
        .into_js_value();
        let is_warm = {
            let projects = projects.clone();
            Closure::<dyn Fn(String) -> bool>::new(move |id: String| projects.is_warm(&id))
                .into_js_value()
        };
        // Of what is kept of a project the cases read its settings alone.
        let snapshot = Closure::<dyn Fn(String) -> JsValue>::new(move |id: String| {
            projects.snapshot(&id).map_or(JsValue::NULL, |snapshot| {
                object([("config", told(&*snapshot.config))]).into()
            })
        })
        .into_js_value();
        object([
            (
                "managerResizeGate",
                object([("isManagerResizeInProgress", is_resizing)]).into(),
            ),
            (
                "terminalWebgl",
                object([
                    ("attachWebglRenderer", attach),
                    ("getTerminalRendererReport", report),
                    ("reserveWebglContext", reserve),
                ])
                .into(),
            ),
            (
                "projectCache",
                object([("isWarmProject", is_warm), ("getProjectSnapshot", snapshot)]).into(),
            ),
        ])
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
        let after =
            |prefix: &str, value: Option<String>| value.map(|value| format!("{prefix}{value}"));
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
