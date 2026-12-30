//! Every scene of the registry boots to its ready element with a clean console. The loop goes over the registry itself, so a new scene
//! is covered as soon as it is there.
//!
//! The scenes that other files build on are looked at more closely below: by what a visitor would know them by, with the counts that the
//! sample install fixes.
use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use serde_json::{Value, json};

use crate::expect::{expect, poll};
use crate::frame::{Demo, expect_no_errors};
use crate::locator::{Find, Locator, Role, pattern};
use crate::runner::{File, MadeCase};
use crate::scenes::{fixture, id, list, scenes, text, value};
use crate::steps::pause;

pub const FILE: File = File::made(cases).lasting(Duration::from_secs(30));

type Marker = fn(&Demo);

const MARKERS: [(&str, Marker); 22] = [
    ("board", board),
    ("task", task),
    ("browser-annotations", browser_annotations),
    ("terminal-find", terminal_find),
    ("changes", changes),
    ("monitor", monitor),
    ("column-handoff", column_handoff),
    ("edit-columns", edit_columns),
    ("column-automation", column_automation),
    ("column-automation-turn-end", automation_at_turn_end),
    ("column-automation-edit", automation_editor),
    ("task-mcp", task_mcp),
    ("ssh-remote-project", remote_project),
    ("ssh-remote-host", remote_host),
    ("workflows", workflows),
    ("workflow-draft", workflow_draft),
    ("board-workflow", board_workflow),
    ("session-states", session_states),
    ("session-resume", session_resume),
    ("notification-toast", notification_toast),
    ("completed-tasks", completed_tasks),
    ("completed-task", completed_task),
];
const MORE_MARKERS: [(&str, Marker); 3] = [
    ("completed-task-usage", completed_task_usage),
    ("knowledge-graph", knowledge_graph),
    ("activity-overlay", activity_overlay),
];

/// The scenes with one project's map alone.
fn map_of(project: &Value) -> String {
    format!(
        "knowledge-graph-{}",
        project["name"].as_str().expect("a name")
    )
}

fn cases() -> Vec<MadeCase> {
    let mut cases = vec![MadeCase::new(
        "every deep marker names a scene the build can boot",
        markers_name_scenes,
    )];
    for scene in scenes() {
        cases.push(MadeCase::new(
            format!(
                "view={} boots to its ready element with a clean console",
                text(&scene["name"])
            ),
            move || boots(scene),
        ));
    }
    cases
}

/// One for a scene that is gone would look at nothing.
fn markers_name_scenes() {
    let known: BTreeSet<&str> = scenes().map(|scene| text(&scene["name"])).collect();
    let names = MARKERS.iter().chain(&MORE_MARKERS).map(|(name, _)| *name);
    for name in names {
        assert!(known.contains(name), "there is no scene {name}");
    }
    for project in list("projects") {
        let name = map_of(project);
        assert!(known.contains(name.as_str()), "there is no scene {name}");
    }
}

fn boots(scene: &'static Value) {
    let name = text(&scene["name"]);
    let demo = Demo::open();
    demo.goto_ready(&[("view", name), ("embed", "1"), ("still", "1")]);
    expect(&demo.root()).to_have_attribute("data-demo-scene", name);
    // `boot.js` waited until it is there. Whether it can be seen is what that script does not know.
    let ready = demo.page.locator(text(&scene["ready"])).first();
    expect(&ready).to_be_visible();
    // Some steps put the frame under an opacity of 0, and an element there still counts as visible.
    let veil = demo.page.evaluate(
        "() => [document.body.style.visibility, document.body.style.opacity, document.body.style.pointerEvents]",
    );
    assert_eq!(
        veil,
        json!(["", "", ""]),
        "the veil still lies over the frame"
    );
    if let Some(settle) = scene["settle"].as_str() {
        demo.wait_settled(settle);
    }
    let own = MARKERS.iter().chain(&MORE_MARKERS);
    if let Some((_, marker)) = own.into_iter().find(|(known, _)| *known == name) {
        marker(&demo);
    }
    if let Some(project) = list("projects").iter().find(|one| map_of(one) == name) {
        one_map(&demo, project);
    }
    if let Some(focus) = scene["focus"].as_str() {
        focus_is_a_region(&demo, focus);
    }
    let swept = demo.swept_nodes();
    assert!(
        swept.is_empty(),
        "the sweep for extensions hid a part of the app: {swept:?}"
    );
    expect_no_errors();
}

