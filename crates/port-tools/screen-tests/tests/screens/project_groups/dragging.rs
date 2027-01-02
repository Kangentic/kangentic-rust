//! A project dragged between groups lands where the slot shows, and what is not moved is not written.
//!
//! Where a drop goes is worked out and tested without a browser. These drag with a real mouse.
use std::collections::BTreeMap;

use serde::Deserialize;
use serde_json::{Value, json};

use super::open;
use crate::app::create_project;
use crate::expect::{expect, poll};
use crate::locator::{Area, Find, Locator};
use crate::page::Page;

/// What the list of the projects without a group is called.
const UNGROUPED: &str = "ungrouped";

/// Epsilon has no group and is listed first, GroupA has Alpha and Beta, and GroupB has Gamma and Delta.
struct Groups {
    page: Page,
    seed: Seed,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Seed {
    group_a: String,
    group_b: String,
    ids: BTreeMap<String, String>,
}

/// A project as the page has it, which is what the core saves.
#[derive(Debug, Deserialize, PartialEq)]
struct StoredRow {
    name: String,
    group_id: Option<String>,
    position: i64,
}

fn group_of<'a>(rows: &'a [StoredRow], name: &str) -> Option<&'a str> {
    let row = rows.iter().find(|row| row.name == name);
    row.expect("the project is there").group_id.as_deref()
}

fn names_of(rows: &[StoredRow]) -> Vec<&str> {
    rows.iter().map(|row| row.name.as_str()).collect()
}

impl Groups {
    #[track_caller]
    fn open() -> Self {
        let page = open();
        for name in ["Gamma", "Delta", "Epsilon"] {
            create_project(&page, name);
        }
        let seed = page.read(
            "async () => {
              const store = window.__zustandStores.project;
              const ids = Object.fromEntries(store.getState().projects.map((project) => [project.name, project.id]));
              const groupA = (await store.getState().createGroup({ name: 'GroupA' })).id;
              const groupB = (await store.getState().createGroup({ name: 'GroupB' })).id;
              await store.getState().setProjectGroup(ids.Alpha, groupA);
              await store.getState().setProjectGroup(ids.Beta, groupA);
              await store.getState().setProjectGroup(ids.Gamma, groupB);
              await store.getState().setProjectGroup(ids.Delta, groupB);
              await store.getState().reorderProjects([ids.Alpha, ids.Beta, ids.Gamma, ids.Delta, ids.Epsilon]);
              return { groupA, groupB, ids };
            }",
            (),
        );
        Self { page, seed }
    }

    fn row(&self, name: &str) -> Locator {
        self.page
            .get_by_test_id(&format!("project-row-{}", self.seed.ids[name]))
    }

    /// What is around a row, and moves with it.
    fn block(&self, name: &str) -> Locator {
        self.page
            .get_by_test_id(&format!("project-block-{}", self.seed.ids[name]))
    }

    /// The projects that a group shows, from the top.
    #[track_caller]
    fn expect_listed(&self, group: &str, names: &[&str]) {
        let shown = self.page.locator(&format!(
            r#"[data-sidebar-group-list="{group}"] [data-testid^="project-name-"]"#
        ));
        poll(|| shown.all_text_contents()).to_be(names);
    }

    /// The place that opens where the project would land.
    fn slot(&self) -> Locator {
        self.page.get_by_test_id("sidebar-drop-slot")
    }

    fn slot_in(&self, group: &str) -> Locator {
        self.page.locator(&format!(
            r#"[data-sidebar-group-list="{group}"] [data-testid="sidebar-drop-slot"]"#
        ))
    }

    /// The projects by their positions.
    #[track_caller]
    fn stored(&self) -> Vec<StoredRow> {
        self.page.read(
            "() => [...window.__zustandStores.project.getState().projects]
              .sort((first, second) => first.position - second.position)
              .map(({ name, group_id, position }) => ({ name, group_id, position }))",
            (),
        )
    }

    #[track_caller]
    fn count_writes(&self) {
        self.page.evaluate(
            "() => {
              const { projects } = window.electronAPI;
              const { reorder, setGroup } = projects;
              const counts = window.__dragWriteCounts = { reorder: 0, setGroup: 0 };
              projects.reorder = (...given) => { counts.reorder += 1; return reorder.apply(projects, given); };
              projects.setGroup = (...given) => { counts.setGroup += 1; return setGroup.apply(projects, given); };
            }",
        );
    }

    /// How often the core was given an order, and a group.
    #[track_caller]
    fn writes(&self) -> Value {
        self.page.evaluate("() => window.__dragWriteCounts")
    }

    /// Picks up a row at its middle, and says how far from the left the mouse is. A drag begins after 5 pixels.
    #[track_caller]
    fn pick_up(&self, name: &str) -> f64 {
        let (x, y) = self.row(name).bounding_box().middle();
        self.page.mouse_move(x, y);
        self.page.mouse_down();
        self.page.mouse_move_in(x, y + 10.0, 3);
        expect(&self.block(name)).to_have_css("opacity", "0.4");
        x
    }

    /// Goes with the mouse to so much of the height of an area.
    #[track_caller]
    fn drag_over(&self, x: f64, area: Area, share: f64, steps: u32) {
        self.page
            .mouse_move_in(x, area.y + area.height * share, steps);
    }

    /// Picks up a row and holds it over the lower half of another one, which means below it.
    #[track_caller]
    fn drag_below(&self, name: &str, other: &str) -> f64 {
        let x = self.pick_up(name);
        self.drag_over(x, self.row(other).bounding_box(), 0.75, 12);
        x
    }

    /// The groups the panel shows, from the top.
    #[track_caller]
    fn expect_groups(&self, names: &[&str]) {
        let shown = self.page.locator(r#"[data-testid^="project-group-"]"#);
        poll(|| shown.all_text_contents()).to_be(names);
    }

    fn header(&self, group: &str) -> Locator {
        self.page.get_by_test_id(&format!("project-group-{group}"))
    }

    /// A group's header and its rows, which move together.
    fn group(&self, group: &str) -> Locator {
        self.page.get_by_test_id(&format!("group-block-{group}"))
    }

    /// Picks up a group at its header, and goes to this height with it.
    #[track_caller]
    fn drag_group(&self, group: &str, y: f64) {
        let (x, from) = self.header(group).bounding_box().middle();
        self.page.mouse_move(x, from);
        self.page.mouse_down();
        self.page.mouse_move_in(x, from + 10.0, 3);
        expect(&self.group(group)).to_have_css("opacity", "0.4");
        self.page.mouse_move_in(x, y, 12);
    }

    /// The lower edge of a row.
    #[track_caller]
    fn below(&self, name: &str) -> f64 {
        let area = self.row(name).bounding_box();
        area.y + area.height
    }

    #[track_caller]
    fn drop(&self) {
        self.page.mouse_up();
    }
}

