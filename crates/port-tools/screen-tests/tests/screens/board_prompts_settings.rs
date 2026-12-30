//! The Prompts tab of the settings. Without these a prompt that somebody typed can be lost or saved twice, a removed starter does not
//! come back, or the list shows another order than the one that was saved.
use serde_json::{Value, json};

use crate::app::{create_project, launch_page, settle_frames};
use crate::expect::{expect, poll};
use crate::locator::{Click, Find, Locator, Role};
use crate::page::Page;
use crate::runner::File;
use crate::values::{assert_matches, matches};

pub const FILE: File = File::free(&[
    (
        "Prompts lists the starters, and Add prompt, Duplicate and Remove work on your own",
        own_prompts,
    ),
    (
        "Prompts edits a starter in place, moves its scope, and restores a removed starter from Presets",
        starters_in_place,
    ),
    (
        "Prompts reorder from the grip, and a write that fails returns the list to its saved order",
        reorder,
    ),
    (
        "Prompts keeps a typed draft when its write fails, and saves it once the write works",
        draft_is_kept,
    ),
    (
        "Prompts shows a dragged order at once and keeps it until the list reads the write back",
        order_at_once,
    ),
    (
        "Prompts creates a new prompt once when it is saved twice before the list reloads",
        created_once,
    ),
    (
        "Prompts ignores a change pushed for another project and follows one for its own",
        change_of_another_project,
    ),
    (
        "Prompts rows open from the keyboard: Tab reaches the name, Enter opens the editor",
        by_keyboard,
    ),
    (
        "Settings keeps the tab the user clicked when a delayed echo of the last tab arrives",
        delayed_echo,
    ),
]);

/// What the test id of a row has before the id of its prompt.
const ROW: &str = "board-prompt-row-";

/// The ids of the starters in the order of the list: Review my board, Right-size models, Review my backlog, Suggest prompts to save.
const STARTERS: [&str; 4] = [
    "starter:review-board",
    "starter:right-size-models",
    "starter:review-backlog",
    "starter:suggest-prompts",
];

/// The tab, open in the settings of a new project.
struct Prompts {
    page: Page,
    library: Locator,
}

impl Prompts {
    #[track_caller]
    fn open(project: &str) -> Self {
        let page = launch_page();
        create_project(&page, project);
        page.get_by_test_id("settings-button").click();
        page.get_by_test_id("settings-tab-list")
            .get_by_role(&Role::exactly("button", "Prompts"))
            .click();
        let library = page.get_by_test_id("settings-card-boardPrompts");
        expect(&library).to_be_visible();
        Self { page, library }
    }