/// The site crops a figure to it. So it is there, has a size, and is not the whole frame. Each selector names exactly one element, because
/// a second one would make the crop wider and nothing would fail.
#[track_caller]
fn focus_is_a_region(demo: &Demo, focus: &str) {
    let (count, area): (usize, f64) = demo.page.read(
        "(selector) => {
          const all = [...document.querySelectorAll(selector)].map((element) => element.getBoundingClientRect());
          if (all.length === 0) return [0, 0];
          const width = Math.max(...all.map((one) => one.right)) - Math.min(...all.map((one) => one.left));
          const height = Math.max(...all.map((one) => one.bottom)) - Math.min(...all.map((one) => one.top));
          return [all.length, (width / innerWidth) * (height / innerHeight)];
        }",
        focus,
    );
    assert_eq!(count, focus.split(',').count(), "elements for {focus}");
    assert!(area > 0.0, "{focus} is an empty box");
    assert!(area < 0.95, "{focus} is the whole frame");
}

/// The columns of the project that the frame opens on.
fn own_lanes() -> &'static [Value] {
    let lanes = &value("lanes")[id("PROJECT_CONTOSO")];
    lanes.as_array().expect("its columns")
}

/// The stops that a track draws when its route takes every column: To Do, each column between, and Done.
fn full_track() -> usize {
    let between = own_lanes()
        .iter()
        .filter(|lane| lane["role"].is_null() && lane["is_archived"] != true);
    between.count() + 2
}

/// How many stops the track of each card of the running workflow has. One route starts at Executing, and one ends there.
fn workflow_tracks() -> BTreeMap<String, usize> {
    [
        ("TASK_SCHEMA", 0),
        ("TASK_LOGGING", 0),
        ("TASK_MIDDLEWARE", 3),
        ("TASK_RATE_LIMIT", 0),
        ("TASK_AUTH", 0),
        ("TASK_API_ERRORS", 1),
    ]
    .map(|(task, skipped)| (id(task).to_owned(), full_track() - skipped))
    .into()
}

/// The stops that each element draws, by the attribute that names its task.
#[track_caller]
fn track_stops(elements: &Locator, attribute: &str) -> BTreeMap<String, usize> {
    let stops = elements.evaluate_all(&format!(
        "(all) => Object.fromEntries(all.map((one) => [
          one.getAttribute('{attribute}') ?? '',
          one.querySelectorAll('[data-testid=\"workflow-step-track\"] > [data-step-state]').length,
        ]))"
    ));
    serde_json::from_value(stops).expect("a count for each task")
}

pub(super) fn board(demo: &Demo) {
    let names: Vec<&str> = own_lanes().iter().map(|lane| text(&lane["name"])).collect();
    let lanes = demo.page.locator("[data-swimlane-name]");
    expect(&lanes).to_have_count(names.len());
    let shown =
        lanes.evaluate_all("(all) => all.map((one) => one.getAttribute('data-swimlane-name'))");
    assert_eq!(shown, json!(names));
}

pub(super) fn task(demo: &Demo) {
    expect(&demo.page.get_by_test_id("task-title-text")).to_have_text("Extract auth middleware");
}

/// A row says that its element is on the page before the layer has answered. So the guest itself is asked: the layer is there and drawn,
/// was not swept away as an extension's, and each element is still found once.
fn browser_annotations(demo: &Demo) {
    let annotations = list("annotations");
    let rows = demo.page.locator("[data-testid^=\"annotation-row-\"]");
    expect(&rows).to_have_count(annotations.len());
    let selectors: Vec<&str> = annotations
        .iter()
        .map(|one| text(&one["selector"]))
        .collect();
    let guest = demo
        .page
        .frame_locator("iframe[src*=\"contoso-web\"]")
        .locator("html");
    poll(|| {
        guest.evaluate_with(
            "(_, selectors) => {
              if (!window.__kangenticAnnotations) return 'the layer is not there';
              const host = document.querySelector('[data-kangentic-annotations]');
              if (!host) return 'the layer has no host';
              if (host.hasAttribute('data-demo-foreign')) return 'the host was swept away';
              if (getComputedStyle(host).display === 'none') return 'the host is hidden';
              const wrong = selectors.filter((selector) => document.querySelectorAll(selector).length !== 1);
              return wrong.length === 0 ? 'drawn' : `not one element: ${wrong.join(', ')}`;
            }",
            &selectors,
        )
    })
    .to_be("drawn");
    for number in 1..=annotations.len() {
        let row = demo
            .page
            .get_by_test_id(&format!("annotation-row-{number}"));
        expect(&row).to_have_attribute("data-on-page", "true");
    }
    let third = demo.page.get_by_test_id("annotation-row-3");
    expect(&third).to_have_attribute("data-active", "true");
}

