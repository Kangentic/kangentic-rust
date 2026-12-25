//! Loads every list again, for a page that missed what the core told: the core is another one, or the page fell
//! behind. The original has no such moment, because its page and its main process start and end together. The first
//! load is `App`'s own.

use kangentic_ui_stores_board::screen::Screens;

use super::app::App;

/// Each store starts its own work and tells of a failure where the original does, so none is waited for.
pub fn reload_lists(app: &App, screens: &Screens) {
    let stores = &app.stores;
    drop(stores.configs.load_config());
    drop(stores.configs.load_app_version());
    drop(stores.configs.load_agent_list(None));
    drop(stores.configs.detect_git(None));
    drop(stores.projects.load_projects());
    drop(stores.projects.load_groups());
    drop(stores.projects.load_paused_tasks());
    drop(stores.pop_outs.load_open());
    drop(stores.updater.load_status());
    drop(stores.workflows.load_all_workflows());
    drop(stores.sessions.load_browser_offscreen_tasks());
    drop(stores.sessions.load_browser_crashed_tasks());
    drop(stores.replica.sync_queue_snapshot());
    let app = app.clone();
    screens.spawn(async move {
        app.stores.projects.load_current().await;
        if let Some(project_id) = app.stores.project_id() {
            reload_project(&app, project_id).await;
        }
    });
}

/// The lists of the open project, from the core alone.
async fn reload_project(app: &App, project_id: String) {
    let stores = &app.stores;
    stores.replica.cancel_sync();
    drop(stores.board.fetch_open_config_warnings(&project_id));
    drop(stores.board.load_board());
    drop(stores.board.load_shortcuts());
    drop(stores.backlog.load_backlog());
    drop(stores.workflows.load_workflows());
    stores.replica.sync_sessions().await;
    stores.configs.project_cache().mark_seen(&project_id);
}
