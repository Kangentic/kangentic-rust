//! A second account of Claude signs in, the next task runs on it, and its conversations lie with those of the first one.
//!
//! The home of the first account is a folder of the test. The mock's sign-in leaves a mark in the home it is started with, and it writes
//! down with which home it ran.
use std::fs;
use std::path::Path;

use serde::Deserialize;
use serde_json::{Value, json};

use crate::agents::{Desk, settings};
use crate::counted::present;
use crate::expect::poll;
use crate::folders::Data;
use crate::page::Page;
use crate::runner::File;
use crate::sessions::wait_for_task_session;

pub const FILE: File = File::free(&[(
    "a second Claude account signs in, takes the next session, and shares the default home",
    runs_on_the_second,
)]);

const FIRST_EMAIL: &str = "default@example.com";
const PROBE: &str = "projects/mock-account-probe";

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Account {
    id: String,
    kind: String,
    status: String,
    email: Option<String>,
    folder_path: Option<String>,
}

fn accounts(page: &Page) -> Vec<Account> {
    page.read(
        "async () => (await window.electronAPI.accounts.list()).cards.find((card) => card.agent === 'claude')?.accounts ?? []",
        Value::Null,
    )
}

fn second_account(page: &Page) -> Option<Account> {
    let mut all = accounts(page).into_iter();
    all.find(|account| account.kind == "folder")
}

/// What the mock wrote about its run.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Probe {
    config_dir: String,
    session_id: String,
}

fn read_probe(folder: &Path) -> Option<Probe> {
    let mut files = fs::read_dir(folder).ok()?.flatten().map(|file| file.path());
    let file = files.find(|file| file.extension().is_some_and(|kind| kind == "json"))?;
    serde_json::from_str(&fs::read_to_string(file).ok()?).ok()
}

fn runs_on_the_second() {
    let data = Data::new("agent-accounts");
    let home = data.path().join("first-home");
    fs::create_dir_all(&home).expect("the home of the first account");
    let signed_in = json!({ "email": FIRST_EMAIL }).to_string();
    fs::write(home.join(".mock-auth.json"), signed_in).expect("a first account");
    let environment = [
        ("CLAUDE_CONFIG_DIR", home.to_str().expect("a plain path")),
        ("MOCK_CLAUDE_ACCOUNT_PROBE", "1"),
    ];
    let settings = settings(&["claude"], "default");
    let desk = Desk::open(data, "agent-accounts", &settings, &environment);
    let page = &desk.page;

    let login = page.evaluate(
        "async () => {
          window.__accountLoginEnded = [];
          window.electronAPI.accounts.onLoginEnded((event) => window.__accountLoginEnded.push(event));
          return window.electronAPI.accounts.startLogin({ agent: 'claude' });
        }",
    );
    assert_eq!(login["ok"], true);
    poll(|| page.evaluate("() => window.__accountLoginEnded.length"))
        .timeout(30_000)
        .to_be(1);
    poll(|| second_account(page).map(|account| account.status))
        .timeout(15_000)
        .to_be(Some("ok".to_owned()));

    let second = present(second_account(page), "second account");
    let email = second.email.unwrap_or_default();
    assert!(email.ends_with("@example.com"), "{email}");
    assert_ne!(email, FIRST_EMAIL);
    let all = accounts(page);
    assert!(all.iter().any(|account| account.kind == "default"));
    let folder = present(second.folder_path, "folder of the second account");
    let folder = Path::new(&folder);
    // Its conversations lie with those of the first one, through a link.
    assert!(folder.join("projects").is_symlink());

    // No session runs yet, so the switch moves none.
    let switched = page.evaluate_with(
        "async (id) => {
          const { ok, agent, moved, failed } = await window.electronAPI.accounts.switchTo(id);
          return { ok, agent, moved, failed };
        }",
        &second.id,
    );
    let wanted = json!({ "ok": true, "agent": "claude", "moved": 0, "failed": 0 });
    assert_eq!(switched, wanted);

    let task = desk.plan("Account session", "Runs on the second account");
    let session = wait_for_task_session(page, &task, 15_000);
    poll(|| {
        page.read::<Option<String>>(
            "async (id) => (await window.electronAPI.sessions.list()).find((session) => session.id === id)?.accountId ?? null",
            &session,
        )
    })
    .timeout(10_000)
    .to_be(Some(second.id.clone()));

    // The agent got the second home, and what it wrote there can be read in the first one.
    let probe = poll(|| read_probe(&home.join(PROBE)))
        .timeout(15_000)
        .until(Option::is_some)
        .expect("the probe that the poll saw");
    let real = |path: &Path| fs::canonicalize(path).expect("a folder that is there");
    let got = real(Path::new(&probe.config_dir));
    assert_eq!(got, real(folder));
    assert_ne!(got, real(&home));
    let written = folder
        .join(PROBE)
        .join(format!("{}.json", probe.session_id));
    assert!(written.exists());
}
