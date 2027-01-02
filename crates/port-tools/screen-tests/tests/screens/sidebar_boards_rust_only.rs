//! The boards of a project in the left panel: their rows and what they count, folding, the menus, the dialog that names a board, and
//! dragging. 0.74.0 has one board in each project and no row for it. Without these a board could not be reached, made or ordered, or
//! a drag could move the wrong thing.
use kangentic_browser_page::Area;
use serde_json::{Value, json};

use super::project_boards_rust_only::{App, BUGFIX, FEATURES};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role, pattern};
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "lists group, project and board, and a click on a board shows it",
        lists_and_opens,
    ),
    (
        "a folded project and a folded group add up what is under them",
        folding,
    ),
    (
        "a new board needs a free name, starts with To Do and Done, and opens",
        new_board,
    ),
    (
        "the first extra board of a project says what the current one will be called",
        first_extra_board,
    ),
    (
        "the menu of a project with one board copies that board",
        project_menu_copies,
    ),
    (
        "the board menu renames, duplicates and deletes",
        board_menu_changes_boards,
    ),
    (
        "Edit columns of a board opens the Column Manager on that board",
        edit_columns,
    ),
    (
        "boards reorder by dragging and from their menu, and the project stays where it is",
        boards_reorder,
    ),
    (
        "a project dragged past one that shows its boards moves through the list and drops in the group",
        project_past_boards,
    ),
    (
        "a project that shows its boards drags from its own row, up past the group and back",
        project_with_boards,
    ),
    (
        "a dragged board looks like its row, with its name and counts and no control",
        dragged_board,
    ),
    (
        "a key on a board's menu button opens the menu and not the board",
        key_on_the_menu_button,
    ),
    (
        "a hovered group header takes a small step in every theme, and stays a band in the panel",
        hovered_header,
    ),
    (
        "a row's tint keeps clear of the rows and headers around it",
        tints_keep_clear,
    ),
    (
        "in the smallest window the row of a board with a long name stays in the panel",
        smallest_window,
    ),
    (
        "a group's menu adds a project to it, and a group made elsewhere shows up",
        group_menu,
    ),
]);

const STOREFRONT: &str = "project-storefront";
const BLOG: &str = "project-blog";
const GROUP: &str = "group-shop";

struct Panel(App);

impl Panel {
    #[track_caller]
    fn open() -> Self {
        Self(App::open("{}"))
    }

    fn id(&self, id: &str) -> Locator {
        self.0.0.get_by_test_id(id)
    }

    fn board(&self, id: &str) -> Locator {
        self.id(&format!("board-row-{id}"))
    }

    fn project(&self, id: &str) -> Locator {
        self.id(&format!("project-row-{id}"))
    }

    fn group(&self) -> Locator {
        self.id(&format!("project-group-{GROUP}"))
    }

