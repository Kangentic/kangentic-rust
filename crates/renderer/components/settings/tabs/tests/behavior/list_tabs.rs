//! The Shortcuts and Prompts tabs: `settings-shortcuts.spec.ts`, `board-prompts-settings.spec.ts` and the Presets cases of
//! `popover-clipping-promote-restore-shortcuts.spec.ts`. Focus, the drags and the place of the menu are in the walks.

use serde_json::{Value, json};

use super::driver::TabPage;
use super::{ALPHA, open_project, with};

const GET_SHORTCUTS: &str = "boardConfig.getShortcuts";
const SET_SHORTCUTS: &str = "boardConfig.setShortcuts";
const GET_PROMPTS: &str = "boardConfig.getPrompts";
const APPLY: &str = "boardConfig.applyPromptChange";
const LABEL: &str = "shortcut-label";
const COMMAND: &str = "shortcut-command";

fn shortcut(id: &str, label: &str, command: &str) -> Value {
    json!({ "id": id, "label": label, "command": command, "source": "team" })
}

fn shortcuts(rows: Value) -> TabPage {
    TabPage::open(
        "shortcuts",
        with(open_project(), json!({ "shortcuts": rows })),
        json!({}),
    )
}

/// The labels in the Team file and in the Personal one.
fn labels(page: &TabPage) -> Value {
    let tabs = page.tabs();
    let files = tabs.main.files.borrow();
    let of = |rows: &[Value]| {
        rows.iter()
            .map(|row| row["label"].clone())
            .collect::<Vec<_>>()
    };
    json!([of(&files.team), of(&files.local)])
}

fn commands(page: &TabPage) -> Value {
    let tabs = page.tabs();
    let files = tabs.main.files.borrow();
    files
        .team
        .iter()
        .map(|row| row["command"].clone())
        .collect()
}

/// The ids of the rows, from top to bottom.
fn rows(page: &TabPage, prefix: &str) -> Vec<String> {
    let start = format!("{prefix}-row-");
    let elements = page.elements();
    let ids = elements
        .iter()
        .filter_map(|element| element.attribute("data-testid"));
    ids.filter_map(|id| id.strip_prefix(&start))
        .map(str::to_owned)
        .collect()
}

fn names(page: &TabPage, prefix: &str) -> Vec<String> {
    let rows = rows(page, prefix).into_iter();
    rows.map(|id| page.get(&format!("{prefix}-name-{id}")).text)
        .collect()
}

fn value(page: &TabPage, field: &str) -> String {
    page.get(field)
        .attribute("value")
        .unwrap_or_default()
        .to_owned()
}

fn fill(page: &mut TabPage, field: &str, text: &str) {
    page.type_in(field, text);
    page.leave(field);
}

/// The reads of `name` wait until the test lets one go.
fn hold(page: &mut TabPage, name: &'static str) {
    page.inside(|tabs| tabs.main.held.borrow_mut().insert(name));
}

fn release_shortcuts(page: &mut TabPage) {
    page.inside(|tabs| tabs.main.release(GET_SHORTCUTS, tabs.main.shortcuts()));
}

/// The files that were written since the last look, in that order.
fn written(page: &TabPage) -> Vec<Value> {
    let asked = page.asked().into_iter();
    let writes = asked.filter(|ask| ask[0] == SET_SHORTCUTS);
    writes.map(|ask| ask[1][1].clone()).collect()
}

#[test]
fn a_copy_stands_under_its_source() {
    let mut page = shortcuts(json!([
        shortcut("editor", "Open editor", "code ."),
        shortcut("terminal", "Open terminal", "wt")
    ]));
    page.click("shortcut-duplicate-editor");
    assert_eq!(
        labels(&page),
        json!([["Open editor", "Open editor copy", "Open terminal"], []])
    );
    assert_eq!(rows(&page, "shortcut"), ["editor", "id-1", "terminal"]);
    assert_eq!(
        (value(&page, LABEL), value(&page, COMMAND)),
        ("Open editor copy".into(), "code .".into())
    );
}