fn terminal_find(demo: &Demo) {
    expect(&demo.page.get_by_test_id("terminal-find-input")).to_have_value("auth");
    // The newest of the matches on the screen is the active one.
    expect(&demo.page.get_by_test_id("terminal-find-count"))
        .to_have_text(pattern("^1 of \\d+", ""));
}

pub(super) fn changes(demo: &Demo) {
    let branch = demo.page.get_by_test_id("changes-scope-branch");
    expect(&branch).to_be_visible();
    expect(&branch).to_have_attribute("aria-checked", "true");
    expect(&demo.page.get_by_test_id("changes-file-tree")).to_contain_text("routes.ts");
}

pub(super) fn monitor(demo: &Demo) {
    expect(&demo.page.get_by_test_id("monitor-page")).to_be_visible();
    // Each session of the sample install is a row, whatever its project.
    expect(&demo.page.get_by_test_id("monitor-card")).to_have_count(list("sessions").len());
}

/// The scene changes some columns. The tab would be there without that too, so the switches are read as a visitor reads them.
fn column_handoff(demo: &Demo) {
    let row = |name: &str| {
        demo.page
            .get_by_test_id("board-manager-overview-row")
            .having_text(name)
    };
    let switch = Role::named("switch", "Hand off context when the agent changes");
    let is_on = [
        ("Code Review", "true"),
        ("Testing", "true"),
        ("Merge", "true"),
        ("Planning", "false"),
        ("Executing", "false"),
    ];
    for (name, state) in is_on {
        expect(&row(name).get_by_role(&switch)).to_have_attribute("aria-checked", state);
    }
    // A model stands there as its column's form has it: the name that Claude gives, and the plain id of Codex.
    let words = [
        ("Code Review", "Codex CLI"),
        ("Merge", "GitHub Copilot CLI"),
        ("Planning", "Opus 5"),
        ("Code Review", "gpt-5.5"),
    ];
    for (name, words) in words {
        expect(&row(name)).to_contain_text(words);
    }
    // One pixel is rounding between fonts. A text that is really cut loses whole letters.
    let cut = demo.page.evaluate(
        "() => [...document.querySelectorAll(
          '[data-testid=\"board-manager-overview-row\"] [data-state=\"changed\"] > span, [data-testid=\"board-manager-overview-row\"] [data-state=\"unchanged\"]',
        )].filter((label) => label.scrollWidth - label.clientWidth > 1).map((label) => label.textContent)",
    );
    assert_eq!(cut, json!([]));
}

fn board_manager(demo: &Demo) -> Locator {
    demo.page.get_by_test_id("board-manager-dialog")
}

fn automation_group(dialog: &Locator, trigger: &str) -> Locator {
    dialog.locator(&format!(
        "[data-testid=\"column-automation-group\"][data-trigger=\"{trigger}\"]"
    ))
}

/// Codex takes no effort from Kangentic, so there is no such field. It tells the end of a turn, so automations can be added there.
fn edit_columns(demo: &Demo) {
    let dialog = board_manager(demo);
    expect(&dialog.locator("input[data-testid=\"column-agent-override\"]"))
        .to_have_value("Codex CLI");
    expect(&dialog.locator("input[data-testid=\"column-model-override\"]"))
        .to_have_value("gpt-5.5");
    expect(&dialog.get_by_test_id("column-effort-override")).to_have_count(0);
    expect(&dialog.get_by_test_id("column-automation-row")).to_have_count(0);
    let turn_end = automation_group(&dialog, "turn_end");
    expect(&turn_end.get_by_test_id("column-automation-group-blocked")).to_have_count(0);
    expect(&turn_end.get_by_test_id("column-automation-add")).to_be_visible();
    let enter = automation_group(&dialog, "enter");
    expect(&enter.get_by_test_id("column-automation-add")).to_be_visible();
}

fn column_automation(demo: &Demo) {
    let dialog = board_manager(demo);
    expect(&dialog.locator("input[data-testid=\"column-agent-override\"]"))
        .to_have_value("Codex CLI");
    let rows = dialog.get_by_test_id("column-automation-row");
    expect(&rows).to_have_count(1);
    expect(&rows).to_contain_text("Ask for a review pass");
}

