//! What the window loads when it opens, and what it hears about the app itself.

use crate::app::crash_notice::{crash_notice_toast, show_waiting_crash_notice};
use crate::app::gpu_notice::resolve_gpu_notice;
use futures_util::FutureExt as _;
use futures_util::future::join;
use jiff::Timestamp;
use kangentic_i18n::t;
use kangentic_shared_types::{ConfigPatch, UpdaterCheckForUpdateReason};
use kangentic_ui_hooks::update_notices::lands_on_updates;
use kangentic_ui_hooks::window::HooksWindow as _;
use kangentic_ui_stores::toasts::{Callback, NewToast, ToastAction, ToastActionIcon};
use kangentic_ui_stores::updater::LaunchCheckResult;
use kangentic_ui_stores::window::ToastVariant;
use kangentic_ui_stores_board::window::Window as _;
use kangentic_ui_stores_board::{Shared, Subscription};
use kangentic_window_api::messages::{
    announcements, browser, crash_notice, gpu_health, mcp_server, pop_out, project_boards,
    projects, updater,
};
use serde_json::{Map, json};

use crate::helper_toasts::timed_toast;
use crate::main_window::MainWindow;

/// Loads the settings, the projects and what only the window itself needs. The app opens on the Updates page when
/// this version is new.
fn load(app: &MainWindow) {
    let stores = &app.stores;
    let config = stores.configs.load_config().shared();
    let version = stores.configs.load_app_version();

    // The content stays empty until this check is over, so a load that failed ends it too.
    let (window, loaded) = (app.clone(), join(config.clone(), version));
    app.run(async move {
        let (config, version) = loaded.await;
        let stores = &window.stores;
        if let Err(error) = &version {
            stores.window.report_failure("config", "app_version", error);
        }
        let state = stores.configs.get();
        let running_version = state.app_version.as_deref();
        let last_seen_version = &state.global_config.last_whats_new_shown_version;
        let result = LaunchCheckResult {
            landing: config.is_ok()
                && version.is_ok()
                && lands_on_updates(running_version, last_seen_version),
            previous_version: last_seen_version.clone(),
            running_version: running_version.unwrap_or_default().to_owned(),
        };
        stores
            .updater
            .set(|state| state.finish_launch_check(result));
    });

    app.run_unhandled(stores.configs.load_agent_list(None));
    app.run_unhandled(stores.configs.detect_git(None));
    let projects = stores.projects.load_projects();
    drop(stores.projects.load_groups());
    // The main process still knows the open project when only the page loads again.
    drop(stores.projects.load_current());

    let window = app.clone();
    app.run_unhandled(async move {
        let (config, ()) = join(config, projects).await;
        config?;
        let stores = &window.stores;
        let config = stores.configs.get().config.clone();
        // Who had projects before there was a Get started panel does not see it in them.
        if config.onboarded_project_ids.is_none() {
            let projects = stores.projects.get();
            let ids: Vec<&String> = projects
                .projects
                .iter()
                .map(|project| &project.id)
                .collect();
            let patch = Map::from_iter([("onboardedProjectIds".to_owned(), json!(ids))]);
            window.run_unhandled(stores.configs.update_config(ConfigPatch(patch)));
        }
        let view = json!(config.monitor);
        stores
            .monitor
            .set(|state| state.hydrate_view(view.as_object()));
        Ok(())
    });
}

fn follow_projects(app: &MainWindow) -> Vec<Subscription> {
    let following = vec![
        app.hear(|app, opened: projects::OnAutoOpened| {
            let project = Shared::new(opened.project);
            let projects = &app.stores.projects;
            projects.set(|state| state.current_project = Some(project.clone()));
            drop(projects.load_projects());
        }),
        app.hear(|app, missing: projects::OnPathMissing| {
            let project = Shared::new(missing.project);
            let projects = &app.stores.projects;
            projects.set(|state| state.set_missing_path_project(Some(project.clone())));
        }),
        // One after the other: when the open project is gone, the next opens in its place. An agent changes groups too.
        app.hear(|app, _: projects::OnListChanged| {
            let projects = app.stores.projects.clone();
            app.run(async move {
                projects.load_projects().await;
                projects.load_groups().await;
                projects.settle_open_project().await;
                projects.load_current().await;
            });
        }),
        app.hear(|app, paused: projects::OnPausedTasksChanged| {
            let paused = paused.paused_tasks;
            let projects = &app.stores.projects;
            projects.set(|state| state.apply_paused_tasks(paused.clone()));
        }),
        app.hear(|app, changed: project_boards::OnChanged| {
            let projects = &app.stores.projects;
            projects.set(|state| state.apply_boards(changed.boards.clone()));
        }),
    ];
    drop(app.stores.projects.load_paused_tasks());
    drop(app.stores.projects.load_boards());
    following
}

