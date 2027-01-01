//! The states of `fixtures/record/accounts.tsx`, and what another crate draws in an account's row. The tests use it
//! too.

use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_shared_types::*;
use kangentic_ui_kit::IconData;
use kangentic_ui_kit::drag::collision::closest_center;
use kangentic_ui_kit::drag::{
    Direction, DragArea, DragHelp, DragId, DragNews, SortableList, provide_drag_help,
};
use kangentic_ui_kit::icon::{CALENDAR, CLOCK};
use kangentic_ui_settings_panel::app::{OpenParts, StatsAccountsApp};
use kangentic_ui_settings_panel::settings::accounts::account_row::{AccountRow, AccountRowProps};
use kangentic_ui_stores::Shared;
use kangentic_ui_stores::accounts::AccountLoginInFlight;
use kangentic_ui_utils_board::input::dnd_accessibility::{
    drag_instructions, sortable_role_description,
};
use serde::Deserialize;

/// Draws what `fixtures/stand-ins/renderer/components/terminal/rate-limit-meter.tsx` does.
pub struct PlainMeter;

impl OpenParts for PlainMeter {
    fn rate_limit_icon(&self, kind: RateLimitWindowIconKind) -> Option<IconData> {
        Some(match kind {
            RateLimitWindowIconKind::Session => CLOCK,
            RateLimitWindowIconKind::Period => CALENDAR,
        })
    }

    fn rate_limit_track(
        &self,
        limit_window: Option<&RateLimitWindow>,
        _: f64,
        class: &str,
    ) -> Element {
        let id = limit_window.map(|window| window.id.clone());
        rsx! {
            span { class: "relative h-1.5 bg-surface-hover rounded-full {class}", "data-meter-track": "", {id} }
        }
    }

    fn format_reset_moment(&self, epoch_seconds: f64, now: f64) -> String {
        let minutes = (epoch_seconds.mul_add(1000.0, -now) / 60_000.0).floor();
        format!("{}h {}m", (minutes / 60.0).floor(), minutes % 60.0)
    }

    fn format_reset_time(&self, epoch_seconds: f64) -> String {
        if epoch_seconds > 0.0 {
            format!("Resets at {epoch_seconds}")
        } else {
            String::new()
        }
    }
}

/// A row without its functions.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
#[expect(clippy::struct_excessive_bools, reason = "each is a fact of its own")]
pub struct RowCase {
    pub account: AgentAccount,
    active: bool,
    reorderable: bool,
    order_editable: bool,
    reports_usage: bool,
    usage_windows: Vec<AgentUsageWindowShape>,
    switch_moves_sessions: bool,
    key_file_agent: bool,
    own_sign_in_available: bool,
    own_removable: bool,
    now: f64,
    checking: bool,
}

impl RowCase {
    /// The row, which tells `act` what was clicked.
    pub fn props(&self, act: Callback<&'static str>) -> AccountRowProps {
        let tells = |what| EventHandler::new(move |()| act.call(what));
        AccountRowProps {
            account: self.account.clone(),
            active: self.active,
            reorderable: self.reorderable,
            order_editable: self.order_editable,
            reports_usage: self.reports_usage,
            usage_windows: self.usage_windows.clone(),
            switch_moves_sessions: self.switch_moves_sessions,
            key_file_agent: self.key_file_agent,
            own_sign_in_available: self.own_sign_in_available,
            own_removable: self.own_removable,
            now: self.now,
            onswitchto: tells("switch"),
            onsignin: tells("sign in"),
            onremove: tells("remove"),
            ontryagain: tells("try again"),
            checking: self.checking,
        }
    }
}

/// The words of the app's drags, `DND_ACCESSIBILITY`.
struct Help;

impl DragHelp for Help {
    fn instructions(&self) -> String {
        drag_instructions()
    }

    fn role_description(&self) -> String {
        sortable_role_description()
    }

    fn announce(&self, _: &DragNews) -> String {
        String::new()
    }

    fn reached_by_keyboard(&self, _: &web_sys::Element) -> bool {
        false
    }
}

/// A row in a list of its own.
#[component]
pub fn ListedRow(shown: RowCase, onact: Callback<&'static str>) -> Element {
    provide_drag_help(Rc::new(Help));
    let items = vec![DragId::from(shown.account.id.as_str())];
    rsx! {
        DragArea { collision: |input| closest_center(&input), press_distance: 5.0,
            SortableList { items, direction: Direction::Vertical, AccountRow { ..shown.props(onact) } }
        }
    }
}

/// What the store holds while somebody signs in.
#[derive(Debug, Clone, Deserialize)]
pub struct LoginCase {
    login: Option<LoginNow>,
    ended: Option<AgentAccountLoginEnded>,
    cards: Vec<AgentAccountsCard>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LoginNow {
    login_id: Option<String>,
    account_id: Option<String>,
    agent: String,
    attempt: u32,
}

impl LoginCase {
    pub fn fill(self, app: &StatsAccountsApp) {
        app.accounts.set(|state| {
            state.login = self.login.map(|login| AccountLoginInFlight {
                login_id: login.login_id,
                account_id: login.account_id,
                agent: login.agent,
                attempt: login.attempt.into(),
            });
            state.login_ended = self.ended.map(Shared::new);
            state.cards = Shared::new(self.cards);
        });
    }
}