/// Two rows at the end of a turn, in the order in which they run. A condition is one mark, whatever stands in it.
fn automation_at_turn_end(demo: &Demo) {
    let dialog = board_manager(demo);
    let turn_end = automation_group(&dialog, "turn_end");
    let rows = turn_end.get_by_test_id("column-automation-row");
    let names = rows.evaluate_all("(all) => all.map((one) => one.getAttribute('data-name'))");
    assert_eq!(names, json!(["Send findings back", "On to Merge"]));
    let stuck = "[data-testid=\"column-automation-row\"][data-can-run=\"false\"]";
    expect(&turn_end.locator(stuck)).to_have_count(0);
    expect(&turn_end.get_by_test_id("column-automation-group-blocked")).to_have_count(0);
    let condition = "column-automation-condition-mark";
    let frequency = "column-automation-frequency-mark";
    let message = "column-automation-message-mark";
    let wanted = [
        (
            json!([condition, frequency, message]),
            "3",
            "Moves the task to Executing",
        ),
        (
            json!([condition, frequency]),
            "1",
            "Moves the task to Merge",
        ),
    ];
    for (place, (marks, count, sentence)) in wanted.into_iter().enumerate() {
        let row = rows.nth(place);
        let shown = row
            .get_by_test_id("column-automation-row-title")
            .evaluate("(line) => [...line.querySelectorAll('[data-testid$=\"-mark\"]')].map((mark) => mark.getAttribute('data-testid'))");
        assert_eq!(shown, marks);
        expect(&row.get_by_test_id("column-automation-frequency-count")).to_have_text(count);
        expect(&row.get_by_test_id("column-automation-row-sentence")).to_have_text(sentence);
    }
    let enter = automation_group(&dialog, "enter");
    expect(&enter.get_by_test_id("column-automation-row")).to_have_count(0);
}

/// The scene chooses an agent for automations, so the line shows its field and not the hint to set one up.
fn automation_editor(demo: &Demo) {
    let editor = demo.page.get_by_test_id("edit-automation-dialog");
    let part = |id: &str| editor.get_by_test_id(&format!("edit-automation-{id}"));
    expect(&part("name")).to_have_value("Send findings back");
    expect(&part("card-condition")).to_have_attribute("data-open", "true");
    expect(&part("card-trigger-description")).to_have_text("On agent turn end");
    expect(&part("condition-setup")).to_have_count(0);
    expect(&part("condition-line-evaluation")).to_be_visible();
    expect(&part("condition-line-reply")).to_have_count(0);
    expect(&part("condition")).to_have_value("The review found work the implementer can do");
    // No menu was left open over it. The card's own header opens and closes too, and is none.
    let open_menus = "[aria-expanded=\"true\"]:not([data-testid^=\"edit-automation-card-\"])";
    expect(&demo.page.locator(open_menus)).to_have_count(0);
}

/// As a still, the terminal shows the first three calls with their results, and not yet the move that the live frame plays.
pub(super) fn task_mcp(demo: &Demo) {
    let task = id("TASK_VALIDATE");
    let own = list("sceneTasks")
        .iter()
        .find(|one| one["id"] == task)
        .expect("the task of the scene");
    expect(&demo.page.get_by_test_id("task-title-text")).to_have_text(text(&own["title"]));
    let card = demo.page.locator(&format!("[data-task-id=\"{task}\"]"));
    expect(&card.first()).to_be_attached();
    let painted = demo.painted(id("SESSION_VALIDATE"));
    for tool in [
        "kangentic_get_current_task",
        "kangentic_list_columns",
        "kangentic_list_automations",
    ] {
        assert!(
            painted.contains(&format!("{tool} (MCP)")),
            "{tool} is not there"
        );
    }
    assert!(painted.contains(&format!("#{}", own["display_id"])));
    assert!(
        !painted.contains("kangentic_move_task (MCP)"),
        "the still is past the move"
    );
    // The bar below names the version that the recording ran on, as its head does.
    assert!(painted.contains("Claude Code v2.1.302"));
    expect(&demo.page.get_by_test_id("task-detail-dialog")).to_contain_text("v2.1.302");
}