pub fn up_into_a_group() {
    let groups = Groups::open();
    let Seed {
        group_a, group_b, ..
    } = &groups.seed;
    groups.expect_listed(group_a, &["Alpha", "Beta"]);

    let x = groups.drag_below("Gamma", "Beta");
    let slot = groups.slot_in(group_a);
    expect(&slot).to_have_count(1);
    // Only the slot makes room. Beta would slide over the header of the next group.
    expect(&groups.block("Beta")).to_have_css("transform", "none");
    // The slot lies where that header was, and the drop still belongs to the group above.
    groups.drag_over(x, slot.bounding_box(), 0.5, 6);
    expect(&slot).to_have_count(1);
    expect(&groups.slot()).to_have_count(1);
    groups.drop();

    groups.expect_listed(group_a, &["Alpha", "Beta", "Gamma"]);
    groups.expect_listed(group_b, &["Delta"]);
    expect(&groups.slot()).to_have_count(0);
}

pub fn into_the_last_group() {
    let groups = Groups::open();
    let group_b = &groups.seed.group_b;
    groups.expect_listed(group_b, &["Gamma", "Delta"]);

    let x = groups.drag_below("Epsilon", "Delta");
    let slot = groups.slot_in(group_b);
    expect(&slot).to_have_count(1);
    // It came from above, so the slot that opened on the way lies over Delta and has pushed it down.
    groups.drag_over(x, groups.row("Delta").bounding_box(), 0.75, 6);
    poll(|| slot.bounding_box().y > groups.row("Delta").bounding_box().y).to_be(true);
    groups.drop();

    groups.expect_listed(group_b, &["Gamma", "Delta", "Epsilon"]);
    groups.expect_listed(UNGROUPED, &[]);
}

