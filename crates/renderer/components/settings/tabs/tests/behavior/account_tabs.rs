//! The Knowledge Graph and Accounts tabs: `embedding-model-picker.spec.ts`, and the cases of `settings-accounts.spec.ts`,
//! `settings-accounts-flows.spec.ts` and `settings-accounts-own-login.spec.ts` that are about the tab. What a row or the
//! sign-in shows is tested in `ui-settings-panel`. The menus of the rows and the drag are in the walks.

use serde_json::{Value, json};

use super::driver::TabPage;
use super::with;

const STATUS: &str = "knowledgeGraph.getStatus";
const PLAN: &str = "knowledgeGraph.rebuildPlan";
const REBUILD: &str = "knowledgeGraph.rebuildIndex";
const REBUILD_BUTTON: &str = "knowledge-graph-rebuild-index";
const GRAPH_SWITCH: &str = "aria-label=Knowledge Graph@1";

fn claude() -> Value {
    json!({
        "name": "claude", "displayName": "Claude Code", "found": true, "path": "claude", "version": "2.1.88",
        "permissions": [], "defaultPermission": "acceptEdits", "supportsAnswerFromContext": true,
        "answerCapabilities": { "streaming": true, "search": true, "model": true, "effort": true, "defaultEffort": "low" },
        "capabilities": { "effortLevels": ["low", "high"], "supportsModelOverride": true, "models": ["claude-opus-5-5"] },
    })
}

fn status(model: Value, more: Value) -> Value {
    let base = json!({
        "id": "bge-small", "displayName": "bge small", "tier": "light", "approxSizeMb": 33, "dimensions": 384,
        "state": "ready",
    });
    let status =
        json!({ "indexingEnabled": true, "semantic": "hybrid", "model": with(base, model) });
    with(status, more)
}

fn sources() -> Value {
    let source = |count: u32| json!({ "count": count, "percent": null, "minutesLeft": null });
    json!({ "conversations": source(1002), "tasks": source(684), "commits": source(2419) })
}

fn summaries(more: Value) -> Value {
    let none = json!({
        "written": 0, "finishedTasks": 674, "skipped": 0, "state": "idle", "retryInMs": null, "minutesLeft": null,
        "writtenWith": [], "choice": null, "awaitingRewrite": 0,
    });
    with(none, more)
}

fn code(more: Value) -> Value {
    with(
        json!({ "state": "estimate", "files": 1488, "passages": 12186, "embedded": 0, "minutesLeft": 28 }),
        more,
    )
}

fn everything() -> Value {
    json!({ "sources": sources(), "summaries": summaries(json!({})), "code": code(json!({})) })
}

fn graph(settings: Value, status: Value) -> TabPage {
    let settings = with(
        json!({ "enabled": true, "indexingEnabled": true, "localModel": "bge-small" }),
        settings,
    );
    TabPage::open(
        "knowledgeGraph",
        json!({ "agents": [claude()], "global": { "knowledgeGraph": settings } }),
        json!({ STATUS: { "ok": status } }),
    )
}

fn text(page: &TabPage, name: &str) -> String {
    page.get(name).text
}

/// The changes of the settings since the last look.
fn written(page: &TabPage) -> Vec<Value> {
    let asked = page.asked().into_iter();
    let writes = asked.filter(|ask| ask[0] == "config.set");
    writes.map(|ask| ask[1][0].clone()).collect()
}

fn times(asked: &[Value], name: &str) -> usize {
    asked.iter().filter(|ask| ask[0] == name).count()
}

#[test]
fn a_ready_model_says_its_name_its_size_and_where_it_runs() {
    let page = graph(
        json!({}),
        status(json!({}), json!({ "activeBackend": "DirectML (GPU)" })),
    );
    assert_eq!(text(&page, "embedding-model-granite-r2"), "Best");
    assert_eq!(text(&page, "embedding-model-bge-small"), "Light");
    assert!(page.is_checked("embedding-model-bge-small"));
    assert_eq!(text(&page, "embedding-model-license-link"), "MIT");
    assert_eq!(text(&page, "embedding-model-card-label"), "Local model");
    assert_eq!(
        text(&page, "embedding-model-ready"),
        "bge small, 33 MB, DirectML (GPU)"
    );
    assert!(page.find("role=progressbar").is_none());
    assert!(page.is_checked("knowledge-graph-acceleration-auto"));
}

