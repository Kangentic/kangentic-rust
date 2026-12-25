//! See the head of `lib.rs`.

#[cfg(target_family = "wasm")]
mod page {
    use dioxus::prelude::*;
    use kangentic_app::{Root, use_page_stores};
    use kangentic_spec_page::on_window;
    use kangentic_spec_page::page_stores::PageStores;
    use kangentic_ui_app::app_window::AppStores;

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
        use_hook(|| on_window::show(&stores(&page)));
        rsx! {}
    }

    pub fn start() {
        kangentic_ui_kit::make_room_for_patches();
        // The specs look for the page in `#root`, where React draws the original.
        let config = dioxus::web::Config::new().rootname("root");
        LaunchBuilder::new().with_cfg(config).launch(SpecRoot);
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