    fn names(&self, project: &str) -> Locator {
        self.id(&format!("project-boards-{project}"))
            .locator(r#"[data-testid^="board-name-"]"#)
    }

    fn menu(&self) -> Locator {
        self.id("board-context-menu")
    }

    fn menu_row(&self, name: &'static str) -> Locator {
        self.menu().get_by_role(&Role::named("menuitem", name))
    }

    fn slot(&self) -> Locator {
        self.id("sidebar-drop-slot")
    }

    /// Goes there one pixel after the other, in which a place that opens and closes without end would show.
    fn creep(&self, x: f64, from: f64, to: f64) {
        let steps = (to - from).abs().round();
        for step in 1..=steps as i32 {
            self.0
                .0
                .mouse_move(x, from + (to - from) * f64::from(step) / steps);
        }
    }

    #[track_caller]
    fn expect_group_of(&self, project: &str, group: &str) {
        let of = || {
            self.0.0.evaluate_with(
                "async (id) => (await window.electronAPI.projects.list()).find((project) => project.id === id)?.group_id ?? null",
                project,
            )
        };
        poll(of).to_be(group);
    }

    #[track_caller]
    fn expect_whole(&self) {
        expect(&self.0.0.get_by_text("Failed to load the sidebar")).to_have_count(0);
    }

    #[track_caller]
    fn confirm_delete(&self) {
        let page = &self.0.0;
        page.get_by_role(&Role::exactly("button", "Delete")).click();
    }
}

fn lists_and_opens() {
    let panel = Panel::open();
    let page = &panel.0.0;
    // The project without a group comes first, and one with one board has no fold.
    assert!(panel.project(BLOG).bounding_box().y < panel.group().bounding_box().y);
    expect(&panel.id(&format!("project-fold-{BLOG}"))).to_have_count(0);
    // Each level steps in.
    let project_name = panel
        .id(&format!("project-name-{STOREFRONT}"))
        .bounding_box();
    let board_name = panel.id(&format!("board-name-{BUGFIX}")).bounding_box();
    assert!(board_name.x > project_name.x + 4.0);

    // Each board counts its own agents, and the project above them counts none.
    let (features, bugfix) = (panel.board(FEATURES), panel.board(BUGFIX));
    expect(&features.get_by_label("1 idle, 1 thinking")).to_be_visible();
    expect(&bugfix.get_by_label("1 thinking")).to_be_visible();
    expect(&bugfix.get_by_test_id("sidebar-paused-count")).to_be_visible();
    expect(
        &panel
            .project(STOREFRONT)
            .get_by_test_id("sidebar-activity-counts"),
    )
    .to_have_count(0);

    expect(&features).to_have_attribute("data-active", "true");
    bugfix.click();
    expect(&panel.0.column("Reproduce")).to_be_visible();
    expect(&panel.0.column("Planning")).to_have_count(0);
    expect(&bugfix).to_have_attribute("data-active", "true");
    expect(&features).to_have_attribute("data-active", "false");
    expect(&panel.0.board_name()).to_have_text("Bugfix");

    // A board of a project that is not open opens both.
    panel.project(BLOG).click();
    expect(&panel.project(BLOG)).to_have_attribute("data-active", "true");
    expect(&panel.0.board_name()).to_have_count(0);
    features.click();
    expect(&panel.0.column("Planning")).to_be_visible();
    expect(&panel.0.board_name()).to_have_text("Features");

    // An agent that ends goes from its board's row at once.
    page.evaluate(
        "async () => {
          const sessions = await window.electronAPI.sessions.list();
          const session = sessions.find(({ id }) => id === 'task-search-session');
          window.__mockFireStatus(session.id, { ...session, status: 'exited', exitCode: 0 });
        }",
    );
    expect(&features.get_by_label("1 idle, 1 thinking")).to_have_count(0);
    expect(&features.get_by_label("1 thinking")).to_be_visible();
}

fn folding() {
    let panel = Panel::open();
    let storefront = panel.project(STOREFRONT);
    panel.project(BLOG).click();
    expect(&panel.project(BLOG)).to_have_attribute("data-active", "true");

    // Anywhere on the row folds it, and opens nothing.
    expect(&storefront).to_have_attribute("aria-expanded", "true");
    panel.id(&format!("project-name-{STOREFRONT}")).click();
    expect(&panel.board(BUGFIX)).to_have_count(0);
    panel.id(&format!("project-fold-{STOREFRONT}")).click();
    expect(&panel.board(BUGFIX)).to_be_visible();
    storefront.press("Enter");
    expect(&storefront).to_have_attribute("aria-expanded", "false");
    expect(&panel.project(BLOG)).to_have_attribute("data-active", "true");
    expect(&panel.board(BUGFIX)).to_have_count(0);
    expect(&storefront.get_by_label("1 idle, 2 thinking")).to_be_visible();
    expect(&storefront.get_by_test_id("sidebar-paused-count")).to_be_visible();

    let group = panel.group();
    expect(&group.get_by_test_id("sidebar-activity-counts")).to_have_count(0);
    group.get_by_text("Shop").click();
    expect(&storefront).to_have_count(0);
    expect(&group.get_by_label("1 idle, 2 thinking")).to_be_visible();

    let folded = || {
        panel.0.0.evaluate(
            "async () => (await window.electronAPI.config.getGlobal()).foldedProjects ?? null",
        )
    };
    poll(folded).to_be(json!([STOREFRONT]));
}

