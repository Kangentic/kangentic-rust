//! The logins of each agent, their order and their usage: `AccountsTab.tsx`.

pub mod account_cards;

use crate::accounts_tab::account_cards::{
    account_switching_cards, is_account_order_editable, is_own_login_removable,
    partition_account_cards,
};
use dioxus::prelude::*;
use kangentic_i18n::{ListForm, join_list, language, t};
use kangentic_shared_domain::agent::account_display_name;
use kangentic_shared_types::{
    AgentAccount, AgentAccountKeyFileResult, AgentAccountKeyFileResultFailedReason as Refusal,
    AgentAccountOrderMode, AgentAccountOverride, AgentAccountsCard, AgentAccountsCardKind,
    AppConfig, OrUnknown,
};
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::asking::{ask, go_on};
use kangentic_ui_common::controls::kebab_menu::{KebabMenu, KebabMenuItem};
use kangentic_ui_common::dialogs::confirm_dialog::{ConfirmDialog, ConfirmVariant};
use kangentic_ui_common::marks::vendor_mark::AgentLogo;
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_kit::drag::collision::closest_center;
use kangentic_ui_kit::drag::sorting::array_move;
use kangentic_ui_kit::drag::{Direction, DragArea, DragEvent, DragId, DragOverlay, SortableList};
use kangentic_ui_kit::icon::{
    ARROW_LEFT_RIGHT, BOT, CHEVRON_DOWN, LOADER_CIRCLE, PLUS, TRIANGLE_EXCLAMATION_POINT,
};
use kangentic_ui_kit::{Core, Icon, use_core};
use kangentic_ui_settings_panel::app::{StatsAccountsApp, use_stats_accounts_app};
use kangentic_ui_settings_panel::settings::accounts::account_login_dialog::AccountLoginDialog;
use kangentic_ui_settings_panel::settings::accounts::account_row::{
    AccountRow, AccountRowOverlay, AccountRowProps,
};
use kangentic_ui_settings_panel::settings::accounts::account_row_layout::{
    ADD_ACCOUNT_BUTTON_CLASS, ADD_ACCOUNT_SKELETON_CLASS,
};
use kangentic_ui_settings_panel::settings::accounts::account_row_skeleton::AccountRowSkeleton;
use kangentic_ui_settings_panel::settings::setting_scope::{SettingScope, use_scoped_update};
use kangentic_ui_settings_panel::settings::settings_card::{
    CardChoiceRow, CardTile, CardToggleRow, InfoTip, SettingsCard,
};
use kangentic_ui_stores::Shared;
use kangentic_ui_stores::toasts::NewToast;
use kangentic_ui_stores::window::ToastVariant;
use kangentic_ui_stores_board::screen::use_effect_on;
use kangentic_ui_utils_board::format::agent_display_name::agent_display_name;
use kangentic_ui_utils_board::input::dnd_accessibility::DRAG_START_DISTANCE_PX;
use kangentic_window_api::messages::accounts::AddKeyFile;

use crate::fields::tile::{choice, glyph, ids, saves, tile};
use crate::kept_focus::use_kept_focus;
use crate::rich::with_parts;
use crate::wait::Every;

const CLOCK_TICK_MS: i32 = 30_000;
/// With more agents than this the card names none of them.
const MAX_NAMED_SWITCHING_AGENTS: usize = 2;

fn name_of(card: &AgentAccountsCard) -> String {
    agent_display_name(Some(&card.agent))
}

fn report_failure(app: &StatsAccountsApp, title: String, message: String) {
    app.toasts
        .add_toast(NewToast::timed(ToastVariant::Error, title, message));
}

fn report_no_sign_in(app: &StatsAccountsApp, agent: &str) {
    let message = t!(
        "The {agentName} sign-in did not start.",
        agentName = agent_display_name(Some(agent))
    );
    report_failure(app, t!("Couldn't start sign-in"), message);
}