#[test]
fn a_model_that_is_not_there_yet_says_how_far_it_is() {
    for (state, label, value) in [
        (
            json!({ "state": "downloading", "progress": 0.42 }),
            "Downloading",
            "42%, bge small",
        ),
        (
            json!({ "state": "downloading", "progress": 0.429 }),
            "Downloading",
            "42%, bge small",
        ),
        (
            json!({ "state": "downloading", "progress": 1.2 }),
            "Downloading",
            "100%, bge small",
        ),
        (
            json!({ "state": "downloading" }),
            "Downloading",
            "0%, bge small",
        ),
        (json!({ "state": "absent" }), "Downloading", "0%, bge small"),
        (json!({ "state": "error" }), "Download failed", "bge small"),
    ] {
        let page = graph(
            json!({}),
            status(state, json!({ "semantic": "downloading" })),
        );
        assert_eq!(text(&page, "embedding-model-card-label"), label);
        assert_eq!(text(&page, "embedding-model-card-text"), value);
        assert!(page.find("embedding-model-ready").is_none());
    }
}

#[test]
fn a_choice_is_saved_by_its_id() {
    let mut page = graph(json!({}), status(json!({}), json!({})));
    page.asked();
    page.click("embedding-model-granite-r2");
    assert_eq!(
        written(&page),
        [json!({ "knowledgeGraph": { "localModel": "granite-r2" } })]
    );
    page.click("knowledge-graph-acceleration-cpu");
    assert_eq!(
        written(&page),
        [json!({ "knowledgeGraph": { "acceleration": "cpu" } })]
    );
}

#[test]
fn a_retired_model_reads_as_the_default() {
    for retired in ["bge-base", "bge-large"] {
        let page = graph(
            json!({ "localModel": retired }),
            status(json!({}), json!({})),
        );
        assert!(page.is_checked("embedding-model-granite-r2"));
        assert!(!page.is_checked("embedding-model-bge-small"));
        assert_eq!(text(&page, "embedding-model-license-link"), "Apache-2.0");
    }
}

#[test]
fn one_switch_holds_the_model_and_the_agent_and_turns_the_index_on_with_it() {
    let mut page = graph(json!({}), status(json!({}), json!({})));
    assert!(page.find("knowledge-graph-answer-agent").is_some());
    page.asked();
    page.click(GRAPH_SWITCH);
    assert_eq!(
        written(&page),
        [json!({ "knowledgeGraph": { "enabled": false } })]
    );
    assert!(page.find("knowledge-graph-answer-agent").is_none());
    assert!(page.find("embedding-model-choice").is_none());

    let mut page = graph(json!({ "indexingEnabled": false }), Value::Null);
    assert!(text(&page, "knowledge-graph-card").contains("Needs indexing"));
    assert!(!page.is_checked(GRAPH_SWITCH));
    // Nothing is asked while there is no index.
    assert_eq!(times(&page.asked(), STATUS), 0);
    page.click(GRAPH_SWITCH);
    let both = json!({ "knowledgeGraph": { "enabled": true, "indexingEnabled": true } });
    assert_eq!(written(&page), [both]);
    assert!(page.is_checked(GRAPH_SWITCH));
    assert!(page.find("embedding-model-choice").is_some());
}

#[test]
fn the_index_lists_each_source() {
    let agent = json!({ "agent": "claude", "model": "claude-opus-5-5" });
    let mut page = graph(agent, status(json!({}), everything()));
    for (source, count) in [
        ("conversations", "1,002"),
        ("tasks", "684"),
        ("commits", "2,419"),
    ] {
        assert_eq!(text(&page, &format!("index-source-{source}-value")), count);
        assert!(
            page.get(&format!("index-source-{source}-locked"))
                .is_disabled()
        );
    }
    let (summaries, code) = (
        "setting-row-knowledgeGraph.taskSummaries",
        "setting-row-knowledgeGraph.sourceCode",
    );
    assert!(page.is_checked(summaries) && page.is_checked(code));
    page.asked();
    page.click(summaries);
    assert_eq!(
        written(&page),
        [json!({ "knowledgeGraph": { "taskSummaries": false } })]
    );
    page.click(code);
    assert_eq!(
        written(&page),
        [json!({ "knowledgeGraph": { "sourceCode": false } })]
    );
    assert_eq!(text(&page, "index-source-summaries-value"), "674 tasks");
    assert_eq!(text(&page, "index-source-code-value"), "1,488 files");
}