fn new_board() {
    let panel = Panel::open();
    panel.id("sidebar-footer-more-button").click();
    panel.id("sidebar-add-board-button").click();
    let (input, confirm) = (
        panel.id("sidebar-name-input"),
        panel.id("sidebar-name-confirm"),
    );
    expect(&input).to_be_focused();
    expect(&confirm).to_be_disabled();

    input.fill("bugfix");
    expect(&panel.id("sidebar-name-error")).to_be_visible();
    expect(&confirm).to_be_disabled();
    // Enter makes none either.
    input.press("Enter");
    expect(&panel.id("sidebar-name-dialog")).to_be_visible();

    input.fill("Spikes");
    expect(&panel.id("sidebar-name-error")).to_have_count(0);
    // The list has the new board before the core has answered. Its own name is not taken then.
    panel.0.0.evaluate(
        "() => {
          const boards = window.electronAPI.projectBoards;
          const create = boards.create;
          boards.create = async (...given) => {
            const made = await create(...given);
            await new Promise((release) => { window.__answerCreate = release; });
            return made;
          };
        }",
    );
    input.press("Enter");
    expect(&panel.names(STOREFRONT)).to_have_texts(&["Features", "Bugfix", "Spikes"]);
    expect(&panel.id("sidebar-name-dialog")).to_be_visible();
    expect(&panel.id("sidebar-name-error")).to_have_count(0);
    panel.0.0.evaluate("() => { window.__answerCreate(); }");
    expect(&panel.id("sidebar-name-dialog")).to_have_count(0);
    expect(&panel.0.board_name()).to_have_text("Spikes");
    expect(&panel.0.column("To Do")).to_be_visible();
    expect(&panel.0.column("Planning")).to_have_count(0);
}

fn first_extra_board() {
    let panel = Panel::open();
    panel.project(BLOG).right_click();
    panel
        .id("project-context-menu")
        .get_by_text("Add board")
        .click();
    expect(&panel.id("sidebar-name-note")).to_contain_text("Default");
    // Named as the board it clashes with is, and in place of the note.
    panel.id("sidebar-name-input").fill("default");
    expect(&panel.id("sidebar-name-error"))
        .to_have_text("A board named \"Default\" already exists.");
    expect(&panel.id("sidebar-name-note")).to_have_count(0);
    panel.id("sidebar-name-input").fill("Posts");
    panel.id("sidebar-name-confirm").click();
    expect(&panel.names(BLOG)).to_have_texts(&["Default", "Posts"]);
    // It was another project's, which opens with it.
    expect(&panel.project(BLOG)).to_have_attribute("data-active", "true");
    expect(&panel.0.board_name()).to_have_text("Posts");
}

/// The one board of the project has a column that a new board has not.
const COLUMNS_OF_BLOG: &str = "
window.__mockPreConfigure((state) => {
  ['To Do', 'Planning', 'Done'].forEach((name, position) => {
    const stock = state.DEFAULT_SWIMLANES.find((lane) => lane.name === name);
    state.swimlanes.push({
      ...stock, id: `blog-${position}`, projectId: 'project-blog', position, created_at: new Date().toISOString(),
    });
  });
});
";

fn project_menu_copies() {
    let panel = Panel(App::open_with("{}", COLUMNS_OF_BLOG));
    panel.project(BLOG).right_click();
    panel
        .id("project-context-menu")
        .get_by_text("Duplicate board")
        .click();
    panel.id("sidebar-name-input").fill("Drafts");
    panel.id("sidebar-name-confirm").click();
    expect(&panel.names(BLOG)).to_have_texts(&["Default", "Drafts"]);
    expect(&panel.0.board_name()).to_have_text("Drafts");
    expect(&panel.0.column("Planning")).to_be_visible();
}