#[test]
fn the_scope_moves_a_shortcut_and_the_file_that_gains_it_is_written_first() {
    let mut page = shortcuts(json!([
        shortcut("editor", "Open editor", "code ."),
        shortcut("terminal", "Open terminal", "wt")
    ]));
    page.click("shortcut-summary-terminal");
    page.click("text:Personal");
    assert_eq!(labels(&page), json!([["Open editor"], ["Open terminal"]]));
    assert_eq!(written(&page), ["local", "team"]);
    assert_eq!(
        page.get("shortcut-tag-terminal").attribute("data-tag"),
        Some("personal")
    );
    page.click("text:Team");
    assert_eq!(written(&page), ["team", "local"]);
}

#[test]
fn what_is_typed_while_the_list_loads_again_stays() {
    let mut page = shortcuts(json!([shortcut("alpha", "Alpha", "echo")]));
    page.click("shortcut-summary-alpha");
    hold(&mut page, GET_SHORTCUTS);
    fill(&mut page, LABEL, "Alpha two");
    page.type_in(COMMAND, "echo one two");
    assert_eq!(labels(&page), json!([["Alpha two"], []]));
    release_shortcuts(&mut page);
    assert_eq!(value(&page, COMMAND), "echo one two");
    fill(&mut page, COMMAND, "echo one two three");
    assert_eq!(commands(&page), json!(["echo one two three"]));
    assert_eq!(labels(&page), json!([["Alpha two"], []]));
}

#[test]
fn one_that_is_added_and_removed_before_the_list_loads_leaves_the_file_empty() {
    let mut page = shortcuts(json!([]));
    hold(&mut page, GET_SHORTCUTS);
    page.click("add-shortcut");
    page.type_in(LABEL, "Open editor");
    fill(&mut page, COMMAND, "code .");
    assert_eq!(labels(&page), json!([["Open editor"], []]));
    page.click("shortcut-delete-id-1");
    assert_eq!(labels(&page), json!([[], []]));
    release_shortcuts(&mut page);
    release_shortcuts(&mut page);
    assert!(rows(&page, "shortcut").is_empty());
}

#[test]
fn a_new_one_writes_nothing_until_it_has_a_label_and_a_command() {
    let mut page = shortcuts(json!([]));
    page.click("add-shortcut");
    assert_eq!(
        (value(&page, LABEL), value(&page, COMMAND)),
        (String::new(), String::new())
    );
    assert_eq!(names(&page, "shortcut"), ["New shortcut"]);
    assert!(page.get("shortcut-duplicate-id-1").is_disabled());
    page.click("text:Personal");
    fill(&mut page, LABEL, "Half done");
    // Adding again keeps what is typed, in a row that starts anew.
    page.click("add-shortcut");
    assert_eq!(value(&page, LABEL), "Half done");
    assert_eq!(rows(&page, "shortcut"), ["id-2"]);
    page.click("shortcut-delete-id-2");
    assert!(rows(&page, "shortcut").is_empty());
    page.click("add-shortcut");
    fill(&mut page, LABEL, "Half done");
    page.close();
    assert_eq!(page.asked(), Vec::<Value>::new());
}

#[test]
fn a_new_one_goes_to_the_file_of_its_scope() {
    let mut page = shortcuts(json!([]));
    for (label, command) in [("Mine", "wt"), ("Ours", "code .")] {
        page.click("add-shortcut");
        page.click("text:Personal");
        page.type_in(LABEL, label);
        fill(&mut page, COMMAND, command);
    }
    assert_eq!(labels(&page), json!([[], ["Mine", "Ours"]]));
    page.click("text:Team");
    assert_eq!(labels(&page), json!([["Ours"], ["Mine"]]));
    assert_eq!(names(&page, "shortcut"), ["Ours", "Mine"]);
    assert_eq!(value(&page, LABEL), "Ours");
}

#[test]
fn a_saved_command_cannot_be_cleared_and_a_blank_one_in_the_file_stays() {
    let mut page = shortcuts(json!([
        shortcut("alpha", "Alpha", "echo"),
        shortcut("blank", "New Action", ""),
        shortcut("omega", "Omega", "ls")
    ]));
    page.click("shortcut-summary-alpha");
    fill(&mut page, COMMAND, "");
    assert_eq!(
        page.get("shortcut-error").text,
        "Enter a label and a command."
    );
    page.click("shortcut-summary-alpha");
    assert!(page.find("shortcut-error").is_some());
    assert_eq!(page.asked(), Vec::<Value>::new());
    page.click("shortcut-summary-omega");
    assert!(page.find("shortcut-error").is_none());
    fill(&mut page, COMMAND, "ls -la");
    assert_eq!(commands(&page), json!(["echo", "", "ls -la"]));
    page.click("shortcut-summary-alpha");
    assert_eq!(value(&page, COMMAND), "echo");
}