#[test]
fn the_two_with_a_switch_say_what_they_wait_for() {
    let wait = |settings: Value| {
        let page = graph(settings, status(json!({}), everything()));
        ["index-source-summaries", "index-source-code"].map(|source| text(&page, source))
    };
    let [summaries, code] = wait(json!({}));
    assert!(summaries.contains("Needs an agent") && code.contains("Needs an agent"));
    let [summaries, code] = wait(json!({ "agent": "claude" }));
    assert!(summaries.contains("Needs a model") && !code.contains("Needs"));
    let [summaries, code] =
        wait(json!({ "agent": "claude", "model": "claude-opus-5-5", "enabled": false }));
    assert!(
        summaries.contains("Needs the Knowledge Graph")
            && code.contains("Needs the Knowledge Graph")
    );
}

#[test]
fn a_source_that_runs_or_fails_says_so() {
    let agent = || json!({ "agent": "claude", "model": "claude-opus-5-5" });
    let mut running = sources();
    running["conversations"] = json!({ "count": 1002, "percent": 40, "minutesLeft": 5 });
    let writing = json!({ "written": 148, "state": "writing", "minutesLeft": 3 });
    let indexing = json!({ "state": "indexing", "embedded": 4210, "minutesLeft": 150 });
    let more =
        json!({ "sources": running, "summaries": summaries(writing), "code": code(indexing) });
    let page = graph(agent(), status(json!({}), more));
    assert_eq!(
        text(&page, "index-source-conversations-value"),
        "40%, 5 min left"
    );
    assert_eq!(
        text(&page, "index-source-summaries-value"),
        "21%, 3 min left"
    );
    assert_eq!(text(&page, "index-source-code-value"), "34%, 2.5 hr left");
    let bar = page.get("aria-label=Source code embedded");
    assert_eq!(bar.attribute("aria-valuenow"), Some("34"));

    let failed = summaries(json!({ "written": 200, "state": "retrying", "retryInMs": 300_000 }));
    let page = graph(agent(), status(json!({}), json!({ "summaries": failed })));
    let line = text(&page, "index-source-summaries");
    assert!(line.contains("A call failed") && line.contains("retrying in 5 min"));
}

#[test]
fn a_rebuild_that_spends_nothing_starts_at_once_and_only_once() {
    let mut page = graph(json!({}), status(json!({}), json!({})));
    page.asked();
    page.click(REBUILD_BUTTON);
    assert!(page.get(REBUILD_BUTTON).is_disabled());
    page.click(REBUILD_BUTTON);
    let asked = page.asked();
    assert_eq!((times(&asked, PLAN), times(&asked, REBUILD)), (1, 0));
    page.inside(|tabs| tabs.main.release(PLAN, json!({ "summariesToRewrite": 0 })));
    assert_eq!(times(&page.asked(), REBUILD), 1);
    assert_eq!(text(&page, REBUILD_BUTTON), "Rebuilding...");
    assert!(page.find("rebuild-confirm").is_none());
    page.inside(|tabs| {
        tabs.main
            .release(REBUILD, json!({ "summariesToRewrite": 0 }))
    });
    assert_eq!(text(&page, REBUILD_BUTTON), "Rebuild");
    assert!(!page.get(REBUILD_BUTTON).is_disabled());
}

#[test]
fn a_rebuild_that_writes_summaries_again_asks_first() {
    let mut page = graph(json!({}), status(json!({}), json!({})));
    let ask = |page: &mut TabPage, count: u32| {
        page.click(REBUILD_BUTTON);
        page.inside(|tabs| {
            tabs.main
                .release(PLAN, json!({ "summariesToRewrite": count }))
        });
        text(page, "rebuild-confirm")
    };
    let question = ask(&mut page, 674);
    assert!(question.contains("Rebuild everything?"));
    assert!(question.contains(
        "Conversations, tasks, commits, summaries and source code are all rebuilt, in every project. The 674 summaries written with an earlier model are rewritten, about 68 calls in the background."
    ));
    page.click("rebuild-confirm-cancel");
    assert!(page.find("rebuild-confirm").is_none());
    assert_eq!(times(&page.asked(), REBUILD), 0);
    assert_eq!(text(&page, REBUILD_BUTTON), "Rebuild");
    let one = ask(&mut page, 1);
    assert!(one.contains(
        "The 1 summary written with an earlier model is rewritten, about 1 call in the background."
    ));
    page.click("rebuild-confirm-confirm");
    assert!(page.find("rebuild-confirm").is_none());
    assert_eq!(times(&page.asked(), REBUILD), 1);
}