fn board_menu_changes_boards() {
    let panel = Panel::open();
    let page = &panel.0.0;
    panel.board(BUGFIX).right_click();
    panel.menu_row("Rename").click();
    let input = panel.board(BUGFIX).locator("input");
    input.fill("Defects");
    input.press("Enter");
    expect(&panel.id(&format!("board-name-{BUGFIX}"))).to_have_text("Defects");

    // A copy has the columns and none of the tasks.
    panel.board(BUGFIX).right_click();
    panel.menu_row("Duplicate board").click();
    expect(&panel.id("sidebar-name-note")).to_contain_text("Defects");
    panel.id("sidebar-name-input").fill("Hotfix");
    panel.id("sidebar-name-confirm").click();
    expect(&panel.0.board_name()).to_have_text("Hotfix");
    let reproduce = panel.0.column("Reproduce");
    expect(&reproduce).to_be_visible();
    expect(&reproduce.get_by_text("Fix totals")).to_have_count(0);

    // A board with a running agent stays, and the toast says why.
    panel.board(FEATURES).right_click();
    panel.menu_row("Delete").click();
    expect(&page.get_by_text("Delete Features and its 2 tasks?")).to_be_visible();
    panel.confirm_delete();
    let told = page
        .get_by_test_id("toast")
        .having_text("Couldn't delete board");
    expect(&told).to_be_visible();
    expect(&panel.board(FEATURES)).to_be_visible();

    // An empty one goes, and another one shows. Only Features has a Planning column of the two that are left.
    page.locator(r#"[data-testid^="board-row-"]"#)
        .having_text("Hotfix")
        .right_click();
    panel.menu_row("Delete").click();
    expect(&page.get_by_text("Delete Hotfix?")).to_be_visible();
    panel.confirm_delete();
    expect(&panel.names(STOREFRONT)).to_have_texts(&["Features", "Defects"]);
    expect(&panel.0.board_name()).to_have_text("Features");
    expect(&panel.0.column("Planning")).to_be_visible();
}

fn edit_columns() {
    let panel = Panel::open();
    panel.board(BUGFIX).right_click();
    panel.menu_row("Edit columns").click();
    panel.0.expect_manager_of_bugfix();
}

fn boards_reorder() {
    let panel = Panel::open();
    let page = &panel.0.0;
    let (from, to) = (
        panel.board(BUGFIX).bounding_box(),
        panel.board(FEATURES).bounding_box(),
    );
    let (x, y) = from.middle();
    page.mouse_move(x, y);
    page.mouse_down();
    page.mouse_move_in(x, y - 10.0, 3);
    page.mouse_move_in(x, to.y + to.height * 0.25, 10);
    page.mouse_up();
    expect(&panel.names(STOREFRONT)).to_have_texts(&["Bugfix", "Features"]);
    // A drag is no click, so the open board is the one that was open.
    expect(&panel.0.board_name()).to_have_text("Features");
    let in_group = page
        .locator(&format!(r#"[data-sidebar-group-list="{GROUP}"]"#))
        .get_by_test_id(&format!("project-row-{STOREFRONT}"));
    expect(&in_group).to_be_visible();

    panel.board(BUGFIX).right_click();
    expect(&panel.menu_row("Move up")).to_be_disabled();
    panel.menu_row("Move down").click();
    expect(&panel.names(STOREFRONT)).to_have_texts(&["Features", "Bugfix"]);
    panel.board(BUGFIX).right_click();
    expect(&panel.menu_row("Move down")).to_be_disabled();
    panel.menu_row("Move up").click();
    expect(&panel.names(STOREFRONT)).to_have_texts(&["Bugfix", "Features"]);
}

fn project_past_boards() {
    let panel = Panel::open();
    let page = &panel.0.0;
    let blog = panel.project(BLOG).bounding_box();
    let storefront = panel
        .id(&format!("project-block-{STOREFRONT}"))
        .bounding_box();
    let (x, y) = (blog.x + 60.0, blog.middle().1);
    page.mouse_move(x, y);
    page.mouse_down();
    page.mouse_move(x, y + 8.0);
    panel.creep(x, y + 8.0, storefront.y + 70.0);
    panel.expect_whole();
    expect(&panel.slot()).to_have_count(1);
    page.mouse_up();
    expect(&panel.slot()).to_have_count(0);
    panel.expect_group_of(BLOG, GROUP);
}

fn project_with_boards() {
    let panel = Panel::open();
    let page = &panel.0.0;
    let (row, blog): (Area, Area) = (
        panel.project(STOREFRONT).bounding_box(),
        panel.project(BLOG).bounding_box(),
    );
    let (x, y) = (row.x + 60.0, row.middle().1.round());
    page.mouse_move(x, y);
    page.mouse_down();
    panel.creep(x, y, blog.y - 20.0);
    // Where the pointer is, and not the height of the whole block below it.
    page.mouse_move(x, blog.y + 6.0);
    let before = panel
        .id(&format!("project-block-{BLOG}"))
        .locator("xpath=preceding-sibling::*[1]");
    expect(&before).to_have_attribute("data-testid", "sidebar-drop-slot");
    panel.creep(x, blog.y, y + 260.0);
    panel.expect_whole();
    page.mouse_move(x, y);
    expect(&panel.slot()).to_have_count(0);
    page.mouse_up();
    panel.expect_group_of(STOREFRONT, GROUP);
}

fn dragged_board() {
    let panel = Panel::open();
    let page = &panel.0.0;
    let row = panel.board(BUGFIX).bounding_box();
    let name = panel.id(&format!("board-name-{BUGFIX}")).bounding_box();
    page.mouse_move(row.x + 60.0, row.y + 18.0);
    page.mouse_down();
    page.mouse_move(row.x + 60.0, row.y + 28.0);
    let ghost = panel.id("sidebar-drag-ghost");
    expect(&ghost).to_have_text(pattern(r"^Bugfix\s*1\s*1$", ""));
    expect(&ghost.get_by_label("1 thinking")).to_be_attached();
    expect(&ghost.locator("button")).to_have_count(0);
    poll(|| (ghost.get_by_text("Bugfix").bounding_box().x - name.x).abs() < 2.0).to_be(true);
    page.mouse_up();
    expect(&ghost).to_have_count(0);
}

fn key_on_the_menu_button() {
    let panel = Panel::open();
    let page = &panel.0.0;
    // The terminal of the open board takes the focus once it is there, and an Escape then goes to its agent.
    let keyboard = r#"[data-testid="terminal-session-pane"] .xterm-helper-textarea"#;
    expect(&page.locator(keyboard).first()).to_be_focused();
    panel.id(&format!("board-menu-{BUGFIX}")).press("Enter");
    expect(&panel.menu()).to_be_visible();
    expect(&panel.board(FEATURES)).to_have_attribute("data-active", "true");
    // The first one closes the tip of the button that has the focus.
    page.press("Escape");
    page.press("Escape");
    expect(&panel.menu()).to_have_count(0);

    // The row itself still takes the key.
    panel.board(BUGFIX).press("Enter");
    expect(&panel.board(BUGFIX)).to_have_attribute("data-active", "true");
}

/// How light the header and the panel under it are painted. A canvas mixes the color, which the style does not give as `rgb()`.
const LIGHTNESS: &str = "(element) => {
  const context = document.createElement('canvas').getContext('2d', { willReadFrequently: true });
  const painted = (node) => {
    context.fillStyle = getComputedStyle(node).backgroundColor;
    context.fillRect(0, 0, 1, 1);
    const [red, green, blue] = context.getImageData(0, 0, 1, 1).data;
    return (red + green + blue) / 3;
  };
  let panel = element.parentElement;
  while (getComputedStyle(panel).backgroundColor === 'rgba(0, 0, 0, 0)') panel = panel.parentElement;
  return [painted(element), painted(panel)];
}";

fn hovered_header() {
    let panel = Panel::open();
    let page = &panel.0.0;
    let header = page.locator(".sidebar-group-row").first();
    let lightness = || -> (f64, f64) {
        serde_json::from_value(header.evaluate(LIGHTNESS)).expect("two numbers")
    };
    let settled = || {
        poll(|| header.evaluate("(element) => element.getAnimations().length")).to_be(0);
        lightness()
    };
    // Lighter in a dark theme and darker in a light one, as the hover of every other row is.
    let dark = ["dark", "moon", "forest", "ocean", "ember", "rust"];
    let light = ["light", "clay", "sand", "mint", "sky", "peach"];
    let themes = dark
        .map(|theme| (theme, 1.0))
        .into_iter()
        .chain(light.map(|theme| (theme, -1.0)));
    for (theme, direction) in themes {
        page.mouse_move(1200.0, 500.0);
        page.evaluate_with(
            "(name) => {
              const { classList } = document.documentElement;
              [...classList].filter((name) => name.startsWith('theme-')).forEach((name) => classList.remove(name));
              if (name !== 'dark') classList.add(`theme-${name}`);
            }",
            theme,
        );
        let (at_rest, around) = settled();
        header.hover();
        let step = || (lightness().0 - at_rest) * direction;
        poll(|| step() > 2.0).to_be(true);
        assert!(settled().0 < around, "{theme}");
        assert!(step() < 15.0, "{theme}");
    }
}

/// Rows touch, so that no strip between two of them takes no click. The tint is painted inside a row's own see-through edges.
fn tints_keep_clear() {
    let panel = Panel::open();
    let edges: Vec<(bool, f64, f64)> = panel.0.0.read(
        r#"() => [...document.querySelectorAll('[data-testid="sidebar-project-list"] :is([data-testid^="project-row-"], [data-testid^="board-row-"], [data-testid^="project-group-"])')].map((row) => {
          const box = row.getBoundingClientRect();
          const style = getComputedStyle(row);
          const isTile = style.backgroundClip === 'padding-box';
          return [
            isTile,
            box.top + (isTile ? parseFloat(style.borderTopWidth) : 0),
            box.bottom - (isTile ? parseFloat(style.borderBottomWidth) : 0),
          ];
        })"#,
        Value::Null,
    );
    assert!(edges.iter().filter(|(is_tile, ..)| *is_tile).count() > 3);
    assert!(edges.iter().any(|(is_tile, ..)| !is_tile));
    for pair in edges.windows(2) {
        let [(is_tile, _, bottom), (next_is_tile, top, _)] = pair else {
            unreachable!("two of them");
        };
        assert!(
            !(*is_tile || *next_is_tile) || top - bottom > 3.0,
            "{pair:?}"
        );
    }
}

