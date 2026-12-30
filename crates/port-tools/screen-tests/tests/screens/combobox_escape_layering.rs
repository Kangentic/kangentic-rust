//! Escape in an open list of a field closes the list and nothing else. The settings or the dialog around it close with the next one.
use crate::app::{create_project, launch_page, open_settings, run_id, settle_frames};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role, pattern};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "Settings > Agent: Escape closes the agent menu, not the panel, from the input and from an option",
        agent,
    ),
    (
        "Settings > Agent: Escape closes the model menu, not the panel, from the input and from an option, without re-firing the rescan",
        model,
    ),
    (
        "Settings > Terminal: Escape closes the font menu, not the panel, from the input and from an option",
        font,
    ),
    (
        "NewTaskDialog: Escape closes the effort menu, not the dialog",
        effort,
    ),
]);

const WAIT: u64 = 3_000;
/// The app asks the core for the models at most once in this time. So the page's clock goes past it before each Escape. Else a look-up that
/// the key set off would never reach the core.
const RESCAN_PAUSE: i64 = 60_000;

/// A field of the page with a list of choices.
struct Field {
    page: Page,
    id: &'static str,
}

impl Field {
    /// A field on this tab of the settings.
    #[track_caller]
    fn in_settings(tab: &'static str, id: &'static str) -> Self {
        let page = launch_page();
        page.install_clock(None);
        create_project(&page, &format!("escape-layering-{}", run_id()));
        open_settings(&page);
        page.get_by_role(&Role::exactly("button", tab)).click();
        let field = Self { page, id };
        expect(&field.input()).timeout(WAIT).to_be_visible();
        field
    }

    fn input(&self) -> Locator {
        self.page
            .locator(&format!("input[data-testid=\"{}\"]", self.id))
    }

    fn menu(&self) -> Locator {
        self.page.get_by_test_id(&format!("{}-menu", self.id))
    }

    fn panel(&self) -> Locator {
        self.page.get_by_test_id("settings-panel")
    }

    #[track_caller]
    fn open(&self) {
        self.input()
            .locator("xpath=..")
            .locator(r#"button[aria-label="Open dropdown"]"#)
            .click();
        expect(&self.menu()).timeout(WAIT).to_be_visible();
    }

    #[track_caller]
    fn escape_closes_only_the_menu(&self) {
        self.page.press("Escape");
        expect(&self.menu()).timeout(WAIT).to_be_hidden();
        expect(&self.panel()).to_be_visible();
        // Settings that close can still be seen for a while, and have this class from the key on.
        expect(&self.panel())
            .not()
            .to_have_class(pattern("overlay-panel-out", ""));
    }

    /// An option that the arrow keys go to shows no tip, which would take the Escape for itself.
    #[track_caller]
    fn expect_no_tip(&self) {
        settle_frames(&self.page, 2);
        expect(&self.page.locator("[data-tooltip]")).to_have_count(0);
        expect(&self.menu()).to_be_visible();
    }

    /// With no list open the key closes the settings. An open one would have taken it, so this also shows that none came back.
    #[track_caller]
    fn escape_closes_the_settings(&self) {
        self.page.press("Escape");
        expect(&self.panel()).timeout(WAIT).to_be_hidden();
    }

    /// Escape in the field, and then on an option. From there the field gets the keyboard back, and does not open again for it.
    #[track_caller]
    fn escape_from_both(&self, option: &Locator) {
        self.open();
        self.escape_closes_only_the_menu();
        self.open();
        self.page.press("ArrowDown");
        expect(option).to_be_focused();
        self.expect_no_tip();
        self.escape_closes_only_the_menu();
        expect(&self.input()).to_be_focused();
        self.escape_closes_the_settings();
    }
}

fn agent() {
    let field = Field::in_settings("Agent", "project-default-agent");
    let option = field
        .page
        .get_by_test_id("project-default-agent-option-claude");
    field.escape_from_both(&option);
}

fn font() {
    let field = Field::in_settings("Terminal", "terminal-font-family");
    let option = field.menu().locator("[data-font-option]").first();
    field.escape_from_both(&option);
}

fn model() {
    let field = Field::in_settings("Agent", "project-default-model");
    field.page.evaluate(
        "() => {
          const { agents } = window.electronAPI;
          const original = agents.list;
          window.__rescans = 0;
          agents.list = (isAnew, ...rest) => {
            if (isAnew) window.__rescans += 1;
            return original(isAnew, ...rest);
          };
        }",
    );
    let rescans = || -> u32 { field.page.read("() => window.__rescans", ()) };

    // Each time the user opens the list, the models are looked up again.
    field.open();
    poll(rescans).until(|count| *count > 0);
    field.page.fast_forward(RESCAN_PAUSE);
    let opened = rescans();
    field.escape_closes_only_the_menu();
    poll(rescans).to_be(opened);

    field.open();
    poll(rescans).until(|count| *count > opened);
    field.page.fast_forward(RESCAN_PAUSE);
    field.page.press("ArrowDown");
    let option = field.menu().locator("[data-model-option]").first();
    expect(&option).to_be_focused();
    field.expect_no_tip();
    let before = rescans();
    // The field gets the keyboard back, which is no wish of the user to open it.
    field.escape_closes_only_the_menu();
    expect(&field.input()).to_be_focused();
    poll(rescans).to_be(before);
    field.escape_closes_the_settings();
}

fn effort() {
    let page = launch_page();
    create_project(&page, &format!("escape-layering-{}", run_id()));
    page.locator(r#"[data-swimlane-name="To Do"]"#)
        .locator("text=Add task")
        .click();
    let title = page.locator(r#"input[placeholder="Task title"]"#);
    title.wait_visible(5_000);
    let dialog = page.get_by_test_id("new-task-dialog");
    expect(&dialog).to_be_visible();
    page.get_by_test_id("task-advanced-toggle").click();

    let field = Field {
        page: page.clone(),
        id: "task-effort-override",
    };
    field.open();
    page.press("Escape");
    expect(&field.menu()).timeout(WAIT).to_be_hidden();
    expect(&dialog).to_be_visible();
    // The form has a change by now, so the dialog asks before it closes.
    page.press("Escape");
    page.locator(r#"button:has-text("Discard")"#).click();
    title.wait_hidden(2_000);
}