#[test]
fn a_rebuild_that_fails_says_so() {
    let failing = |answers: Value| {
        let state =
            json!({ "agents": [claude()], "global": { "knowledgeGraph": { "enabled": true } } });
        let mut page = TabPage::open("knowledgeGraph", state, answers);
        page.click(REBUILD_BUTTON);
        assert!(!page.get(REBUILD_BUTTON).is_disabled());
        page.toasts()
    };
    let toasts = failing(json!({ PLAN: { "error": "The disk is full" } }));
    assert_eq!(toasts[0][1], "Rebuild didn't start");
    let toasts = failing(json!({
        PLAN: { "ok": { "summariesToRewrite": 0 } }, REBUILD: { "error": "The disk is full" },
    }));
    assert_eq!(toasts[0][1], "Couldn't rebuild the index");
}

#[test]
fn a_computer_that_cannot_run_the_model_has_no_switch_for_it() {
    let open = |arch: &str| {
        let state = json!({
            "agents": [claude()], "platform": "darwin", "arch": arch,
            "global": { "knowledgeGraph": { "enabled": true, "agent": "claude", "model": "claude-opus-5-5" } },
        });
        let answer = status(json!({}), everything());
        TabPage::open("knowledgeGraph", state, json!({ STATUS: { "ok": answer } }))
    };
    let page = open("x64");
    assert!(page.find("knowledge-graph-unsupported").is_some());
    assert!(page.find("embedding-model-choice").is_none());
    assert_eq!(text(&page, "index-source-conversations-value"), "1,002");
    assert!(text(&page, "index-source-code").contains("Unavailable"));
    let page = open("arm64");
    assert!(page.find("knowledge-graph-unsupported").is_none());
    assert!(page.is_checked(GRAPH_SWITCH));
}

#[test]
fn a_model_that_does_not_run_says_why() {
    let note = |more: Value| {
        text(
            &graph(json!({}), status(json!({}), more)),
            "semantic-status",
        )
    };
    let error = |more: Value| note(with(json!({ "semantic": "error" }), more));
    assert_eq!(
        error(json!({ "workerError": "exit 5" })),
        "The local model is unavailable - showing keyword matches. (exit 5)"
    );
    assert_eq!(
        error(json!({})),
        "The local model is unavailable - showing keyword matches."
    );
    assert_eq!(
        error(json!({ "workerError": "no binding", "workerLoadFailed": true })),
        "The local model could not load on this computer - showing keyword matches until Kangentic restarts. (no binding)"
    );
    assert_eq!(
        error(json!({ "workerLoadFailed": true })),
        "The local model could not load on this computer - showing keyword matches until Kangentic restarts."
    );
    assert_eq!(
        note(json!({ "semantic": "lexical" })),
        "Vector search is unavailable on this platform - showing keyword matches."
    );
    assert_eq!(
        note(json!({ "semantic": "lexical", "vecError": "no such module: vec0" })),
        "Vector search is unavailable - showing keyword matches. (no such module: vec0)"
    );
}

fn account(agent: &str, id: &str, more: Value) -> Value {
    let account = json!({
        "id": id, "agent": agent, "kind": "folder", "folderPath": id, "keyFilePath": null, "keyNames": [],
        "email": format!("{id}@example.com"), "orgId": null, "plan": "Max", "status": "ok", "position": 1,
        "historyPrivate": false, "lastUsage": null, "lastUsageAt": null, "absentWindowIds": [], "refusedAt": null,
        "refusalText": null, "createdAt": "2026-05-01T08:00:00.000Z",
    });
    with(account, more)
}

fn card(agent: &str, accounts: Value, more: Value) -> Value {
    let card = json!({
        "agent": agent, "kind": "folder", "activeAccountId": accounts[0]["id"], "accounts": accounts,
        "reportsUsage": true, "usageWindows": [], "signInIsInteractive": false, "switchMovesSessions": true,
        "overrides": [], "unsupportedTarget": false,
    });
    with(card, more)
}