/// The header moves up when the slot above it closes, away from the mouse that was over it. It has to keep the drop all the same.
pub fn onto_a_folded_group() {
    let groups = Groups::open();
    let Seed {
        group_a, group_b, ..
    } = &groups.seed;
    groups.page.evaluate_with(
        "(group) => window.__zustandStores.project.getState().toggleGroupCollapsed(group)",
        group_b,
    );
    expect(&groups.row("Gamma")).to_have_count(0);

    let x = groups.drag_below("Epsilon", "Beta");
    expect(&groups.slot_in(group_a)).to_have_count(1);
    let header = groups
        .page
        .get_by_test_id(&format!("project-group-{group_b}"));
    groups.drag_over(x, header.bounding_box(), 0.5, 6);
    expect(&groups.slot()).to_have_count(0);
    groups.drop();

    let order = || -> Vec<String> { groups.stored().into_iter().map(|row| row.name).collect() };
    poll(order).to_be(["Alpha", "Beta", "Epsilon", "Gamma", "Delta"]);
    groups.expect_listed(UNGROUPED, &[]);
    // A folded group shows no rows, so only the page's own list tells it.
    assert_eq!(
        group_of(&groups.stored(), "Epsilon"),
        Some(group_b.as_str())
    );
}

pub fn escape() {
    let groups = Groups::open();
    let Seed {
        group_a, group_b, ..
    } = &groups.seed;
    groups.expect_listed(group_a, &["Alpha", "Beta"]);
    let before = groups.stored();
    groups.count_writes();

    groups.drag_below("Gamma", "Beta");
    expect(&groups.slot()).to_have_count(1);
    groups.page.press("Escape");
    expect(&groups.slot()).to_have_count(0);
    groups.drop();

    expect(&groups.slot()).to_have_count(0);
    expect(&groups.block("Gamma")).to_have_css("opacity", "1");
    groups.expect_listed(group_a, &["Alpha", "Beta"]);
    groups.expect_listed(group_b, &["Gamma", "Delta"]);
    groups.expect_listed(UNGROUPED, &["Epsilon"]);
    assert_eq!(groups.stored(), before);
    assert_eq!(groups.writes(), json!({ "reorder": 0, "setGroup": 0 }));
}

pub fn back_onto_itself() {
    let groups = Groups::open();
    groups.expect_listed(&groups.seed.group_a, &["Alpha", "Beta"]);
    let before = groups.stored();
    groups.count_writes();

    groups.pick_up("Alpha");
    groups.drop();

    expect(&groups.block("Alpha")).to_have_css("opacity", "1");
    assert_eq!(groups.stored(), before);
    assert_eq!(groups.writes(), json!({ "reorder": 0, "setGroup": 0 }));
}

pub fn out_of_a_group() {
    let groups = Groups::open();
    let group_b = &groups.seed.group_b;
    groups.expect_listed(group_b, &["Gamma", "Delta"]);
    groups.count_writes();

    let x = groups.pick_up("Gamma");
    // The upper half of a row means before it.
    groups.drag_over(x, groups.row("Epsilon").bounding_box(), 0.25, 14);
    expect(&groups.slot_in(UNGROUPED)).to_have_count(1);
    groups.drop();

    groups.expect_listed(UNGROUPED, &["Gamma", "Epsilon"]);
    groups.expect_listed(group_b, &["Delta"]);
    let rows = groups.stored();
    assert_eq!(group_of(&rows, "Gamma"), None);
    assert_eq!(
        names_of(&rows),
        ["Gamma", "Epsilon", "Alpha", "Beta", "Delta"]
    );
    assert_eq!(groups.writes(), json!({ "reorder": 1, "setGroup": 1 }));
}

pub fn under_a_search() {
    let groups = Groups::open();
    let Seed {
        group_a, group_b, ..
    } = &groups.seed;
    let search = groups.page.get_by_test_id("project-sidebar-search");
    // Beta and Delta have these letters. The other one in each group is hidden, and stands above.
    search.fill("ta");
    groups.expect_listed(group_a, &["Beta"]);
    groups.expect_listed(group_b, &["Delta"]);

    groups.drag_below("Delta", "Beta");
    expect(&groups.slot_in(group_a)).to_have_count(1);
    groups.drop();
    groups.expect_listed(group_a, &["Beta", "Delta"]);

    // For a moment after a drop the page takes away what is marked, so emptying the field by marking its text would do nothing.
    search.press("Escape");
    expect(&search).to_have_value("");
    groups.expect_listed(group_a, &["Alpha", "Beta", "Delta"]);
    groups.expect_listed(group_b, &["Gamma"]);
    let rows = groups.stored();
    assert_eq!(
        names_of(&rows),
        ["Epsilon", "Alpha", "Beta", "Delta", "Gamma"]
    );
    assert_eq!(group_of(&rows, "Delta"), Some(group_a.as_str()));
}

