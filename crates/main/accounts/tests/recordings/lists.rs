//! The recordings of `fixtures/record/lists.ts`, and of the lists in `fixtures/newer/record.ts`.

use std::path::Path;
use std::sync::Mutex;

use kangentic_accounts::homes::env::build_session_env;
use kangentic_accounts::homes::key_file::{KeyFileValues, parse_key_file_text, read_key_file};
use kangentic_accounts::login::identity::{
    LoginIdentity, NO_LOGIN, decide_identity, duplicate_login_rows, is_signed_in, login_from_read,
    one_row_per_login, prefer_signed_in, same_login,
};
use kangentic_accounts::moves::move_notice::{account_move_delivery, account_move_notice};
use kangentic_accounts::moves::order::{
    automatic_order, first_reset, frees_at, has_full_window, has_room, is_near_full,
    keep_full_windows, keep_full_windows_of_idle_read, multi_account_agents,
    next_account_with_room, next_full_account, ordering_reset, top_account_with_room,
};
use kangentic_accounts::service::listed_agents::{
    listed_agents_path, read_listed_agents_file, write_listed_agents_file,
};
use kangentic_agent_common::Platform;
use kangentic_agent_common::files::SystemFiles;
use kangentic_agent_common::shared::child_env::Environment;
use kangentic_agent_launch::accounts::AccountIdentity;
use kangentic_config::outside::SafeWrite;
use kangentic_shared_domain::agent::ListedAgent;
use kangentic_shared_types::{AgentAccount, Number, RateLimitWindow};
use serde_json::{Map, Value, json};

use crate::{each_case, lock};

fn ids<'rows>(rows: impl IntoIterator<Item = &'rows AgentAccount>) -> Vec<&'rows str> {
    rows.into_iter().map(|row| row.id.as_str()).collect()
}

#[test]
fn compares_logins_as_the_original() {
    each_case("same-login", |case| {
        case.assert_returns(&same_login(&case.argument(0), &case.argument(1)));
    });
    each_case("login-from-read", |case| {
        let read = case.argument::<Value>(0);
        let text = |value: &Value| value.as_str().map(str::to_owned);
        case.assert_returns(&login_from_read(&AccountIdentity {
            signed_in: true,
            email: text(&read["email"]),
            org_id: read.get("orgId").map(text),
            plan: None,
            has_subscription: None,
        }));
    });
    assert_eq!(NO_LOGIN, LoginIdentity::default());
}

#[test]
fn decides_as_the_original_which_row_a_login_belongs_to() {
    each_case("decide-identity", |case| {
        case.assert_returns(&decide_identity(
            &case.argument(0),
            &case.argument::<Vec<AgentAccount>>(1),
            &case.argument(2),
            case.argument(3),
        ));
    });
    each_case("identity-lists", |case| {
        let accounts = case.argument::<Vec<AgentAccount>>(0);
        case.assert_returns(&json!({
            "signedIn": ids(accounts.iter().filter(|account| is_signed_in(account))),
            "preferred": prefer_signed_in(&accounts).map(|account| &account.id),
            "duplicates": ids(duplicate_login_rows(&accounts)),
            "onePerLogin": ids(one_row_per_login(&accounts)),
            "agents": multi_account_agents(&accounts),
        }));
    });
}

#[test]
fn orders_accounts_as_the_original() {
    each_case("order-lists", |case| {
        let accounts = case.argument::<Vec<AgentAccount>>(0);
        let now = case.argument::<Number>(1);
        let ordered = automatic_order(&accounts, now);
        let next: Map<String, Value> = ids(&accounts)
            .into_iter()
            .chain(["gone"])
            .map(|id| {
                let next = next_account_with_room(&ordered, id, now).map(|account| &account.id);
                (id.to_owned(), json!(next))
            })
            .collect();
        let rows: Vec<Value> = accounts
            .iter()
            .map(|row| {
                json!({
                    "room": has_room(row, now),
                    "nearFull": is_near_full(row, now),
                    "reset": ordering_reset(row, now),
                    "freesAt": frees_at(row, now),
                })
            })
            .collect();
        case.assert_returns(&json!({
            "ordered": ids(ordered.iter().copied()),
            "top": top_account_with_room(ordered.iter().copied(), now).map(|account| &account.id),
            "next": next,
            "first": first_reset(ordered.iter().copied(), now)
                .map(|(account, resets_at)| json!({ "id": account.id, "resetsAt": resets_at })),
            "rows": rows,
        }));
    });
    each_case("keep-full-windows", |case| {
        case.assert_returns(&keep_full_windows(
            &case.argument::<Vec<RateLimitWindow>>(0),
            &case.argument::<Vec<RateLimitWindow>>(1),
            case.argument(2),
        ));
    });
}