/// One without a command is not here: the type of `shared-types` needs one.
fn by_hand() -> TabPage {
    shortcuts(json!([
        shortcut("dup", "First", "echo first"),
        shortcut("dup", "Second", "echo second"),
        { "label": "Loose", "command": "echo loose", "source": "team" },
        shortcut("nocmd", "No command", "")
    ]))
}

#[test]
fn those_written_by_hand_each_have_a_row_of_their_own() {
    let mut page = by_hand();
    assert_eq!(rows(&page, "shortcut"), ["dup", "id-1", "id-2", "nocmd"]);
    page.click("shortcut-summary-dup");
    fill(&mut page, LABEL, "First edited");
    assert_eq!(
        labels(&page),
        json!([["First edited", "Second", "Loose", "No command"], []])
    );
    let mut page = by_hand();
    page.click("shortcut-delete-id-1");
    assert_eq!(labels(&page), json!([["First", "Loose", "No command"], []]));
    let mut page = by_hand();
    hold(&mut page, GET_SHORTCUTS);
    page.click("shortcut-summary-id-2");
    fill(&mut page, COMMAND, "echo loose two");
    release_shortcuts(&mut page);
    assert_eq!(
        (value(&page, LABEL), value(&page, COMMAND)),
        ("Loose".into(), "echo loose two".into())
    );
    let mut page = by_hand();
    page.click("shortcut-summary-nocmd");
    fill(&mut page, LABEL, "No command two");
    assert!(page.find("shortcut-error").is_some());
    fill(&mut page, COMMAND, "echo set");
    assert!(page.find("shortcut-error").is_none());
    assert_eq!(commands(&page)[3], "echo set");
}

#[test]
fn a_refused_move_is_sent_again_when_a_field_is_left() {
    let refusal = "kangentic.local.json could not be read, so this change was not saved to it.";
    let mut page = TabPage::open(
        "shortcuts",
        with(
            open_project(),
            json!({ "shortcuts": [shortcut("alpha", "Alpha", "echo")] }),
        ),
        json!({ SET_SHORTCUTS: { "error": refusal } }),
    );
    hold(&mut page, GET_SHORTCUTS);
    page.click("shortcut-summary-alpha");
    page.click("text:Personal");
    assert_eq!(labels(&page), json!([["Alpha"], []]));
    assert_eq!(
        page.toasts(),
        [json!(["error", "Couldn't save shortcuts", refusal])]
    );
    page.inside(|tabs| tabs.main.answers.borrow_mut().clear());
    page.leave(LABEL);
    assert_eq!(labels(&page), json!([[], ["Alpha"]]));
}

#[test]
fn an_edit_that_is_open_is_saved_when_the_panel_closes() {
    let mut page = shortcuts(json!([shortcut("alpha", "Alpha", "echo")]));
    page.click("shortcut-summary-alpha");
    page.type_in(COMMAND, "echo two");
    page.close();
    assert_eq!(commands(&page), json!(["echo two"]));
}

const REVIEW_BOARD: &str = "starter:review-board";
const RIGHT_SIZE: &str = "starter:right-size-models";
const STARTERS: [&str; 4] = [
    REVIEW_BOARD,
    RIGHT_SIZE,
    "starter:review-backlog",
    "starter:suggest-prompts",
];
const NAME: &str = "board-prompt-name";
const BODY: &str = "board-prompt-body";

fn prompts() -> TabPage {
    TabPage::open("boardPrompts", open_project(), json!({}))
}

/// The changes since the last look, each for the open project.
fn changes(page: &TabPage) -> Vec<Value> {
    let asked = page.asked().into_iter();
    asked
        .map(|ask| {
            assert_eq!((&ask[0], &ask[1][0]), (&json!(APPLY), &json!(ALPHA)));
            ask[1][1].clone()
        })
        .collect()
}

fn tag(page: &TabPage, id: &str) -> String {
    let tag = page.get(&format!("board-prompt-tag-{id}"));
    tag.attribute("data-tag").unwrap_or_default().to_owned()
}