/// Starts the sign-in of an agent with folders, and asks for the file of one with key files.
fn add_account(app: &StatsAccountsApp, core: &Core, card: &AgentAccountsCard) {
    let (app, agent) = (app.clone(), card.agent.clone());
    if card.kind == Some(AgentAccountsCardKind::Folder) {
        let started = app.accounts.start_login(&agent);
        drop(go_on(async move {
            if !started.await {
                report_no_sign_in(&app, &agent);
            }
        }));
        return;
    }
    let core = core.clone();
    drop(go_on(async move {
        let answer = ask(
            &core,
            AddKeyFile {
                agent: agent.clone(),
            },
        )
        .await;
        let refusal = match answer {
            Ok(None | Some(AgentAccountKeyFileResult::Ok { .. })) => return,
            Ok(Some(AgentAccountKeyFileResult::Failed { reason, .. })) => reason,
            Err(error) => {
                tracing::warn!(?error, "[accounts] Could not add a key file");
                Refusal::Unreadable
            }
        };
        let agent_name = agent_display_name(Some(&agent));
        let message = match refusal {
            Refusal::Unsupported => t!(
                "{agentName} does not take a key file.",
                agentName = agent_name
            ),
            Refusal::Unreadable => t!("The file could not be read."),
            Refusal::NoKeys => t!(
                "The file sets none of the keys {agentName} reads.",
                agentName = agent_name
            ),
            Refusal::Duplicate => t!("That file is already in the list."),
        };
        report_failure(&app, t!("Couldn't add account"), message);
    }));
}

fn sign_in_again(app: &StatsAccountsApp, account: &AgentAccount) {
    let (app, agent) = (app.clone(), account.agent.clone());
    let started = app.accounts.start_login_again(account);
    drop(go_on(async move {
        if !started.await {
            report_no_sign_in(&app, &agent);
        }
    }));
}