pub fn within_a_group() {
    let groups = Groups::open();
    let group_a = &groups.seed.group_a;
    groups.expect_listed(group_a, &["Alpha", "Beta"]);
    groups.count_writes();

    groups.drag_below("Alpha", "Beta");
    // There the rows part, and no slot opens.
    expect(&groups.slot()).to_have_count(0);
    groups.drop();

    groups.expect_listed(group_a, &["Beta", "Alpha"]);
    poll(|| groups.writes()).to_be(json!({ "reorder": 1, "setGroup": 0 }));
}

pub fn a_whole_group() {
    let groups = Groups::open();
    let Seed {
        group_a, group_b, ..
    } = &groups.seed;
    groups.expect_groups(&["GroupA", "GroupB"]);
    let before = groups.stored();
    groups.count_writes();

    let (other, place) = (
        groups.group(group_b),
        groups.group(group_b).bounding_box().y,
    );
    groups.drag_group(group_a, groups.below("Delta"));
    // The other one makes room with all its rows.
    poll(|| other.bounding_box().y < place - 20.0).to_be(true);
    expect(&groups.page.get_by_test_id("sidebar-drag-ghost")).to_have_text("GroupA");
    expect(&groups.slot()).to_have_count(0);
    groups.drop();

    groups.expect_groups(&["GroupB", "GroupA"]);
    // It did not fold, and its projects came along.
    groups.expect_listed(group_a, &["Alpha", "Beta"]);
    groups.expect_listed(group_b, &["Gamma", "Delta"]);
    assert_eq!(groups.stored(), before);
    assert_eq!(groups.writes(), json!({ "reorder": 0, "setGroup": 0 }));

    // And up again, over the project without a group, which is no place for one.
    groups.drag_group(group_a, groups.row("Epsilon").bounding_box().y + 5.0);
    groups.drop();
    groups.expect_groups(&["GroupA", "GroupB"]);
    groups.expect_listed(UNGROUPED, &["Epsilon"]);
}

pub fn a_group_under_a_search() {
    let groups = Groups::open();
    groups.page.evaluate(
        "() => window.__zustandStores.project.getState().createGroup({ name: 'GroupC' })",
    );
    groups.expect_groups(&["GroupA", "GroupB", "GroupC"]);
    let search = groups.page.get_by_test_id("project-sidebar-search");
    search.fill("ta");
    groups.expect_groups(&["GroupA", "GroupB"]);

    groups.drag_group(&groups.seed.group_a, groups.below("Delta"));
    groups.drop();
    groups.expect_groups(&["GroupB", "GroupA"]);
    search.press("Escape");
    groups.expect_groups(&["GroupB", "GroupA", "GroupC"]);
}

pub fn to_the_top_of_the_list() {
    let groups = Groups::open();
    let Seed {
        group_a,
        group_b,
        ids,
    } = &groups.seed;
    groups.page.evaluate_with(
        "([project, group]) => window.__zustandStores.project.getState().setProjectGroup(project, group)",
        [&ids["Epsilon"], group_b],
    );
    let ungrouped = groups
        .page
        .locator(&format!(r#"[data-sidebar-group-list="{UNGROUPED}"]"#));
    expect(&ungrouped).to_have_count(0);
    let header = groups.header(group_a).bounding_box();

    // The header of its own group is the one in the way, the harder of the two cases.
    let x = groups.pick_up("Alpha");
    groups.drag_over(x, header, 0.25, 12);
    expect(&groups.slot()).to_have_count(1);
    let away = (groups.slot().bounding_box().y - header.y).abs();
    assert!(away < 3.0, "the slot opens {away} from the first header");
    // Back on the rows it closes.
    groups.drag_over(x, groups.row("Beta").bounding_box(), 0.5, 8);
    expect(&groups.slot()).to_have_count(0);
    groups.page.mouse_move_in(x, header.y - 10.0, 12);
    expect(&groups.slot()).to_have_count(1);
    groups.drop();

    groups.expect_listed(UNGROUPED, &["Alpha"]);
    groups.expect_listed(group_a, &["Beta"]);
    expect(&groups.slot()).to_have_count(0);
    assert_eq!(group_of(&groups.stored(), "Alpha"), None);
}