fn add(page: &mut TabPage, name: &str, body: &str) {
    page.click("board-prompt-new");
    fill(page, NAME, name);
    fill(page, BODY, body);
}

fn release_prompts(page: &mut TabPage) {
    page.inside(|tabs| {
        let files = json!(tabs.main.files.borrow().prompts);
        tabs.main.release(GET_PROMPTS, files);
    });
}

#[test]
fn the_starters_are_listed_as_built_in() {
    let page = prompts();
    assert_eq!(rows(&page, "board-prompt"), STARTERS);
    assert!(STARTERS.iter().all(|id| tag(&page, id) == "built-in"));
    assert_eq!(names(&page, "board-prompt")[0], "Review my board");
}

#[test]
fn a_prompt_is_added_copied_and_removed() {
    let mut page = prompts();
    page.click("board-prompt-new");
    assert!(page.find("board-prompt-editor-new").is_some());
    fill(&mut page, NAME, "Weekly review");
    assert!(changes(&page).is_empty());
    fill(&mut page, BODY, "Look at the week.");
    assert!(page.find("board-prompt-editor-new").is_none());
    let new = json!({
        "id": "id-1", "name": "Weekly review", "body": "Look at the week.", "icon": "message-square-text",
    });
    assert_eq!(
        changes(&page),
        [json!({ "kind": "create", "prompt": new, "scope": "team" })]
    );
    assert_eq!(tag(&page, "id-1"), "team");

    page.click("board-prompt-duplicate-id-1");
    let place = rows(&page, "board-prompt")
        .iter()
        .position(|id| id == "id-1")
        .expect("the first");
    assert_eq!(rows(&page, "board-prompt")[place + 1], "id-2");
    assert_eq!(
        (value(&page, NAME), value(&page, BODY)),
        ("Weekly review copy".into(), "Look at the week.".into())
    );
    assert_eq!(changes(&page)[0]["position"], json!(place + 2));

    page.click("board-prompt-delete-id-2");
    page.click("board-prompt-delete-confirm-cancel");
    assert_eq!(rows(&page, "board-prompt").len(), 6);
    page.click("board-prompt-delete-id-2");
    page.click("board-prompt-delete-confirm-confirm");
    assert_eq!(changes(&page), [json!({ "kind": "delete", "id": "id-2" })]);
    assert_eq!(rows(&page, "board-prompt").len(), 5);
    assert!(page.find(NAME).is_none());
}

#[test]
fn a_starter_is_edited_in_its_place_and_moves_between_the_files() {
    let mut page = prompts();
    page.click(&format!("board-prompt-summary-{REVIEW_BOARD}"));
    fill(&mut page, BODY, "Check the board for stuck cards.");
    assert_eq!(tag(&page, REVIEW_BOARD), "team");
    let sent = changes(&page);
    assert_eq!(
        (sent.len(), &sent[0]["kind"], &sent[0]["scope"]),
        (1, &json!("update"), &Value::Null)
    );
    assert_eq!(
        sent[0]["prompt"]["body"],
        "Check the board for stuck cards."
    );
    page.click("text:Personal");
    assert_eq!(tag(&page, REVIEW_BOARD), "personal");
    assert_eq!(changes(&page)[0]["scope"], "personal");
    page.click(&format!("board-prompt-summary-{REVIEW_BOARD}"));
    assert!(page.find(BODY).is_none());
    assert!(changes(&page).is_empty());
}

#[test]
fn a_removed_starter_comes_back_from_the_presets() {
    let mut page = prompts();
    page.click(&format!("board-prompt-delete-{RIGHT_SIZE}"));
    assert_eq!(rows(&page, "board-prompt").len(), 3);
    assert!(page.find("board-prompt-delete-confirm-confirm").is_none());
    changes(&page);
    page.click("board-prompt-presets");
    let listed = |page: &TabPage, id: &str| {
        let row = page.get(&format!("board-prompt-preset-{id}"));
        row.attribute("data-listed").map(str::to_owned)
    };
    assert_eq!(listed(&page, "right-size-models").as_deref(), Some("false"));
    assert_eq!(listed(&page, "review-backlog").as_deref(), Some("true"));
    page.click("board-prompt-preset-review-backlog");
    assert!(changes(&page).is_empty());
    page.click("board-prompt-preset-right-size-models");
    assert_eq!(
        changes(&page),
        [json!({ "kind": "add-starter", "starterId": "right-size-models" })]
    );
    assert_eq!(tag(&page, RIGHT_SIZE), "built-in");
}