    fn rows(&self) -> Locator {
        self.library.locator(&format!(r#"[data-testid^="{ROW}"]"#))
    }

    /// A part of the row of a prompt, such as `row` or `tag`.
    fn part(&self, part: &str, prompt: &str) -> Locator {
        self.library
            .get_by_test_id(&format!("board-prompt-{part}-{prompt}"))
    }

    /// The fields of the open editor.
    fn name(&self) -> Locator {
        self.library.get_by_test_id("board-prompt-name")
    }

    fn body(&self) -> Locator {
        self.library.get_by_test_id("board-prompt-body")
    }

    #[track_caller]
    fn expect_tag(&self, prompt: &str, tag: &str) {
        expect(&self.part("tag", prompt)).to_have_attribute("data-tag", tag);
    }

    /// The prompts of the list, from top to bottom.
    #[track_caller]
    fn row_ids(&self) -> Vec<String> {
        let ids = self
            .rows()
            .evaluate_all("(rows) => rows.map((row) => row.getAttribute('data-testid') ?? '')");
        let ids: Vec<String> = serde_json::from_value(ids).expect("a list of ids");
        ids.iter().map(|id| id.replacen(ROW, "", 1)).collect()
    }

    /// Every change that the page had the core write.
    #[track_caller]
    fn changes(&self) -> Vec<Value> {
        self.page.read(
            "() => (window.__mockPromptChanges ?? []).map((entry) => entry.change)",
            (),
        )
    }

    #[track_caller]
    fn last_change(&self) -> Value {
        self.changes().pop().unwrap_or_default()
    }

    /// Has each write fail from now on, or work again.
    #[track_caller]
    fn refuse_writes(&self, are_refused: bool) {
        self.page.evaluate_with(
            "(areRefused) => {
              window.__mockPromptChangeRejects = areRefused ? 'The board file is not writable.' : undefined;
            }",
            are_refused,
        );
    }

    #[track_caller]
    fn expect_not_saved(&self) {
        let toast = self.page.get_by_test_id("toast");
        expect(&toast.having_text("Setting not saved")).to_be_visible();
    }

    /// Drags a prompt over the one above it, by the mouse.
    #[track_caller]
    fn move_up(&self, prompt: &str, above: &str) {
        let grip = self.part("grip", prompt).bounding_box();
        let above = self.part("row", above).bounding_box();
        let x = grip.x + grip.width / 2.0;
        let y = grip.y + grip.height / 2.0;
        self.page.mouse_move(x, y);
        self.page.mouse_down();
        self.page.mouse_move_in(x, y - 12.0, 4);
        self.page
            .mouse_move_in(x, above.y + above.height / 2.0 - 4.0, 10);
        self.page.mouse_up();
    }

    /// Keeps the path of each read of the prompts. While `is_held`, a read is answered only after `release_reads`, with what was saved
    /// when it was asked for.
    #[track_caller]
    fn watch_reads(&self, is_held: bool) {
        self.page.evaluate_with(
            "(isHeld) => {
              const boardConfig = window.electronAPI.boardConfig;
              const read = boardConfig.getPrompts.bind(boardConfig);
              let release = () => {};
              const gate = new Promise((resolve) => { release = resolve; });
              let holds = isHeld;
              window.__promptReads = [];
              window.__releasePromptReads = () => { holds = false; release(); };
              boardConfig.getPrompts = async (projectPath) => {
                window.__promptReads.push(projectPath);
                const result = await read(projectPath);
                if (holds) await gate;
                return result;
              };
            }",
            is_held,
        );
    }

    #[track_caller]
    fn release_reads(&self) {
        self.page
            .evaluate("() => { window.__releasePromptReads(); }");
    }

    #[track_caller]
    fn reads(&self) -> Vec<String> {
        self.page.read("() => window.__promptReads", ())
    }
}

/// The id of the prompt that a row shows.
#[track_caller]
fn id_of(row: &Locator) -> String {
    let id = row.get_attribute("data-testid").unwrap_or_default();
    id.replacen(ROW, "", 1)
}

fn own_prompts() {
    let prompts = Prompts::open("Prompt Alpha");
    let Prompts { page, library } = &prompts;
    let (rows, name, body) = (prompts.rows(), prompts.name(), prompts.body());
    let editor = library.get_by_test_id("board-prompt-editor-new");
    let starters = STARTERS;

    expect(&rows).to_have_count(4);
    assert_eq!(prompts.row_ids(), starters);
    for prompt in &starters {
        prompts.expect_tag(prompt, "built-in");
    }
    expect(&rows.first()).to_contain_text("Review my board");
    expect(&library.get_by_text("Plan a workflow")).to_have_count(0);
    expect(&library.get_by_test_id("board-prompt-restore")).to_have_count(0);

    library.get_by_test_id("board-prompt-new").click();
    expect(&editor).to_be_visible();
    expect(&name).to_be_focused();
    // A name alone is no prompt yet, so nothing is written before the message is there too.
    name.fill("Weekly review");
    body.fill("Look at the week.");
    name.click();
    expect(&editor).to_have_count(0);
    let own_row = rows.having_text("Weekly review");
    expect(&own_row).to_have_count(1);
    let own = id_of(&own_row);
    prompts.expect_tag(&own, "team");
    let created = json!({
        "kind": "create",
        "scope": "team",
        "prompt": { "name": "Weekly review", "body": "Look at the week." },
    });
    assert_matches(&prompts.last_change(), &created);

    prompts.part("duplicate", &own).click();
    expect(&rows).to_have_count(6);
    expect(&name).to_have_value("Weekly review copy");
    expect(&body).to_have_value("Look at the week.");
    let ids = prompts.row_ids();
    let below = ids.iter().skip_while(|id| **id != own).nth(1);
    let copy = below.cloned().unwrap_or_default();
    assert!(!copy.is_empty(), "no copy below {own} in {ids:?}");
    expect(&prompts.part("row", &copy)).to_contain_text("Weekly review copy");

    // To remove one of your own asks first.
    let confirm = page.get_by_test_id("board-prompt-delete-confirm-confirm");
    prompts.part("delete", &copy).click();
    page.get_by_test_id("board-prompt-delete-confirm-cancel")
        .click();
    expect(&prompts.part("row", &copy)).to_be_visible();
    prompts.part("delete", &copy).click();
    confirm.click();
    expect(&prompts.part("row", &copy)).to_have_count(0);
    prompts.part("delete", &own).click();
    confirm.click();
    expect(&rows).to_have_count(4);

    long_prompt(&prompts, &starters[0]);
}