fn remote_project(demo: &Demo) {
    let chip = demo.page.get_by_test_id("project-host-chip");
    expect(&chip).to_have_count(1);
    expect(&chip).to_have_attribute("data-host-state", "connected");
    let card = |lane: &str, task: &str| {
        demo.page.locator(&format!(
            "[data-swimlane-name=\"{lane}\"] [data-task-id=\"{}\"]",
            id(task)
        ))
    };
    let waiting = card("Planning", "TASK_REDIS_SLOWLOG");
    expect(&waiting).to_be_attached();
    expect(&card("Executing", "TASK_REDIS_EXPIRE")).to_be_attached();
    expect(&demo.page.get_by_test_id("task-title-text"))
        .to_have_text("Pin EXPIRE with a negative TTL");
    // The window stays at the right edge, so the plan that waits is not under it. One pixel is rounding.
    let waiting = waiting.first().bounding_box();
    let window = demo.page.locator("[data-testid^=\"window-frame-\"]");
    let window = window.first().bounding_box();
    assert!(
        waiting.x + waiting.width <= window.x + 1.0,
        "the window lies over the plan"
    );
    // The terminal is that of the host: Linux, and nothing of a Windows computer.
    let painted = demo.painted(id("SESSION_REDIS_EXPIRE"));
    assert!(painted.contains("~/redis/.kangentic/worktrees/pin-expire-negative-ttl"));
    let has_drive = painted.contains("C:\\")
        || painted.match_indices("/mnt/").any(|(at, _)| {
            let after = painted.as_bytes().get(at + 5..at + 7);
            after.is_some_and(|two| two[0].is_ascii_lowercase() && two[1] == b'/')
        });
    assert!(!has_drive, "the terminal names a drive of Windows");
    let bar = demo
        .page
        .locator("[data-testid=\"task-detail-dialog\"] [data-testid=\"usage-bar\"]");
    expect(&bar.locator("[data-fold-id=\"shell\"]")).to_have_text("bash");
    let version = text(&value("hostAgentVersions")["claude"]);
    expect(&bar).to_contain_text(format!("v{version}").as_str());
}

fn remote_host(demo: &Demo) {
    let host = &list("hosts")[0];
    let part = |id: &str| demo.page.get_by_test_id(&format!("ssh-host-{id}"));
    expect(&part("row")).to_have_count(1);
    expect(&part("name")).to_have_text(text(&host["name"]));
    expect(&part("destination")).to_have_text(text(&host["destination"]));
    expect(&part("connection")).to_contain_text("Connected");
    expect(&part("project-count")).to_contain_text("1 project");
    expect(&part("program-sessions")).to_contain_text("2 terminals running");
    // An older program on the host would be named here.
    expect(&part("program-version")).to_contain_text(text(value("appVersion")));
}

fn workflows_view(demo: &Demo) -> (Locator, Locator) {
    let view = demo.page.get_by_test_id("workflows-view");
    let cards = view.get_by_test_id("workflow-canvas-card");
    (view, cards)
}

const SELECTED_CARD: &str = "[data-testid=\"workflow-canvas-card\"][data-selected=\"true\"]";

/// Nothing is selected, so each link shows its own state: met where the task before it is done, and open where not.
pub(super) fn workflows(demo: &Demo) {
    let (view, cards) = workflows_view(demo);
    let tracks = workflow_tracks();
    expect(&cards).to_have_count(tracks.len());
    expect(&view.locator(SELECTED_CARD)).to_have_count(0);
    for (state, count) in [("satisfied", 2), ("pending", 3)] {
        let links = format!("path.react-flow__edge-path[data-link-state=\"{state}\"]");
        expect(&view.locator(&links)).to_have_count(count);
    }
    assert_eq!(track_stops(&cards, "data-workflow-task-key"), tracks);
    expect(&view.get_by_test_id("workflow-run-order-row")).to_have_count(tracks.len());
    expect(&view.get_by_test_id("workflow-agent-pane")).to_have_attribute("data-collapsed", "true");
}

