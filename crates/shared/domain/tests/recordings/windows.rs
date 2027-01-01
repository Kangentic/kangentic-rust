//! Windows of their own, notifications, hosts, versions and announcements.

use jiff::Timestamp;
use jiff::tz::TimeZone;
use kangentic_i18n::Locale;
use kangentic_shared_domain::notifications::*;
use kangentic_shared_domain::pop_out::*;
use kangentic_shared_domain::release::*;
use kangentic_shared_domain::remote::*;
use kangentic_shared_types::{
    Announcement, AnnouncementArchiveEntry, NotificationConfig, NotificationEventKey,
    PopOutDescriptor, PopOutKind, StringEnum,
};
use serde_json::{Value, json};

use crate::{assert_constant, each_case, text};

#[test]
fn describes_every_window() {
    assert_constant(
        "pop-out-constants",
        &(
            POPOUT_ARG_PREFIX,
            POPOUT_WARM_ARG_PREFIX,
            CHANGES_FILE_SEED_MAX_CHARS,
            DICTATION_CHANNELS,
        ),
    );
    let surfaces: Vec<Value> = PopOutKind::ALL
        .iter()
        .map(|kind| {
            let surface = pop_out_surface(*kind);
            json!({
                "kind": surface.kind,
                "scope": surface.scope(),
                "title": surface.title.english(),
                "defaultBounds": surface.default_bounds,
                "minSize": surface.min_size,
                "needsWebview": surface.needs_webview,
                "channels": surface.channels,
                "maxInstances": surface.max_instances,
                "prewarm": surface.prewarm,
                "global": surface.scope() == PopOutScope::Global,
                "project": surface.scope() == PopOutScope::Project,
            })
        })
        .collect();
    assert_constant("newer/pop-out-surfaces", &surfaces);
    each_case("is-pop-out-kind", |case| {
        case.assert_returns(&PopOutKind::from_text(&case.argument::<String>(0)).is_some());
    });
}

#[test]
fn names_a_window() {
    each_case("pop-out-windows", |case| {
        let descriptor: PopOutDescriptor = case.argument(0);
        case.assert_returns(&(
            pop_out_instance_key(&descriptor),
            resolve_surface_title(&descriptor).english(),
        ));
    });
    let stats = resolve_surface_title(&PopOutDescriptor::Stats {});
    assert_eq!(stats.in_language(Locale::De), "Nutzungsstatistik");
    each_case("format-task-anchor", |case| {
        case.assert_returns(&format_task_anchor(
            case.argument(0),
            &case.argument::<String>(1),
        ));
    });
    each_case("task-detail-pop-out-key", |case| {
        case.assert_returns(&task_detail_pop_out_key(
            &case.argument::<String>(0),
            &case.argument::<String>(1),
        ));
    });
}

#[test]
fn reads_a_windows_key() {
    each_case("parse-pop-out-keys", |case| {
        let key: String = case.argument(0);
        let project = parse_project_pop_out_instance_key(&key)
            .map(|(kind, project_id)| json!({ "kind": kind, "projectId": project_id }));
        case.assert_returns(&(parse_pop_out_instance_key(&key), project));
    });
    each_case("shell-pop-out-params", |case| {
        let params = shell_pop_out_params(&case.argument::<String>(0), &case.argument(1));
        let owner = shell_pane_owner_from_pop_out_params(&params);
        case.assert_returns(&(params.project_id, params.task_id, owner));
    });
    each_case("changes-file-seed", |case| {
        let seed = changes_file_seed_for(&case.argument(0), &case.argument::<String>(1));
        case.assert_returns(&seed.is_some());
    });
}

#[test]
fn reads_who_holds_a_host() {
    each_case("host-held", |case| {
        let detail = text(case, 0);
        let detail = detail.as_deref();
        case.assert_returns(&(
            host_held_sentence(detail.unwrap_or_default()),
            host_held_by_another_installation(detail),
            owner_label_holding_host(detail),
        ));
    });
    assert_constant(
        "host-held-constants",
        &(HOST_HELD_BY_ANOTHER_INSTALLATION, HOST_CONNECTION_NOT_UP),
    );
}

#[test]
fn decides_what_a_notification_does() {
    assert_constant(
        "notification-constants",
        &(
            COMMAND_TERMINAL_NOTIFICATION_TASK_ID,
            NotificationEventKey::ALL,
            BUILT_IN_SOUNDS,
            CUSTOM_SOUND_EXTENSIONS,
            CUSTOM_SOUND_MAX_BYTES,
            EVENT_SOUND_MAX_MS,
        ),
    );
    each_case("notification-settings", |case| {
        let config: NotificationConfig = case.argument(0);
        let sounds: Vec<_> = NotificationEventKey::ALL
            .iter()
            .map(|event| resolve_event_sound(&config, *event))
            .collect();
        case.assert_returns(&(effective_notification_config(&config), sounds));
    });
    each_case("desktop-sound-plan", |case| {
        let sound = case.argument::<Option<_>>(0);
        case.assert_returns(&desktop_sound_plan(sound.as_ref(), case.argument(1)));
    });
}

#[test]
fn compares_versions_two_ways() {
    each_case("compare-versions", |case| {
        let (left, right) = (case.argument::<String>(0), case.argument::<String>(1));
        case.assert_returns(&(
            compare_versions(&left, &right) as i8,
            compare_core_versions(&left, &right) as i8,
        ));
    });
    each_case("release-urls", |case| {
        case.assert_returns(&release_page_url(text(case, 0).as_deref()));
    });
}

fn now() -> Timestamp {
    "2026-08-04T12:00:00Z".parse().unwrap()
}

#[test]
fn reads_the_announcements_feed() {
    assert_constant(
        "announcement-constants",
        &(ANNOUNCEMENTS_URL, ANNOUNCEMENT_ARCHIVE_CAP),
    );
    each_case("parse-announcement", |case| {
        case.assert_returns(&parse_announcement(&case.argument(0)));
    });
    each_case("parse-announcements-feed", |case| {
        case.assert_returns(&parse_announcements_feed(&case.argument(0)));
    });
}

#[test]
fn picks_the_announcements_to_show() {
    each_case("select-active-announcements", |case| {
        let context = AnnouncementTargetContext {
            app_version: &case.argument::<String>(1),
            platform: &case.argument::<String>(2),
            now: now(),
            time_zone: &TimeZone::UTC,
        };
        let active = select_active_announcements(&case.argument::<Vec<Announcement>>(0), context);
        let ids: Vec<&str> = active
            .iter()
            .map(|announcement| announcement.id.as_str())
            .collect();
        case.assert_returns(&ids);
    });
}

#[test]
fn keeps_an_archive() {
    each_case("append-to-archive", |case| {
        let cap: Option<usize> = case.argument(2);
        case.assert_returns(&append_to_archive(
            &case.argument::<Vec<AnnouncementArchiveEntry>>(0),
            &case.argument::<Vec<Announcement>>(1),
            now(),
            cap.unwrap_or(ANNOUNCEMENT_ARCHIVE_CAP),
        ));
    });
    each_case("mark-archive-entry-read", |case| {
        let mut entries: Vec<AnnouncementArchiveEntry> = case.argument(0);
        let changed = mark_archive_entry_read(&mut entries, &case.argument::<String>(1), now());
        case.assert_returns(&(&entries, changed, count_unread_announcements(&entries)));
    });
}