/// A very long prompt keeps its row on one line, with every button in it.
#[track_caller]
fn long_prompt(prompts: &Prompts, usual: &str) {
    let (name, body) = (prompts.name(), prompts.body());
    prompts.library.get_by_test_id("board-prompt-new").click();
    // The 80 letters that a name can have, here the widest ones and no place to break.
    name.fill(&format!("Longname{}", "W".repeat(72)));
    body.fill(&"Look at the whole week, day by day. ".repeat(200));
    name.click();
    let long_row = prompts.rows().having_text("Longname");
    expect(&long_row).to_have_count(1);
    let long = id_of(&long_row);
    // This closes the editor, so the row is as high as any other.
    prompts.part("summary", &long).click();
    expect(&body).to_have_count(0);
    let is_cut = prompts
        .part("name", &long)
        .evaluate("(element) => element.scrollWidth > element.clientWidth");
    assert_eq!(is_cut, true);

    let long_area = prompts.part("row", &long).bounding_box();
    let usual_area = prompts.part("row", usual).bounding_box();
    let (higher, wider) = (
        long_area.height - usual_area.height,
        long_area.width - usual_area.width,
    );
    assert!(higher.abs() < 2.0, "the row is {higher} higher than others");
    assert!(wider.abs() < 2.0, "the row is {wider} wider than others");
    let end = long_area.x + long_area.width;
    for part in ["tag", "duplicate", "delete"] {
        let area = prompts.part(part, &long).bounding_box();
        assert!(area.width > 0.0, "{part} has no width");
        let part_end = area.x + area.width;
        assert!(
            part_end <= end + 1.0,
            "{part} ends at {part_end} and the row at {end}"
        );
    }
}

fn starters_in_place() {
    let prompts = Prompts::open("Prompt Beta");
    let Prompts { page, library } = &prompts;
    let body = prompts.body();
    let [review_board, right_size_models, ..] = STARTERS;
    expect(&prompts.rows()).to_have_count(4);

    // A changed starter goes into the file of the team.
    prompts.part("summary", &review_board).click();
    body.fill("Check the board for stuck cards.");
    prompts.name().click();
    prompts.expect_tag(&review_board, "team");
    let updated = json!({
        "kind": "update",
        "prompt": { "id": review_board, "body": "Check the board for stuck cards." },
    });
    assert_matches(&prompts.last_change(), &updated);
    let is_in_team_file = || {
        page.evaluate(
            "async () => {
              const { team } = await window.electronAPI.boardConfig.getPrompts('/mock/projects/Prompt Beta');
              return team.some((entry) => (
                entry.starter === 'review-board' && entry.message === 'Check the board for stuck cards.'
              ));
            }",
        )
    };
    poll(is_in_team_file).to_be(true);

    library
        .get_by_test_id("board-prompt-scope")
        .get_by_role(&Role::named("radio", "Personal"))
        .click();
    prompts.expect_tag(&review_board, "personal");
    let is_only_in_own_file = || {
        page.evaluate(
            "async () => {
              const { team, local } = await window.electronAPI.boardConfig.getPrompts('/mock/projects/Prompt Beta');
              const isIn = (file) => file.some((entry) => entry.starter === 'review-board');
              return isIn(local) && !isIn(team);
            }",
        )
    };
    poll(is_only_in_own_file).to_be(true);
    // This closes the editor.
    prompts.part("summary", &review_board).click();
    expect(&body).to_have_count(0);

    // To remove a starter asks nothing, because Presets brings it back.
    prompts.part("delete", &right_size_models).click();
    expect(&prompts.part("row", &right_size_models)).to_have_count(0);
    expect(&page.get_by_test_id("board-prompt-delete-confirm-confirm")).to_have_count(0);

    library.get_by_test_id("board-prompt-presets").click();
    let menu = page.get_by_test_id("board-prompt-presets-menu");
    expect(&menu).to_be_visible();
    let removed = menu.get_by_test_id("board-prompt-preset-right-size-models");
    let listed = menu.get_by_test_id("board-prompt-preset-review-backlog");
    expect(&removed).to_have_attribute("data-listed", "false");
    expect(&listed).to_have_attribute("data-listed", "true");

    // One that is in the list already does nothing, and the menu stays open. It is disabled, so a usual click would wait forever.
    let before = prompts.changes().len();
    listed.click_with(Click {
        force: true,
        ..Click::default()
    });
    expect(&menu).to_be_visible();
    assert_eq!(prompts.changes().len(), before);

    removed.click();
    expect(&menu).to_have_count(0);
    expect(&prompts.part("row", &right_size_models)).to_be_visible();
    prompts.expect_tag(&right_size_models, "built-in");
    let added = json!({ "kind": "add-starter", "starterId": "right-size-models" });
    assert_matches(&prompts.last_change(), &added);
}