#[test]
fn a_draft_stays_when_it_was_not_written() {
    let mut page = prompts();
    page.click(&format!("board-prompt-summary-{REVIEW_BOARD}"));
    page.inside(|tabs| {
        let refusal = json!({ APPLY: { "error": "The board file is not writable." } });
        let answers = serde_json::from_value(refusal).expect("answers");
        tabs.main.answers.replace(answers);
    });
    fill(&mut page, BODY, "A draft the file refused.");
    assert_eq!(
        page.toasts()[0],
        json!([
            "error",
            "Setting not saved",
            "The board file is not writable."
        ])
    );
    assert_eq!(
        page.tabs().app.toasts.get().toasts[0].duration_ms.get(),
        12_000.0
    );
    assert_eq!(
        (value(&page, BODY), tag(&page, REVIEW_BOARD)),
        ("A draft the file refused.".into(), "built-in".into())
    );
    page.inside(|tabs| tabs.main.answers.borrow_mut().clear());
    page.leave(BODY);
    assert_eq!(
        (value(&page, BODY), tag(&page, REVIEW_BOARD)),
        ("A draft the file refused.".into(), "team".into())
    );
}

#[test]
fn a_prompt_that_is_saved_twice_before_the_list_loads_is_made_once() {
    let mut page = prompts();
    hold(&mut page, GET_PROMPTS);
    add(&mut page, "Double check", "First message.");
    // Leaving a field again sends nothing.
    page.leave(NAME);
    fill(&mut page, BODY, "Second message.");
    let sent = changes(&page);
    let kinds: Vec<&Value> = sent.iter().map(|change| &change["kind"]).collect();
    assert_eq!(kinds, ["create", "update"]);
    assert!(page.find("board-prompt-editor-new").is_some());
    release_prompts(&mut page);
    release_prompts(&mut page);
    assert_eq!(rows(&page, "board-prompt").len(), 5);
    assert_eq!(value(&page, BODY), "Second message.");
}

#[test]
fn a_prompt_that_cannot_be_saved_says_why() {
    let mut page = prompts();
    page.click(&format!("board-prompt-summary-{REVIEW_BOARD}"));
    fill(&mut page, NAME, "");
    let error = "board-prompt-error";
    assert_eq!(
        page.get(error).text,
        "Enter a name and a plain-text message."
    );
    // It stays open until it can be saved.
    page.click(&format!("board-prompt-summary-{REVIEW_BOARD}"));
    assert!(page.find(BODY).is_some());
    assert!(changes(&page).is_empty());
    fill(&mut page, NAME, "Right-size models");
    assert_eq!(
        page.get(error).text,
        "Another prompt already has this name."
    );
    page.type_in(NAME, "Mine");
    assert!(page.find(error).is_none());
    page.inside(|tabs| {
        let stale = json!({ APPLY: { "ok": { "ok": false, "reason": "stale" } } });
        let answers = serde_json::from_value(stale).expect("answers");
        tabs.main.answers.replace(answers);
    });
    page.leave(NAME);
    let stale = "This prompt changed elsewhere. Open it again to edit it.";
    assert_eq!(page.get(error).text, stale);
}

#[test]
fn a_prompt_that_is_open_is_saved_when_the_panel_closes() {
    let mut page = prompts();
    page.click(&format!("board-prompt-summary-{REVIEW_BOARD}"));
    page.type_in(BODY, "Typed last.");
    page.close();
    assert_eq!(changes(&page)[0]["prompt"]["body"], "Typed last.");
}

#[test]
fn a_failure_after_the_panel_closed_still_shows() {
    let mut page = TabPage::open(
        "boardPrompts",
        open_project(),
        json!({ APPLY: { "error": "The board file is not writable." } }),
    );
    page.click(&format!("board-prompt-summary-{REVIEW_BOARD}"));
    page.type_in(BODY, "Typed last.");
    page.close();
    assert_eq!(page.toasts().len(), 1);
}