fn two_accounts() -> Value {
    let accounts = json!([
        account("claude", "one", json!({})),
        account("claude", "two", json!({}))
    ]);
    card("claude", accounts, json!({}))
}

fn accounts(cards: Value) -> TabPage {
    let list = json!({ "cards": cards, "checked": true, "removedNames": {} });
    TabPage::open(
        "accounts",
        json!({}),
        json!({ "accounts.list": { "ok": list } }),
    )
}

#[test]
fn the_tab_reads_the_list_and_then_the_usage() {
    let mut page = TabPage::open("accounts", json!({}), json!({}));
    assert_eq!(page.asked(), [json!(["accounts.list", []])]);
    assert!(page.find("settings-card-accounts-skeleton").is_none());
    let saved = json!({ "cards": [], "checked": false, "removedNames": {} });
    page.inside(|tabs| tabs.main.release("accounts.list", saved));
    assert_eq!(page.asked(), [json!(["accounts.refreshUsage", []])]);
    // Before the check has landed an empty list says nothing yet.
    assert!(page.find("settings-card-accounts-skeleton").is_some());
    assert!(page.find("accounts-add-skeleton").is_some());
    page.inside(|tabs| tabs.main.release("accounts.refreshUsage", Value::Null));
    let checked = json!({ "cards": [two_accounts()], "checked": true, "removedNames": {} });
    assert!(page.find("settings-card-accounts-claude").is_none());
    page.inside(|tabs| tabs.main.release("accounts.list", checked));
    assert!(page.find("settings-card-accounts-skeleton").is_none());
    assert!(page.find("settings-card-accounts-claude").is_some());
    assert!(page.find("accounts-usage-reading").is_none());
}

#[test]
fn a_spinner_shows_while_the_usage_is_read() {
    let page = accounts(json!([two_accounts()]));
    assert_eq!(
        page.get("accounts-usage-reading").attribute("aria-label"),
        Some("Reading usage")
    );
}

#[test]
fn no_agent_with_accounts_says_so() {
    let page = accounts(json!([]));
    let empty = text(&page, "settings-card-accounts-empty");
    assert!(empty.contains("No agents with accounts"));
    assert!(page.find("settings-card-accounts-skeleton").is_none());
    assert!(page.find("settings-card-accounts-switching").is_none());
}

#[test]
fn the_order_and_the_switch_at_the_limit_are_saved() {
    let mut page = accounts(json!([two_accounts()]));
    let switching = text(&page, "settings-card-accounts-switching");
    assert!(switching.contains("Applies to agents that report usage: Claude Code."));
    page.asked();
    page.click("text:Manual");
    assert_eq!(
        written(&page),
        [json!({ "agent": { "accounts": { "orderMode": "manual" } } })]
    );
    page.click("text:Automatic");
    assert_eq!(
        written(&page),
        [json!({ "agent": { "accounts": { "orderMode": "automatic" } } })]
    );
    page.click("setting-row-accounts.autoSwitchAtLimit");
    assert_eq!(
        written(&page),
        [json!({ "agent": { "accounts": { "autoSwitchAtLimit": false } } })]
    );
}

#[test]
fn accounts_of_an_agent_with_no_usage_have_nothing_to_switch_for() {
    let accounts_of = json!([
        account("codex", "one", json!({})),
        account("codex", "two", json!({}))
    ]);
    let page = accounts(json!([card(
        "codex",
        accounts_of,
        json!({ "reportsUsage": false })
    )]));
    assert!(page.find("settings-card-accounts-switching").is_none());
}