fn reorder() {
    let prompts = Prompts::open("Prompt Epsilon");
    assert_eq!(prompts.row_ids(), STARTERS);
    let [
        review_board,
        right_size_models,
        review_backlog,
        suggest_prompts,
    ] = STARTERS;

    prompts.move_up(review_backlog, right_size_models);
    let reordered = [
        review_board,
        review_backlog,
        right_size_models,
        suggest_prompts,
    ];
    poll(|| prompts.row_ids()).to_be(reordered);
    let written = json!({ "kind": "reorder", "ids": reordered });
    poll(|| prompts.last_change()).until(|change| matches(change, &written));

    prompts.refuse_writes(true);
    prompts.move_up(right_size_models, review_backlog);
    prompts.expect_not_saved();
    poll(|| prompts.row_ids()).to_be(reordered);
}

fn draft_is_kept() {
    let prompts = Prompts::open("Prompt Gamma");
    let (name, body) = (prompts.name(), prompts.body());
    let [review_board, ..] = STARTERS;

    prompts.part("summary", &review_board).click();
    prompts.refuse_writes(true);
    body.fill("A draft the file refused.");
    name.click();
    prompts.expect_not_saved();
    expect(&body).to_have_value("A draft the file refused.");
    prompts.expect_tag(&review_board, "built-in");

    prompts.refuse_writes(false);
    body.focus();
    name.click();
    prompts.expect_tag(&review_board, "team");
    expect(&body).to_have_value("A draft the file refused.");
}

fn order_at_once() {
    let prompts = Prompts::open("Prompt Theta");
    assert_eq!(prompts.row_ids(), STARTERS);
    let [
        review_board,
        right_size_models,
        review_backlog,
        suggest_prompts,
    ] = STARTERS;
    prompts.watch_reads(true);

    prompts.move_up(review_backlog, right_size_models);
    let reordered = [
        review_board,
        review_backlog,
        right_size_models,
        suggest_prompts,
    ];
    poll(|| prompts.row_ids()).to_be(reordered);
    // The change is written and announced, and the list has not read it back. Until then it may not show the old order again.
    let written = json!({ "kind": "reorder", "ids": reordered });
    poll(|| prompts.last_change()).until(|change| matches(change, &written));
    poll(|| prompts.reads().len()).until(|count| *count > 0);
    assert_eq!(prompts.row_ids(), reordered);

    prompts.release_reads();
    poll(|| prompts.row_ids()).to_be(reordered);
}

fn created_once() {
    let prompts = Prompts::open("Prompt Iota");
    let (rows, name, body) = (prompts.rows(), prompts.name(), prompts.body());
    expect(&rows).to_have_count(4);
    prompts.watch_reads(true);

    prompts.library.get_by_test_id("board-prompt-new").click();
    name.fill("Double check");
    body.fill("First message.");
    name.click();
    let kinds = || -> Vec<Value> {
        let changes = prompts.changes();
        changes.iter().map(|one| one["kind"].clone()).collect()
    };
    poll(kinds).to_be(["create"]);

    // The list has not read the new prompt back, so the editor is still that of a new one.
    body.fill("Second message.");
    name.click();
    let updated = json!({
        "kind": "update",
        "prompt": { "name": "Double check", "body": "Second message." },
    });
    poll(|| prompts.last_change()).until(|change| matches(change, &updated));
    let created = kinds().into_iter().filter(|kind| kind == "create").count();
    assert_eq!(created, 1);

    prompts.release_reads();
    expect(&rows.having_text("Double check")).to_have_count(1);
    expect(&rows).to_have_count(5);
    let saved: Vec<Value> = prompts.page.read(
        "async () => {
          const { team } = await window.electronAPI.boardConfig.getPrompts('/mock/projects/Prompt Iota');
          return team.filter((entry) => entry.name === 'Double check');
        }",
        (),
    );
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0]["message"], "Second message.");
}