#[test]
fn a_save_waits_for_the_one_before_it() {
    let mut page = shortcuts(json!([shortcut("alpha", "Alpha", "echo")]));
    hold(&mut page, SET_SHORTCUTS);
    page.click("shortcut-summary-alpha");
    fill(&mut page, COMMAND, "echo one");
    fill(&mut page, COMMAND, "echo two");
    let sent = page.asked();
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert_eq!(sent[0][1][0][0]["command"], "echo one");
    page.inside(|tabs| tabs.main.release(SET_SHORTCUTS, Value::Null));
    let sent = page.asked();
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert_eq!(sent[0][1][0][0]["command"], "echo two");
    assert_eq!(value(&page, COMMAND), "echo two");
}

#[test]
fn a_copy_with_no_command_waits_for_one() {
    let mut page = shortcuts(json!([
        shortcut("blank", "New Action", ""),
        shortcut("omega", "Omega", "ls")
    ]));
    page.click("shortcut-duplicate-blank");
    assert_eq!(rows(&page, "shortcut"), ["blank", "omega", "id-1"]);
    assert_eq!(value(&page, LABEL), "New Action copy");
    assert!(page.asked().is_empty());
    fill(&mut page, COMMAND, "echo");
    assert_eq!(
        labels(&page),
        json!([["New Action", "Omega", "New Action copy"], []])
    );
}

#[test]
fn a_label_of_spaces_is_no_label() {
    let mut page = shortcuts(json!([]));
    page.click("add-shortcut");
    page.type_in(LABEL, "  ");
    fill(&mut page, COMMAND, "echo");
    assert!(page.asked().is_empty());
}

#[test]
fn a_new_one_for_the_team_stands_above_the_personal_ones() {
    let mine = json!({ "id": "mine", "label": "Mine", "command": "wt", "source": "local" });
    let mut page = shortcuts(json!([mine]));
    page.click("add-shortcut");
    assert_eq!(rows(&page, "shortcut"), ["id-1", "mine"]);
    page.click("text:Personal");
    assert_eq!(rows(&page, "shortcut"), ["mine", "id-1"]);
}

/// Both rows open together, as the original's do.
#[test]
fn a_prompt_with_the_id_of_another_has_a_row_of_its_own() {
    let own = |name: &str| json!({ "id": "same", "name": name, "message": format!("Say {name}.") });
    let files = json!({ "team": [own("Ours")], "local": [own("Mine")] });
    let state = with(open_project(), json!({ "prompts": files }));
    let mut page = TabPage::open("boardPrompts", state, json!({}));
    let same = |page: &TabPage| {
        let rows = rows(page, "board-prompt").into_iter();
        rows.filter(|id| id == "same").count()
    };
    assert_eq!(same(&page), 2);
    page.click("board-prompt-summary-same");
    assert!(page.find(&format!("{NAME}@1")).is_some());
    page.click("board-prompt-summary-same");
    assert!(page.find(NAME).is_none());
    assert_eq!(same(&page), 2);
}

#[test]
fn a_new_prompt_that_was_refused_is_sent_again() {
    let mut page = TabPage::open(
        "boardPrompts",
        open_project(),
        json!({ APPLY: { "error": "The board file is not writable." } }),
    );
    add(&mut page, "Weekly review", "Look at the week.");
    let refused = page.asked();
    assert_eq!(refused[0][1][1]["kind"], "create", "{refused:?}");
    assert!(page.find("board-prompt-editor-new").is_some());
    page.inside(|tabs| tabs.main.answers.borrow_mut().clear());
    page.leave(BODY);
    assert_eq!(changes(&page)[0]["kind"], "create");
    assert_eq!(tag(&page, "id-1"), "team");
}

#[test]
fn a_copy_that_was_refused_leaves_the_open_prompt_open() {
    let mut page = TabPage::open(
        "boardPrompts",
        open_project(),
        json!({ APPLY: { "error": "The board file is not writable." } }),
    );
    page.click(&format!("board-prompt-summary-{REVIEW_BOARD}"));
    let body = value(&page, BODY);
    page.click(&format!("board-prompt-duplicate-{RIGHT_SIZE}"));
    assert_eq!(rows(&page, "board-prompt"), STARTERS);
    assert_eq!(value(&page, BODY), body);
}
