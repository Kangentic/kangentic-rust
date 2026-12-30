//! Each button, link, tab and switch says what it is to a screen reader. The browser takes a `title` for the name of an element that has
//! no other, so in these pages nothing can get a `title`, and the browser is asked for all controls without a name.
use serde_json::{Value, json};

use crate::app::{WINDOW, create_project, open_app_after, run_id, settle_frames, wait_for_board};
use crate::board::create_task;
use crate::locator::Find;
use crate::page::{Open, Page};
use crate::runner::File;
use crate::workflows_page::{close_workflows_page, open_workflows_page};

pub const FILE: File = File::free(&[
    ("board, sidebar and title bar", board),
    ("task detail", task_window),
    ("every settings tab", settings),
    ("backlog, workflows and monitor", other_views),
]);

/// What a person presses.
const CONTROLS: [&str; 9] = [
    "button",
    "link",
    "tab",
    "switch",
    "checkbox",
    "radio",
    "menuitem",
    "menuitemcheckbox",
    "menuitemradio",
];

/// Runs before all others. From then on writing a `title` does nothing, whichever way it is written.
const WITHOUT_TITLES: &str = "
  const { setAttribute } = Element.prototype;
  Element.prototype.setAttribute = function setAttributeWithoutTitle(name, value) {
    if (name.toLowerCase() !== 'title') setAttribute.call(this, name, value);
  };
  Object.defineProperty(HTMLElement.prototype, 'title', { configurable: true, get: () => '', set: () => {} });
";

/// The app without any `title`, and with a new project of this name.
#[track_caller]
fn open(project: &str) -> Page {
    let how = Open {
        size: Some(WINDOW),
        ..Open::default()
    };
    let page = open_app_after(&how, &[WITHOUT_TITLES], &[]);
    page.wait_for_selector("text=Kangentic", 15_000);
    // Else a control could still borrow its name from there.
    let written = page.evaluate(
        "() => {
          const button = document.createElement('button');
          button.setAttribute('title', 'by attribute');
          button.title = 'by property';
          return [button.hasAttribute('title'), button.title];
        }",
    );
    assert_eq!(written, json!([false, ""]));
    create_project(&page, &format!("{project} {}", run_id()));
    page
}

/// The controls that a screen reader finds no name for, each with its markup.
#[track_caller]
fn controls_without_a_name(page: &Page) -> Vec<String> {
    page.send("Accessibility.enable", json!({}));
    let tree = page.send("Accessibility.getFullAXTree", json!({}));
    let nodes = tree["nodes"].as_array().expect("a tree has nodes");
    let nameless = nodes
        .iter()
        .filter(|node| node["ignored"] != json!(true))
        .filter_map(|node| {
            let role = node["role"]["value"].as_str()?;
            let name = node["name"]["value"].as_str().unwrap_or_default();
            let is_nameless = CONTROLS.contains(&role) && name.trim().is_empty();
            is_nameless.then(|| format!("{role}: {}", markup_of(page, node)))
        })
        .collect();
    page.send("Accessibility.disable", json!({}));
    nameless
}

/// Where the element of a node is, and how it begins.
#[track_caller]
fn markup_of(page: &Page, node: &Value) -> String {
    let id = &node["backendDOMNodeId"];
    if id.is_null() {
        return "it has no element".to_owned();
    }
    let element = page.send("DOM.resolveNode", json!({ "backendNodeId": id }));
    let answer = page.send(
        "Runtime.callFunctionOn",
        json!({
            "objectId": element["object"]["objectId"],
            "returnByValue": true,
            "functionDeclaration": "function describe() {
              const host = this.closest('[data-testid]');
              return `in ${host?.getAttribute('data-testid') ?? 'the page'}: ${this.outerHTML.slice(0, 200)}`;
            }",
        }),
    );
    answer["result"]["value"].to_string()
}

#[track_caller]
fn expect_all_named(page: &Page, place: &str) {
    let titles = page.locator("[title]").count();
    assert_eq!(titles, 0, "{place}: something could write a title");
    let nameless = controls_without_a_name(page);
    assert!(nameless.is_empty(), "{place}: {nameless:#?}");
}

fn board() {
    let page = open("Names board");
    create_task(&page, "Names board task", "");
    wait_for_board(&page);
    expect_all_named(&page, "board");
}

fn task_window() {
    let page = open("Names detail");
    create_task(&page, "Names detail task", "");
    page.locator("text=Names detail task").first().click();
    page.get_by_test_id("task-detail-dialog")
        .wait_visible(5_000);
    expect_all_named(&page, "task window");
}

fn settings() {
    let page = open("Names settings");
    page.get_by_test_id("settings-button").click();
    let tabs = page
        .get_by_test_id("settings-tab-list")
        .locator(r#"[data-testid^="settings-tab-"]"#);
    tabs.first().wait_visible(5_000);
    let ids = tabs.evaluate_all("(all) => all.map((tab) => tab.dataset.testid)");
    let ids: Vec<String> = serde_json::from_value(ids).expect("each tab has an id");
    assert!(ids.len() > 10, "it found only {ids:?}");
    for id in &ids {
        page.get_by_test_id(id).click();
        settle_frames(&page, 2);
        expect_all_named(&page, id);
    }
}

fn other_views() {
    let page = open("Names views");
    page.get_by_test_id("view-toggle-backlog").click();
    page.get_by_test_id("new-backlog-task-btn")
        .wait_visible(5_000);
    expect_all_named(&page, "backlog");

    open_workflows_page(&page);
    settle_frames(&page, 2);
    expect_all_named(&page, "list of workflows");
    close_workflows_page(&page);

    page.get_by_test_id("agent-monitor-button").click();
    page.get_by_test_id("monitor-grid").wait_visible(10_000);
    expect_all_named(&page, "monitor");
}
