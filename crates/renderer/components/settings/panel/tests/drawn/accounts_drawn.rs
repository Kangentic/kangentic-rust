//! The rows of accounts and the dialog of a sign-in, beside what the original drew.

use std::rc::Rc;

use dioxus::prelude::*;
use jiff::tz::TimeZone;
use kangentic_ui_hooks::format::datetime::{LocalTime, Moment};
use kangentic_ui_settings_panel::settings::accounts::account_login_dialog::AccountLoginDialog;
use kangentic_ui_settings_panel::settings::accounts::account_row::AccountRowOverlay;
use kangentic_ui_settings_panel::settings::accounts::account_row_layout as layout;
use kangentic_ui_settings_panel::settings::accounts::account_row_skeleton::AccountRowSkeleton;

use super::accounts::{ListedRow, LoginCase, PlainMeter, RowCase};
use super::drawing::{assert_alike, difference, draw, load};
use super::quiet_window::{Answers, quiet_app_with};
use super::screens::same_ids;

fn app() -> kangentic_ui_settings_panel::app::StatsAccountsApp {
    quiet_app_with(Answers::default(), Rc::new(PlainMeter))
}

/// What the original drew under UTC, as it is where this test runs. The rows read the computer's own clock.
fn in_this_zone(original: &str, shown: &RowCase) -> String {
    let refused = shown.account.refused_at.as_deref();
    let refused = refused.map(|moment| [recorded(moment), here(moment)]);
    let windows = shown.account.last_usage.iter().flatten();
    let resets = windows.map(|window| {
        let moment = window.resets_at.get() * 1000.0;
        [recorded(moment), here(moment)]
    });
    let mut text = original.to_owned();
    for [recorded, here] in refused.into_iter().chain(resets) {
        if !recorded.is_empty() {
            text = text.replace(&recorded, &here);
        }
    }
    text
}

/// A time as the recording has it: in UTC, and drawn in 2026, so without the year when it is of that one.
fn recorded<'a>(moment: impl Into<Moment<'a>>) -> String {
    let local = LocalTime {
        now: 1_792_518_660_000.0,
        zone: TimeZone::UTC,
        ..LocalTime::now()
    };
    local.format_month_day_time(moment)
}

/// The same time as the port draws it now.
fn here<'a>(moment: impl Into<Moment<'a>>) -> String {
    let local = LocalTime {
        zone: TimeZone::system(),
        ..LocalTime::now()
    };
    local.format_month_day_time(moment)
}

#[test]
fn an_account_is_drawn_the_same() {
    let mut wrong = Vec::new();
    for (case, original) in load("account-row") {
        let (name, shown): (String, RowCase) = (case.argument(0), case.argument(1));
        let original = in_this_zone(&original, &shown);
        let port = draw(app, move || {
            let onact = use_callback(|_| {});
            rsx! { ListedRow { shown: shown.clone(), onact } }
        });
        let difference = difference(&same_ids(&port), &same_ids(&original));
        wrong.extend(difference.map(|difference| format!("{name}, {difference}")));
    }
    for (case, original) in load("account-row-overlay") {
        let (name, shown): (String, RowCase) = (case.argument(0), case.argument(1));
        let original = in_this_zone(&original, &shown);
        let port = draw(app, move || {
            let onact = use_callback(|_| {});
            rsx! { AccountRowOverlay { ..shown.props(onact) } }
        });
        let difference = difference(&port, &original);
        wrong.extend(difference.map(|difference| format!("{name} on the pointer, {difference}")));
    }
    for (_, original) in load("account-row-skeleton") {
        let port = draw(app, || rsx! { AccountRowSkeleton {} });
        wrong.extend(difference(&port, &original));
    }
    assert_alike(&wrong);
}

#[test]
fn the_dialog_of_a_sign_in_is_drawn_the_same() {
    let mut wrong = Vec::new();
    for (case, original) in load("account-login-dialog") {
        let (name, shown): (String, LoginCase) = (case.argument(0), case.argument(1));
        let filled = move || {
            let app = app();
            shown.clone().fill(&app);
            app
        };
        let port = draw(filled, || rsx! { AccountLoginDialog {} });
        let difference = difference(&same_ids(&port), &same_ids(&original));
        wrong.extend(difference.map(|difference| format!("{name}, {difference}")));
    }
    assert_alike(&wrong);
}

#[test]
fn a_row_and_its_placeholder_share_the_classes_of_the_original() {
    for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "account-row-layout") {
        case.assert_returns(&serde_json::json!({
            "ACCOUNT_ROW_TOP_LINE_CLASS": layout::ACCOUNT_ROW_TOP_LINE_CLASS,
            "ACCOUNT_USAGE_GRID_CLASS": layout::ACCOUNT_USAGE_GRID_CLASS,
            "ACCOUNT_USAGE_PERCENT_CELL_CLASS": layout::ACCOUNT_USAGE_PERCENT_CELL_CLASS,
            "ACCOUNT_USAGE_RESET_CELL_CLASS": layout::ACCOUNT_USAGE_RESET_CELL_CLASS,
            // No other file takes the box alone.
            "ADD_ACCOUNT_BOX_CLASS": layout::ADD_ACCOUNT_SKELETON_CLASS.trim_start_matches("block w-[108px] "),
            "ADD_ACCOUNT_BUTTON_CLASS": layout::ADD_ACCOUNT_BUTTON_CLASS,
            "ADD_ACCOUNT_SKELETON_CLASS": layout::ADD_ACCOUNT_SKELETON_CLASS,
        }));
    }
}