/// A plan before its start, with the one link lit that the selected task waits for.
fn workflow_draft(demo: &Demo) {
    let (view, cards) = workflows_view(demo);
    let plan = value("plan");
    let tasks = plan["tasks"].as_array().expect("the tasks of the plan");
    let links = plan["links"].as_array().expect("its links").len();
    expect(&cards).to_have_count(tasks.len());
    expect(&view.locator(SELECTED_CARD))
        .to_have_attribute("data-workflow-task-key", id("PLANNED_BILLING_PAGE"));
    expect(&view.get_by_test_id("workflow-inspector-title"))
        .to_contain_text("Billing page invoice downloads");
    expect(&view.get_by_test_id("workflow-start")).to_be_visible();
    let lit = "path.react-flow__edge-path[data-link-relation=\"blocker\"]";
    expect(&view.locator(lit)).to_have_count(1);
    let tracks: BTreeMap<String, usize> = tasks
        .iter()
        .map(|task| (text(&task["key"]).to_owned(), full_track()))
        .collect();
    assert_eq!(track_stops(&cards, "data-workflow-task-key"), tracks);
    // The pane is open on the end of the recording: the agent rests after the save that the canvas draws.
    expect(&view.get_by_test_id("workflow-agent-pane"))
        .not()
        .to_have_attribute("data-collapsed", "true");
    let agent: Option<String> = demo.page.read(
        "() => window.electronAPI.sessions.list().then((all) => all.find((one) => one.workflowId)?.id ?? null)",
        Value::Null,
    );
    let painted = demo.painted(&agent.expect("the pane has the agent of the workflow"));
    assert!(painted.contains("kangentic_save_workflow (MCP)"));
    let saved = format!("Saved: {} tasks, {links} link", tasks.len());
    assert!(painted.contains(&saved), "{saved} is not there");
}

/// Four of the tasks are still on the board. The two that are done have left it.
fn board_workflow(demo: &Demo) {
    let live = [
        "TASK_AUTH",
        "TASK_API_ERRORS",
        "TASK_MIDDLEWARE",
        "TASK_RATE_LIMIT",
    ]
    .map(id);
    let cards = live.map(|task| format!("[data-task-id=\"{task}\"]"));
    let strips = demo.page.get_by_test_id("workflow-card-strip");
    expect(&strips).to_have_count(live.len());
    let mut tracks = workflow_tracks();
    tracks.retain(|task, _| live.contains(&task.as_str()));
    let cards = demo.page.locator(&cards.join(", "));
    assert_eq!(track_stops(&cards, "data-task-id"), tracks);
    for (task, words) in [
        ("TASK_AUTH", "Blocked by #4"),
        ("TASK_API_ERRORS", "Blocked by 2 tasks"),
    ] {
        let bar = format!(
            "[data-task-id=\"{}\"] [data-testid=\"workflow-status-bar\"]",
            id(task)
        );
        expect(&demo.page.locator(&bar)).to_contain_text(words);
    }
    expect(&demo.page.get_by_test_id("app-rail-workflows-mark"))
        .to_have_attribute("data-tone", "working");
}

fn card(demo: &Demo, task: &str) -> Locator {
    demo.page.locator(&format!("[data-task-id=\"{task}\"]"))
}

/// The cards are in the sample install anyway, so their bars are read. A card that the scene does not name stays as it was, which shows
/// that no change landed on another one.
fn session_states(demo: &Demo) {
    let paused = id("SESSION_EMPTY_STATES");
    let queued = id("SESSION_RATE_LIMIT");
    let both = [
        ("task-cw-empty-states", paused, "Paused", "suspended"),
        ("task-cw-rate-limit", queued, "Queued", "queued"),
    ];
    for (task, session, words, status) in both {
        expect(&card(demo, task).get_by_test_id("status-bar")).to_contain_text(words);
        // The Monitor says the same, and shows the description of a task whose agent does not run.
        let row = demo.monitor_row(session);
        assert_eq!(row["status"], status, "{session}");
        let own = list("tasks")
            .iter()
            .find(|one| one["id"] == task)
            .expect("the task");
        assert_eq!(row["description"], own["description"], "{session}");
    }
    let running = card(demo, id("TASK_MIDDLEWARE"));
    expect(&running.get_by_test_id("usage-bar")).to_be_visible();
    expect(&running.get_by_test_id("status-bar")).to_have_count(0);
    // One that waits has never run, so there is nothing to tell of it.
    has_no_usage(&demo.monitor_row(queued));
    let usage = demo.page.evaluate_with(
        "(session) => window.electronAPI.sessions.getUsage().then((all) => all[session] ?? null)",
        queued,
    );
    assert_eq!(usage, Value::Null);
}

#[track_caller]
fn has_no_usage(row: &Value) {
    for field in ["modelDisplayName", "contextPercent"] {
        assert_eq!(row.get(field), Some(&Value::Null), "{field}");
    }
}