fn smallest_window() {
    const LONG: &str = "Customer support and refunds backlog cleanup";
    let panel = Panel::open();
    let page = &panel.0.0;
    page.set_viewport_size(964, 600);
    page.evaluate_with(
        "(name) => window.electronAPI.projectBoards.rename('project-storefront', 'board-bugfix', name)",
        LONG,
    );
    let row = panel.board(BUGFIX);
    expect(&row).to_contain_text(LONG);
    row.click();
    expect(&panel.0.board_name()).to_have_text(LONG);
    let (row, footer) = (
        row.bounding_box(),
        panel.id("sidebar-footer").bounding_box(),
    );
    assert!(row.right() <= footer.right() + 1.0);
    let button = panel.id(&format!("board-menu-{BUGFIX}")).bounding_box();
    assert!(button.right() <= row.right());
}

fn group_menu() {
    let panel = Panel::open();
    let page = &panel.0.0;
    let groups = page.locator(r#"[data-testid^="project-group-"]"#);
    expect(&groups).to_have_count(1);
    page.evaluate(
        "async () => {
          await window.electronAPI.projectGroups.create({ name: 'Elsewhere' });
          window.__mockFireProjectListChanged();
        }",
    );
    expect(&groups.having_text("Elsewhere")).to_be_visible();

    page.evaluate("() => { window.__mockFolderPath = '/mock/toolshed'; }");
    panel.group().right_click();
    panel
        .id("group-context-menu")
        .get_by_role(&Role::named("menuitem", "Add project"))
        .click();
    let added = page
        .locator(&format!(r#"[data-sidebar-group-list="{GROUP}"]"#))
        .locator(r#"[data-testid^="project-row-"]"#)
        .having_text("toolshed");
    expect(&added).to_be_visible();
}