fn change_of_another_project() {
    let prompts = Prompts::open("Prompt Kappa");
    let own_project = "/mock/projects/Prompt Kappa";
    let library = &prompts.library;
    expect(&prompts.rows()).to_have_count(4);
    prompts.watch_reads(false);

    let create = |project: &str, prompt: &str, name: &str| {
        prompts.page.evaluate_with(
            "async ([projectPath, id, name]) => {
              await window.electronAPI.boardConfig.applyPromptChange(projectPath, {
                kind: 'create', prompt: { id, name, body: 'A message.', icon: 'feather' }, scope: 'team',
              });
            }",
            [project, prompt, name],
        );
    };
    // The mock tells the page before it answers, and a read begins as the page hears it. So all reads are known by then.
    create(
        "/mock/projects/Another Project",
        "other-project-prompt",
        "Elsewhere",
    );
    assert_eq!(prompts.reads(), Vec::<String>::new());
    expect(&prompts.rows()).to_have_count(4);
    expect(&library.get_by_text("Elsewhere")).to_have_count(0);

    // The same for the open project is read, which shows that the reads would have been seen.
    create(own_project, "own-project-prompt", "Right here");
    expect(&library.get_by_text("Right here")).to_be_visible();
    let reads = prompts.reads();
    assert!(
        reads.iter().all(|project| project == own_project),
        "it read {reads:?}"
    );
    assert!(!prompts.reads().is_empty(), "it read nothing");
}

fn by_keyboard() {
    let prompts = Prompts::open("Prompt Lambda");
    let [review_board, ..] = STARTERS;
    let name = prompts.part("name", &review_board);
    expect(&name).to_have_attribute("aria-expanded", "false");

    prompts.part("grip", &review_board).focus();
    prompts.page.press("Tab");
    expect(&name).to_be_focused();
    prompts.page.press("Enter");
    expect(&name).to_have_attribute("aria-expanded", "true");
    expect(&prompts.body()).to_be_visible();
}

fn delayed_echo() {
    let page = launch_page();
    create_project(&page, "Prompt Zeta");
    page.get_by_test_id("settings-button").click();
    let card = page.get_by_test_id("settings-card-boardPrompts");
    let tab = page.get_by_test_id("settings-tab-boardPrompts");
    let last_tab =
        || page.evaluate("() => window.__zustandStores.config.getState().lastSettingsTab");
    let ask_for_agent_tab = || {
        page.evaluate(
            "() => { window.__zustandStores.config.setState({ lastSettingsTab: 'agent' }); }",
        );
    };
    expect(&tab).to_be_visible();
    poll(last_tab).until(|tab| !tab.is_null());

    // The panel itself writes down which tab it shows. Held back, that is late behind the click, as with a click that is faster than
    // the panel's first look at it.
    page.evaluate(
        "() => {
          const { config } = window.__zustandStores;
          window.__originalSetLastSettingsTab = config.getState().setLastSettingsTab;
          config.setState({ setLastSettingsTab: () => {} });
        }",
    );
    let before = last_tab();
    assert_ne!(before, "boardPrompts");
    tab.click();
    expect(&card).to_be_visible();
    assert_eq!(last_tab(), before);

    // The late one arrives. It names a tab that is no longer on screen, so nobody asks for that tab.
    ask_for_agent_tab();
    // Nothing shows that it was refused, so the page draws two frames first.
    settle_frames(&page, 2);
    expect(&card).to_be_visible();

    // Once it names the tab on screen again, the same change is a wish, and the panel follows it.
    page.evaluate(
        "() => {
          window.__zustandStores.config.setState({ setLastSettingsTab: window.__originalSetLastSettingsTab });
        }",
    );
    poll(last_tab).to_be("boardPrompts");
    ask_for_agent_tab();
    expect(&card).to_have_count(0);
}