/// An agent that comes back has no usage until its status line is there, and keeps what it said before.
fn session_resume(demo: &Demo) {
    let resuming = card(demo, id("TASK_WEBSOCKET"));
    expect(&resuming.get_by_test_id("usage-bar")).to_contain_text("Resuming agent...");
    expect(&resuming.get_by_test_id("usage-bar-model")).to_have_count(0);
    expect(&resuming.get_by_test_id("task-card-trail")).to_be_visible();
    let paused = card(demo, "task-cw-empty-states");
    expect(&paused.get_by_test_id("status-bar")).to_contain_text("Paused");
    let other = card(demo, id("TASK_MIDDLEWARE"));
    expect(&other.get_by_test_id("usage-bar-model")).to_be_visible();
    let row = demo.monitor_row(id("SESSION_WEBSOCKET"));
    assert_eq!(row["status"], "running");
    has_no_usage(&row);
}

fn notification_toast(demo: &Demo) {
    let toast = demo.page.get_by_test_id("toast");
    expect(&toast.get_by_test_id("toast-title")).to_have_text("Session ended");
    expect(&toast.get_by_test_id("toast-body")).to_contain_text("exited with code 0.");
    // A still holds the line where it starts. Read twice, so that one that was only early fails.
    let line = toast.get_by_test_id("toast-countdown");
    let filled = || {
        line.evaluate(
            "(line) => line.firstElementChild ? new DOMMatrixReadOnly(getComputedStyle(line.firstElementChild).transform).a : null",
        )
        .as_f64()
    };
    assert_eq!(filled(), Some(0.0));
    pause(600);
    assert_eq!(filled(), Some(0.0));
}

/// The archive of the open project alone, and each row with what its last session left.
fn completed_tasks(demo: &Demo) {
    let archived: Vec<&Value> = list("tasks")
        .iter()
        .filter(|task| task["projectId"] == id("PROJECT_CONTOSO"))
        .filter(|task| {
            task["archivedDaysAgo"]
                .as_f64()
                .is_some_and(|days| days != 0.0)
        })
        .collect();
    let count = archived.len();
    let dialog = demo.page.get_by_test_id("completed-tasks-dialog");
    expect(&dialog).to_contain_text(format!("Completed Tasks ({count})").as_str());
    expect(&dialog).to_contain_text(format!("{count} tasks").as_str());
    expect(&dialog).not().to_contain_text("$0.00 total cost");
    for task in archived {
        let has_summary = list("archivedSummaries")
            .iter()
            .any(|summary| summary["taskId"] == task["id"]);
        assert!(has_summary, "{} has no summary", task["id"]);
    }
}

#[track_caller]
fn number(name: &str) -> usize {
    let number = value("completedTask")[name].as_u64().expect("a number");
    usize::try_from(number).expect("a small one")
}

/// The report that the scene brings, and not the one that would be made up from the run: with a summary, a card for each visit of a
/// column, the commits and the changed files.
fn completed_task(demo: &Demo) {
    let wanted = value("completedTask");
    let part = |id: &str| demo.page.get_by_test_id(id);
    let strip = part("completed-header-strip");
    for (metric, words) in [
        ("cost", "cost"),
        ("active", "active"),
        ("waiting", "waiting"),
    ] {
        let metric = strip.get_by_test_id(&format!("completed-metric-{metric}"));
        expect(&metric).to_contain_text(text(&wanted[words]));
    }
    expect(&strip.get_by_test_id("completed-metric-agent-runtime")).to_have_count(0);
    for id in [
        "completed-panel-summary",
        "route-timeline-lane",
        "completed-task-summary-text",
        "completed-commits",
    ] {
        expect(&part(id)).to_be_visible();
    }
    expect(&part("completed-summary-state-pending")).to_have_count(0);
    expect(&part("route-column-pill")).to_have_count(number("columns"));
    expect(&part("route-visit")).to_have_count(number("visits"));
    expect(&part("completed-changed-file")).to_have_count(number("changedFiles"));
}