#[component]
pub fn AccountsTab(global_config: Shared<AppConfig>) -> Element {
    let core = use_core();
    let app = use_stats_accounts_app();
    let update_global = use_scoped_update(SettingScope::Global);
    let store = app.accounts.store();
    let cards = use_store(store, |state| state.cards.clone());
    let loaded = use_store(store, |state| state.loaded);
    let checked = use_store(store, |state| state.checked);
    let reading_usage = use_store(store, |state| state.usage_reads > 0);
    let checking = use_store(store, |state| state.checking_account_ids.clone());
    let clock = app.clone();
    let mut now = use_signal(move || clock.window.now());
    let mut account_to_remove = use_signal(|| None::<AgentAccount>);
    use_effect_on((), {
        let app = app.clone();
        move |()| {
            let accounts = app.accounts.clone();
            drop(go_on(async move {
                accounts.load_accounts().await;
                accounts.refresh_usage().await;
            }));
            Every::new(CLOCK_TICK_MS, move || now.set(app.window.now()))
        }
    });
    let order: Vec<DragId> = cards
        .iter()
        .flat_map(|card| &card.accounts)
        .map(|account| account.id.as_str().into())
        .collect();
    use_kept_focus(&order);

    let accounts_config = &global_config.agent.accounts;
    let order_mode = accounts_config.order_mode.clone();
    let (own_cards, more_cards) = partition_account_cards(&cards);
    let switching: Vec<String> = account_switching_cards(&cards)
        .into_iter()
        .map(name_of)
        .collect();
    let switching_description = if (1..=MAX_NAMED_SWITCHING_AGENTS).contains(&switching.len()) {
        t!(
            "Applies to agents that report usage: {agentNames}.",
            agentNames = join_list(language(), ListForm::And, &switching)
        )
    } else {
        t!("Applies to agents that report usage.")
    };
    #[expect(
        clippy::cast_precision_loss,
        reason = "a time in milliseconds is below 2^53"
    )]
    let now = now() as f64;
    let own_cards = own_cards.into_iter().map(|card| {
        rsx! {
            AccountsCard {
                key: "{card.agent}",
                card: card.clone(),
                order_mode: order_mode.clone(),
                reading_usage: reading_usage && card.reports_usage,
                checking: checking.clone(),
                now,
                onremove: move |account| account_to_remove.set(Some(account)),
            }
        }
    });
    let more: Vec<AgentAccountsCard> = more_cards.into_iter().cloned().collect();
    let has_no_cards = cards.is_empty();
    rsx! {
        div { class: "space-y-4", "data-testid": "accounts-tab",
            if !switching.is_empty() {
                SettingsCard {
                    icon: glyph(ARROW_LEFT_RIGHT),
                    label: t!("Account switching"),
                    description: switching_description,
                    search_ids: ids(["accounts.orderMode", "accounts.autoSwitchAtLimit"]),
                    test_id: "settings-card-accounts-switching",
                    {tile!(CardChoiceRow, "accounts.orderMode", {
                        inline_description: true,
                        options: vec![
                            choice(
                                AgentAccountOrderMode::Automatic,
                                t!("Automatic"),
                                Some(t!("Soonest reset first, full accounts last")),
                            ),
                            choice(AgentAccountOrderMode::Manual, t!("Manual"), Some(t!("Your order"))),
                        ],
                        value: order_mode.clone(),
                        onchange: saves(update_global, "agent.accounts.orderMode"),
                        test_id: "accounts-order-mode",
                    })}
                    {tile!(CardToggleRow, "accounts.autoSwitchAtLimit", {
                        inline_description: true,
                        checked: accounts_config.auto_switch_at_limit,
                        onchange: saves(update_global, "agent.accounts.autoSwitchAtLimit"),
                    })}
                }
            }
            {own_cards}
            if !more.is_empty() {
                SettingsCard {
                    icon: glyph(BOT),
                    label: t!("More agents"),
                    description: t!("These use their own sign-in."),
                    search_ids: ids(["accounts.list"]),
                    test_id: "settings-card-accounts-more",
                    header_action: rsx! {
                        AddMore { cards: more.clone(), onadd: {
                            let (app, core) = (app.clone(), core.clone());
                            move |card| add_account(&app, &core, &card)
                        } }
                    },
                    for card in more.clone() {
                        CardTile {
                            key: "{card.agent}",
                            class: "flex items-center gap-2.5",
                            test_id: "accounts-more-{card.agent}",
                            span { class: "flex flex-shrink-0 text-fg-secondary",
                                AgentLogo { agent: card.agent.clone(), size: 14.0 }
                            }
                            span { class: "min-w-0 truncate text-xs font-medium text-fg", {name_of(&card)} }
                        }
                    }
                }
            }
            if loaded && !checked && has_no_cards {
                SettingsCard {
                    icon: glyph(BOT),
                    label: t!("Accounts"),
                    placeholder: true,
                    search_ids: ids(["accounts.list"]),
                    test_id: "settings-card-accounts-skeleton",
                    header_action: rsx! {
                        span {
                            class: ADD_ACCOUNT_SKELETON_CLASS,
                            aria_hidden: "true",
                            "data-testid": "accounts-add-skeleton",
                        }
                    },
                    AccountRowSkeleton {}
                }
            }
            if loaded && checked && has_no_cards {
                SettingsCard {
                    icon: glyph(BOT),
                    label: t!("No agents with accounts"),
                    description: t!("Install an agent that signs in, and its accounts show here."),
                    search_ids: ids(["accounts.list"]),
                    test_id: "settings-card-accounts-empty",
                }
            }
            AccountLoginDialog {}
            if let Some(account) = account_to_remove() {
                ConfirmDialog {
                    test_id: "account-remove-confirm",
                    variant: ConfirmVariant::Danger,
                    title: t!("Remove account?"),
                    message: match account_display_name(&account).filter(|name| !name.is_empty()) {
                        Some(name) => t!(
                            "{accountToRemoveName} will be removed from the account list.",
                            accountToRemoveName = name
                        ),
                        None => t!("This account will be removed from the account list."),
                    },
                    confirm_label: t!("Remove"),
                    onconfirm: move |_| {
                        drop(app.accounts.remove(&account.id));
                        account_to_remove.set(None);
                    },
                    oncancel: move |()| account_to_remove.set(None),
                }
            }
        }
    }
}