#[test]
fn a_key_file_that_cannot_be_added_says_why() {
    let own = json!([
        account("codex", "own", json!({ "kind": "default" })),
        account("codex", "key", json!({ "kind": "key-file" }))
    ]);
    let mut page = accounts(json!([card("codex", own, json!({ "kind": "key-file" }))]));
    let bodies = [
        ("unsupported", "Codex CLI does not take a key file."),
        ("unreadable", "The file could not be read."),
        ("no-keys", "The file sets none of the keys Codex CLI reads."),
        ("duplicate", "That file is already in the list."),
    ];
    page.asked();
    for (reason, body) in bodies {
        page.click("accounts-add-codex");
        assert_eq!(page.asked(), [json!(["accounts.addKeyFile", ["codex"]])]);
        page.inside(|tabs| {
            tabs.main.release(
                "accounts.addKeyFile",
                json!({ "ok": false, "reason": reason }),
            );
        });
        let toasts = page.toasts();
        let toast = toasts.last().expect("a toast");
        assert_eq!(
            (&toast[1], &toast[2]),
            (&json!("Couldn't add account"), &json!(body))
        );
    }
    // Nothing was picked.
    let count = page.toasts().len();
    page.click("accounts-add-codex");
    page.inside(|tabs| tabs.main.release("accounts.addKeyFile", Value::Null));
    assert_eq!(page.toasts().len(), count);
}

#[test]
fn a_sign_in_that_does_not_start_says_so() {
    let mut page = accounts(json!([two_accounts()]));
    page.asked();
    page.click("accounts-add-claude");
    assert_eq!(
        page.asked(),
        [json!(["accounts.startLogin", [{ "agent": "claude" }]])]
    );
    page.inside(|tabs| {
        tabs.main.release(
            "accounts.startLogin",
            json!({ "ok": false, "reason": "no-cli" }),
        );
    });
    assert_eq!(
        page.toasts(),
        [json!([
            "error",
            "Couldn't start sign-in",
            "The Claude Code sign-in did not start."
        ])]
    );
}

#[test]
fn where_no_account_can_be_added_a_note_stands() {
    let one = json!([account("claude", "one", json!({}))]);
    let page = accounts(json!([card(
        "claude",
        one,
        json!({ "unsupportedTarget": true })
    )]));
    assert_eq!(
        text(&page, "accounts-remote-note"),
        "Claude Code runs in WSL here, where it keeps the one login it has."
    );
    assert!(page.find("accounts-add-claude").is_none());
}

#[test]
fn a_key_of_the_environment_gets_one_line() {
    let overrides = json!({ "overrides": [{ "variable": "FIRST_KEY", "source": "environment" }] });
    let page = accounts(json!([with(two_accounts(), overrides)]));
    let line = text(&page, "accounts-override-line");
    assert!(line.starts_with("FIRST_KEY overrides these accounts."));
}

#[test]
fn a_ready_model_with_no_backend_named_says_its_size_alone() {
    let page = graph(
        json!({}),
        status(json!({}), json!({ "activeBackend": null })),
    );
    assert_eq!(text(&page, "embedding-model-ready"), "bge small, 33 MB");
}

#[test]
fn a_status_that_comes_after_the_index_went_off_is_not_shown() {
    let state = json!({ "agents": [claude()], "global": { "knowledgeGraph": { "enabled": true, "indexingEnabled": true } } });
    let mut page = TabPage::open("knowledgeGraph", state, json!({}));
    let indexing = |on: bool| json!({ "global": { "knowledgeGraph": { "indexingEnabled": on } } });
    page.inside(|tabs| tabs.fill(&indexing(false)));
    page.inside(|tabs| tabs.fill(&indexing(true)));
    // Two wait now, and the first one that asked is the first that hears.
    let late = status(json!({}), everything());
    page.inside(|tabs| tabs.main.release(STATUS, late.clone()));
    assert_eq!(text(&page, "index-source-conversations-value"), "");
    page.inside(|tabs| tabs.main.release(STATUS, late));
    assert_eq!(text(&page, "index-source-conversations-value"), "1,002");
}

#[test]
fn removing_an_account_asks_first_and_names_it_when_it_has_a_name() {
    for (email, question) in [
        (
            json!("two@example.com"),
            "two@example.com will be removed from the account list.",
        ),
        (
            Value::Null,
            "This account will be removed from the account list.",
        ),
    ] {
        let listed = json!([
            account("claude", "one", json!({})),
            account("claude", "two", json!({ "email": email }))
        ]);
        let mut page = accounts(json!([card("claude", listed, json!({}))]));
        page.click("account-menu@1");
        page.click("account-remove");
        assert!(
            text(&page, "account-remove-confirm").contains(question),
            "{question}"
        );
        page.asked();
        page.click("account-remove-confirm-confirm");
        assert_eq!(page.asked()[0], json!(["accounts.remove", ["two"]]));
        assert!(page.find("account-remove-confirm").is_none());
    }
}