/// Each run names its conversation. There are two: the main one, and that of Code Review alone.
fn completed_task_usage(demo: &Demo) {
    let cost = text(&value("completedTask")["cost"]);
    let part = |id: &str| demo.page.get_by_test_id(id);
    expect(&part("completed-panel-usage")).to_be_visible();
    expect(&part("completed-run-row")).to_have_count(number("runs"));
    let named = part("completed-copy-conversation-id")
        .evaluate_all("(all) => [...new Set(all.map((one) => one.textContent))]");
    let named = named.as_array().expect("the conversations").len();
    assert_eq!(named, number("conversations"));
    expect(&part("completed-runs-total")).to_contain_text(cost);
    let agents = part("completed-agents");
    expect(&agents.get_by_test_id("completed-agent-row")).to_have_count(number("agents"));
    expect(&agents).not().to_contain_text("From session totals");
    expect(&agents.get_by_test_id("completed-agents-total")).to_contain_text(cost);
    // One condition was met and one was not, in the order in which they were asked.
    let outcomes = part("completed-call-outcome")
        .evaluate_all("(all) => all.map((one) => one.getAttribute('data-outcome'))");
    assert_eq!(outcomes, json!(["ran", "skipped"]));
}

#[track_caller]
fn has_graphics(demo: &Demo) {
    for instead in list("withoutGraphics") {
        expect(&demo.page.locator(text(instead))).to_have_count(0);
    }
}

/// The texts that a drawn frame has shown. The labels are transparent until the map has been drawn and places them.
#[track_caller]
fn shown_texts(demo: &Demo, id: &str) -> Vec<String> {
    let texts = demo.page.get_by_test_id(id).evaluate_all(
        "(all) => all.filter((one) => Number(one.style.opacity) > 0).map((one) => one.textContent?.trim() ?? '')",
    );
    serde_json::from_value(texts).expect("texts")
}

/// One island for each project, and names of regions that the maps have.
fn knowledge_graph(demo: &Demo) {
    has_graphics(demo);
    let maps = fixture("graph/knowledge-graph.json");
    let maps = maps["projects"].as_object().expect("the maps");
    let islands = demo.page.get_by_test_id("knowledge-graph-island-label");
    expect(&islands).to_have_count(maps.len());
    let shown = islands.evaluate_all("(all) => all.map((one) => one.style.opacity)");
    assert_eq!(shown, json!(vec!["1"; maps.len()]));
    let mut known = BTreeSet::new();
    for map in maps.values() {
        let clusterings = map["projection"]["clusterings"].as_array();
        for clustering in clusterings.expect("the regions of a map, some coarse and some fine") {
            let regions = clustering["regions"].as_array().expect("its regions");
            known.extend(regions.iter().filter_map(|region| region["label"].as_str()));
        }
    }
    let shown = shown_texts(demo, "knowledge-graph-cluster-label");
    assert!(!shown.is_empty(), "no region has a name");
    for name in &shown {
        assert!(known.contains(name.as_str()), "no map has a region {name}");
    }
}

/// The map of one project, so near that it shows titles, and each of them is one of its own tasks.
fn one_map(demo: &Demo, project: &Value) {
    has_graphics(demo);
    expect(&demo.page.get_by_test_id("knowledge-graph-island-label")).to_have_count(0);
    let own: Vec<&str> = list("tasks")
        .iter()
        .filter(|task| task["projectId"] == project["id"])
        .map(|task| text(&task["title"]))
        .collect();
    let shown = shown_texts(demo, "knowledge-graph-node-title");
    assert!(!shown.is_empty(), "no conversation has a title");
    for title in &shown {
        // A long one can be cut.
        let start = title
            .trim_end_matches('\u{2026}')
            .trim_end_matches("...")
            .trim();
        assert!(
            own.iter().any(|known| known.starts_with(start)),
            "{title} is no task of this project"
        );
    }
}

/// The panel is there as soon as a session runs. Without the numbers it says that there are none.
fn activity_overlay(demo: &Demo) {
    let overlay = demo.page.get_by_test_id("activity-debug-overlay");
    expect(&overlay)
        .not()
        .to_contain_text("Activity engine has no state");
    let row = |session: &str| overlay.locator(&format!("[data-session-id=\"{session}\"]"));
    let running = list("sessions").iter().filter(|session| {
        session["projectId"] == id("PROJECT_CONTOSO") && session["status"] == "running"
    });
    for session in running {
        expect(&row(text(&session["id"]))).to_be_visible();
    }
    let words = [
        ("SESSION_MIDDLEWARE", "Thinking"),
        ("SESSION_MIDDLEWARE", "running Bash"),
        ("SESSION_WEBSOCKET", "Awaiting permission"),
        ("SESSION_RATE_LIMIT", "Idle"),
    ];
    for (session, words) in words {
        expect(&row(id(session))).to_contain_text(words);
    }
}