/// The menu with the agents that have no card of their own yet.
#[component]
fn AddMore(cards: Vec<AgentAccountsCard>, onadd: EventHandler<AgentAccountsCard>) -> Element {
    rsx! {
        KebabMenu {
            label: t!("Add account"),
            label_shown: true,
            icon: rsx! {
                Icon { icon: PLUS, size: 13.0, "aria-hidden": "true" }
                {t!("Add account")}
                Icon { icon: CHEVRON_DOWN, size: 12.0, "aria-hidden": "true" }
            },
            trigger_class: ADD_ACCOUNT_BUTTON_CLASS,
            trigger_test_id: "accounts-add-more",
            menu_test_id: "accounts-add-more-menu",
            draw: move |close: Callback<()>| {
                let items = cards.clone().into_iter().map(|card| {
                    rsx! {
                        KebabMenuItem {
                            key: "{card.agent}",
                            icon: rsx! {
                                AgentLogo { agent: card.agent.clone(), size: 14.0 }
                            },
                            label: name_of(&card),
                            test_id: "accounts-add-{card.agent}",
                            onclick: move |_| {
                                close.call(());
                                onadd.call(card.clone());
                            },
                        }
                    }
                });
                rsx! {
                    {items}
                }
            },
        }
    }
}

/// An agent with its accounts. In the original it is a part of `AccountsTab`.
#[component]
fn AccountsCard(
    card: AgentAccountsCard,
    order_mode: OrUnknown<AgentAccountOrderMode>,
    reading_usage: bool,
    checking: Shared<Vec<String>>,
    now: f64,
    onremove: EventHandler<AgentAccount>,
) -> Element {
    let core = use_core();
    let app = use_stats_accounts_app();
    let agent_name = name_of(&card);
    let reorderable = card.accounts.len() > 1;
    let order_editable = is_account_order_editable(&card, &order_mode);
    let props = {
        let (card, app) = (card.clone(), app.clone());
        move |account: &AgentAccount| {
            let id = account.id.clone();
            let is_active = card.active_account_id.as_ref() == Some(&id);
            let does = |act: fn(&StatsAccountsApp, &AgentAccount)| {
                let (app, account) = (app.clone(), account.clone());
                move |()| act(&app, &account)
            };
            let removed = account.clone();
            AccountRowProps {
                active: is_active && reorderable,
                reorderable,
                order_editable,
                reports_usage: card.reports_usage,
                usage_windows: card.usage_windows.clone(),
                switch_moves_sessions: card.switch_moves_sessions,
                key_file_agent: card.kind == Some(AgentAccountsCardKind::KeyFile),
                own_sign_in_available: card.kind == Some(AgentAccountsCardKind::Folder)
                    && !card.unsupported_target,
                own_removable: is_own_login_removable(&card, account),
                now,
                onswitchto: EventHandler::new(does(|app, account| {
                    drop(app.accounts.switch_to(&account.id));
                })),
                onsignin: EventHandler::new(does(sign_in_again)),
                onremove: EventHandler::new(move |()| onremove.call(removed.clone())),
                ontryagain: EventHandler::new(does(|app, account| {
                    drop(app.accounts.check_plan(&account.id));
                })),
                checking: checking.contains(&id),
                account: account.clone(),
            }
        }
    };
    let rows: Vec<Element> = card
        .accounts
        .iter()
        .map(|account| {
            let row = props(account);
            rsx! {
                AccountRow { key: "{account.id}", ..row }
            }
        })
        .collect();
    let overlay = {
        let card = card.clone();
        move |id: DragId| {
            let account = card.accounts.iter().find(|account| *account.id == *id);
            let row = account.map(|account| AccountRowProps {
                active: card.active_account_id.as_ref() == Some(&account.id),
                onswitchto: EventHandler::default(),
                onsignin: EventHandler::default(),
                onremove: EventHandler::default(),
                ontryagain: EventHandler::default(),
                ..props(account)
            });
            rsx! {
                if let Some(row) = row {
                    div { class: "drag-overlay",
                        div { class: "drag-overlay-tilt",
                            AccountRowOverlay { ..row }
                        }
                    }
                }
            }
        }
    };
    let drops = {
        let (app, card) = (app.clone(), card.clone());
        move |event: DragEvent| {
            let ids: Vec<String> = card
                .accounts
                .iter()
                .map(|account| account.id.clone())
                .collect();
            let place = |id: &DragId| ids.iter().position(|known| **known == **id);
            let over = event.over.as_ref().and_then(|over| place(&over.id));
            if let Some((from, to)) = place(&event.active.id).zip(over)
                && from != to
            {
                drop(
                    app.accounts
                        .reorder(&card.agent, array_move(&ids, from, to)),
                );
            }
        }
    };
    let items: Vec<DragId> = card
        .accounts
        .iter()
        .map(|account| account.id.as_str().into())
        .collect();
    let header_action = (!card.unsupported_target).then(|| {
        let added = card.clone();
        rsx! {
            button {
                r#type: "button",
                onclick: move |_| add_account(&app, &core, &added),
                class: ADD_ACCOUNT_BUTTON_CLASS,
                "data-testid": "accounts-add-{card.agent}",
                Icon { icon: PLUS, size: 13.0, "aria-hidden": "true" }
                {t!("Add account")}
            }
        }
    });
    let overrides = card.overrides.iter().map(|AgentAccountOverride { variable, .. }| {
        let text = t!("<0>{variable}</0> overrides these accounts.", variable = variable);
        rsx! {
            CardTile {
                key: "{variable}",
                class: "flex items-center gap-2",
                test_id: "accounts-override-line",
                Icon {
                    icon: TRIANGLE_EXCLAMATION_POINT,
                    size: 14.0,
                    class: "flex-shrink-0 text-warning",
                    "aria-hidden": "true",
                }
                span { class: "min-w-0 truncate text-xs text-warning",
                    {with_parts(&text, |variable| rsx! {
                        span { class: "font-mono", {variable} }
                    })}
                }
                InfoTip {
                    label: variable.clone(),
                    text: t!(
                        "{agentName} uses this variable, set where Kangentic started, ahead of any account here.",
                        agentName = &agent_name
                    ),
                }
            }
        }
    });
    rsx! {
        SettingsCard {
            icon: rsx! {
                AgentLogo { agent: card.agent.clone() }
            },
            label: agent_name.clone(),
            search_ids: ids(["accounts.list"]),
            test_id: "settings-card-accounts-{card.agent}",
            title_adornment: reading_usage.then(|| rsx! {
                Tooltip {
                    label: t!("Reading usage"),
                    describe: false,
                    draw: move |tip: Vec<Attribute>| rsx! {
                        span {
                            class: "flex flex-shrink-0 animate-spin text-fg-faint",
                            role: "status",
                            aria_label: t!("Reading usage"),
                            "data-testid": "accounts-usage-reading",
                            ..tip,
                            Icon { icon: LOADER_CIRCLE, size: 13.0, "aria-hidden": "true" }
                        }
                    },
                }
            }),
            header_action,
            {overrides}
            if card.unsupported_target {
                CardTile { class: "text-xs text-fg-muted", test_id: "accounts-remote-note",
                    {t!("{agentName} runs in WSL here, where it keeps the one login it has.", agentName = &agent_name)}
                }
            }
            DragArea {
                collision: |input| closest_center(&input),
                press_distance: DRAG_START_DISTANCE_PX,
                on_end: drops,
                SortableList { items, direction: Direction::Vertical, {rows.into_iter()} }
                DragOverlay { content: overlay }
            }
        }
    }
}