fn follow_updates(app: &MainWindow) -> [Subscription; 2] {
    drop(app.stores.updater.load_status());
    let window = app.clone();
    let check = move || {
        let asked = window.stores.window.ask(updater::CheckForUpdate {
            reason: UpdaterCheckForUpdateReason::Network,
        });
        let app = window.clone();
        window.run(async move {
            if let Err(error) = asked.await {
                app.stores
                    .window
                    .report_failure("updater", "online_check", &error);
            }
        });
    };
    [
        app.hear(|app, push: updater::OnStatus| {
            let status = push.status;
            app.stores
                .updater
                .set(|state| state.receive_status(status.clone()));
        }),
        app.page.on_online(Box::new(check)),
    ]
}

/// A click that opens the settings on one of their tabs.
fn opens_settings(app: &MainWindow, tab: &'static str) -> Callback {
    let configs = app.stores.configs.clone();
    Callback::new(move || {
        configs.set(|state| state.set_last_settings_tab(tab));
        configs.set_settings_open(true);
    })
}

/// Reads how the main process draws, which it decides before this window can hear of it.
fn read_graphics(app: &MainWindow) {
    let status = app.stores.window.ask(gpu_health::ReadStatus {});
    let app = app.clone();
    let window = app.clone();
    app.run(async move {
        let status = match status.await {
            Ok(status) => status,
            Err(error) => {
                tracing::warn!(
                    "[GPU-HEALTH] Could not read graphics status: {}",
                    error.message
                );
                return;
            }
        };
        window.webgl.set_graphics_support(&status);
        let Some(notice) = resolve_gpu_notice(Some(&status)) else {
            return;
        };
        // The main process turned the setting off, maybe after this window read it.
        window.run_unhandled(window.stores.configs.load_config());
        let action = ToastAction {
            label: t!("Settings"),
            icon: Some(ToastActionIcon::Settings),
            tip: None,
            on_click: opens_settings(&window, "performance"),
        };
        let variant = ToastVariant::Warning;
        window.toast(NewToast::persistent(
            variant,
            notice.title,
            notice.message,
            Some(action),
        ));
    });
}

/// Shows the notice of a crash, when one waits in the main process. Taking it clears it there.
fn show_crash_notice(app: &MainWindow) {
    let notice = app.stores.window.ask(crash_notice::Take {});
    let notice = notice.map(|answer| answer.map_err(|error| error.message));
    let window = app.clone();
    app.run(show_waiting_crash_notice(notice, move |notice| {
        let time = window.stores.local_time();
        let now = Timestamp::from_millisecond(time.now as i64).unwrap_or_default();
        let clock = |moment: &str| time.format_clock_time(moment);
        let toast = crash_notice_toast(notice, now, &time.zone, clock);
        window.toast(timed_toast(toast));
    }));
}

fn follow_browser(app: &MainWindow) -> [Subscription; 2] {
    drop(app.stores.sessions.load_browser_offscreen_tasks());
    let offscreen = app.hear(|app, push: browser::OnOffscreenSurfaces| {
        let surfaces = push.surfaces;
        let sessions = &app.stores.replica;
        sessions.set(|state| state.set_browser_offscreen_tasks(surfaces.clone()));
    });
    drop(app.stores.sessions.load_browser_crashed_tasks());
    let crashed = app.hear(|app, push: browser::OnCrashedSurfaces| {
        let surfaces = push.surfaces;
        let sessions = &app.stores.replica;
        sessions.set(|state| state.set_browser_crashed_tasks(surfaces.clone()));
    });
    [offscreen, crashed]
}

/// The effect of the original that runs once. It loads, and hears until what comes back is dropped.
pub(super) fn launch(app: &MainWindow) -> Vec<Subscription> {
    let timing = cfg!(debug_assertions).then(|| app.page.time_mount());
    load(app);
    let mut following = follow_projects(app);
    following.extend(timing);

    app.run_unhandled(app.stores.pop_outs.load_open());
    following.push(app.hear(|app, push: pop_out::OnChanged| {
        app.outside.pop_outs_changed(push.open_instance_keys);
    }));
    following.extend(follow_updates(app));
    read_graphics(app);

    // Heard before the first look, so a notice that lands in between is taken too.
    following.push(app.hear(|app, _: crash_notice::OnReady| show_crash_notice(app)));
    show_crash_notice(app);

    app.run_unhandled(app.stores.announcements.load_history());
    following.push(app.hear(|app, push: announcements::OnChanged| {
        let history = push.payload.history;
        let announcements = &app.stores.announcements;
        announcements.set(|state| state.receive_history(history.clone()));
    }));

    drop(app.stores.workflows.load_all_workflows());
    following.extend(follow_browser(app));

    // The main process sends this once.
    following.push(app.hear(|app, push: mcp_server::OnConnectionFailed| {
        let action = ToastAction {
            label: t!("Open settings"),
            icon: Some(ToastActionIcon::Settings),
            tip: None,
            on_click: opens_settings(app, "mcpServer"),
        };
        let title = t!("Couldn't reach the MCP server");
        let error = push.payload.error;
        app.toast(NewToast::persistent(
            ToastVariant::Warning,
            title,
            error,
            Some(action),
        ));
    }));
    following
}