#[test]
fn reads_full_accounts_again_as_the_original() {
    each_case("newer/next-full-account", |case| {
        let accounts = case.argument::<Vec<AgentAccount>>(0);
        let now = case.argument::<Number>(1);
        let ordered = automatic_order(&accounts, now);
        let next: Map<String, Value> = ids(&accounts)
            .into_iter()
            .chain(["gone"])
            .map(|id| {
                let next = next_full_account(&ordered, id, now).map(|account| &account.id);
                (id.to_owned(), json!(next))
            })
            .collect();
        let full = accounts.iter().map(|row| has_full_window(row, now));
        case.assert_returns(&json!({ "next": next, "full": full.collect::<Vec<bool>>() }));
    });
    each_case("newer/keep-full-windows-of-idle-read", |case| {
        let times = case.argument::<Value>(2);
        let time = |name: &str| times[name].as_f64().map(Number::new);
        case.assert_returns(&keep_full_windows_of_idle_read(
            &case.argument::<Vec<RateLimitWindow>>(0),
            &case.argument::<Vec<RateLimitWindow>>(1),
            time("storedAtMs"),
            time("fetchedAtMs"),
            case.argument(3),
        ));
    });
}

#[test]
fn tells_a_moved_agent_what_the_original_tells_it() {
    each_case("account-move-notice", |case| {
        case.assert_returns(&account_move_notice(
            case.argument::<Option<String>>(0).as_deref(),
        ));
    });
    each_case("account-move-delivery", |case| {
        let input = case.argument::<Value>(0);
        let prompt = input["prompt"].as_str();
        let delivery = account_move_delivery(
            input["deliversSessionStartContext"].as_bool().unwrap(),
            input["accountName"].as_str(),
            prompt,
        );
        let mut returned = json!({});
        if let Some(prompt) = delivery.prompt {
            returned["prompt"] = json!(prompt);
        }
        if let Some(context) = delivery.session_start_context {
            returned["sessionStartContext"] = json!(context);
        }
        case.assert_returns(&returned);
    });
}

fn contents(values: &KeyFileValues) -> Value {
    json!({ "names": values.keys().collect::<Vec<_>>(), "values": values })
}

#[test]
fn reads_a_key_file_as_the_original() {
    each_case("parse-key-file", |case| {
        let values = parse_key_file_text(
            &case.argument::<String>(0),
            &case.argument::<Vec<String>>(1),
        );
        case.assert_returns(&contents(&values));
    });
    each_case("read-key-file", |case| {
        let root = tempfile::tempdir().unwrap();
        let inside = |path: &str| root.path().join(path.trim_start_matches('/'));
        for (path, text) in case.files() {
            std::fs::create_dir_all(inside(path).parent().unwrap()).unwrap();
            std::fs::write(inside(path), text).unwrap();
        }
        let path = inside(&case.argument::<String>(0));
        let values = read_key_file(
            &SystemFiles,
            path.to_str().unwrap(),
            &case.argument::<Vec<String>>(1),
        );
        case.assert_returns(&values.as_ref().map(contents));
    });
}

#[derive(Default)]
struct Written(Mutex<Vec<(String, Value, &'static str)>>);

impl SafeWrite for Written {
    fn write_json(&self, path: &Path, value: &Value, source: &'static str) -> bool {
        lock(&self.0).push((path.to_str().unwrap().to_owned(), value.clone(), source));
        true
    }
}

#[test]
fn keeps_the_listed_agents_as_the_original() {
    each_case("read-listed-agents", |case| {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("accounts-listed.json");
        if let Some(text) = case.argument::<Option<String>>(0) {
            std::fs::write(&path, text).unwrap();
        }
        case.assert_returns(&read_listed_agents_file(
            &SystemFiles,
            path.to_str().unwrap(),
        ));
    });
    for (fixture, platform) in [
        ("listed-agents-path-win32", Platform::Windows),
        ("listed-agents-path-linux", Platform::Linux),
    ] {
        each_case(fixture, |case| {
            case.assert_returns(&listed_agents_path(platform, &case.argument::<String>(0)));
        });
    }

    // What the original hands to `safeWriteJson`, which another crate owns.
    let written = Written::default();
    let agent = ListedAgent {
        agent: "claude".to_owned(),
        unsupported_target: true,
    };
    assert!(write_listed_agents_file(
        &written,
        "/config/list.json",
        &[agent]
    ));
    assert_eq!(
        *lock(&written.0),
        [(
            "/config/list.json".to_owned(),
            json!({ "agents": [{ "agent": "claude", "unsupportedTarget": true }] }),
            "accounts_listed",
        )]
    );
}

#[test]
fn puts_the_accounts_variables_over_the_adapters() {
    each_case("build-session-env", |case| {
        let adapter_env = case.raw_argument(0).filter(|env| env.get("$js").is_none());
        let adapter_env = adapter_env.and_then(|env| serde_json::from_value(env.clone()).unwrap());
        let account_env = case.argument::<Option<Environment>>(1);
        case.assert_returns(&build_session_env(adapter_env, account_env.as_ref()));
    });
}
