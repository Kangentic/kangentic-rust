//! The settings are a panel beside the rail of the app, and only the content behind it is dimmed. The rail, the title bar and the status
//! bar can still be clicked. Each closes the settings and goes where it says. What was open under the settings is shown again, and not
//! closed.
use crate::app::{fill, launch_seeded, wait_for_board};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator};
use crate::page::Page;
use crate::runner::File;
use crate::steps::set_timeout;

pub const FILE: File = File::free(&[
    (
        "with Settings open, the chrome closes it and goes where it says",
        closes_and_goes,
    ),
    (
        "with the status bar hidden, the dim runs to the window's bottom",
        dim_without_status_bar,
    ),
]);

const FIND: &str = "ControlOrMeta+Shift+F";

struct App {
    page: Page,
    panel: Locator,
}

impl App {
    #[track_caller]
    fn open(has_status_bar: bool) -> Self {
        let page = launch_seeded(&fill(
            include_str!("seeds/settings_drawer_chrome.js"),
            &[("HAS_STATUS_BAR", &has_status_bar.to_string())],
        ));
        wait_for_board(&page);
        let panel = page.get_by_test_id("settings-panel");
        Self { page, panel }
    }

    fn part(&self, id: &str) -> Locator {
        self.page.get_by_test_id(id)
    }

    #[track_caller]
    fn click(&self, id: &str) {
        self.part(id).click();
    }

    #[track_caller]
    fn expect_shown(&self, id: &str) {
        expect(&self.part(id)).to_be_visible();
    }

    #[track_caller]
    fn expect_gone(&self, id: &str) {
        expect(&self.part(id)).to_have_count(0);
    }

    #[track_caller]
    fn open_settings(&self) {
        self.click("settings-button");
        expect(&self.panel).to_be_visible();
    }

    /// The settings are closed, and this is on screen.
    #[track_caller]
    fn expect_only(&self, id: &str) {
        expect(&self.panel).to_have_count(0);
        self.expect_shown(id);
    }

    /// Back to the board, and the page is closed.
    #[track_caller]
    fn leave(&self, opened: &str) {
        self.click("app-rail-projects");
        expect(&self.panel).to_have_count(0);
        self.expect_gone(opened);
    }

    #[track_caller]
    fn close_palette(&self) {
        self.page.press("Escape");
        self.expect_gone("search-palette");
    }

    /// From the settings to a page, and from the settings over that page back to it.
    #[track_caller]
    fn check_way_to(&self, button: &str, opened: &str) {
        self.open_settings();
        self.click(button);
        self.expect_only(opened);

        self.open_settings();
        self.expect_shown(opened);
        self.click(button);
        self.expect_only(opened);
        self.leave(opened);
    }

    /// The keys of a page that is open under the settings.
    #[track_caller]
    fn check_keys_of(&self, button: &str, opened: &str, keys: &str) {
        self.click(button);
        self.expect_shown(opened);
        self.open_settings();
        self.page.press(keys);
        self.expect_only(opened);
        self.leave(opened);
    }

    /// The dim ends at the place that `end` reads.
    #[track_caller]
    fn expect_dim_to(&self, end: &str) {
        poll(|| {
            self.page.evaluate(&format!(
                "() => {{
                  const dim = document.querySelector('[data-testid=\"settings-panel\"]')?.parentElement;
                  const statusBar = document.querySelector('[data-testid=\"app-status-bar\"]');
                  return Math.abs(dim?.getBoundingClientRect().bottom - {end}) <= 1;
                }}"
            ))
        })
        .to_be(true);
    }
}

fn closes_and_goes() {
    set_timeout(90_000);
    let app = App::open(true);

    // The version in the status bar.
    app.expect_shown("status-bar-version-pill");
    app.check_way_to("status-bar-version-pill", "updates-page");

    for (button, opened) in [
        ("agent-monitor-button", "monitor-page"),
        ("knowledge-graph-button", "knowledge-graph-page"),
        ("usage-stats-button", "stats-page"),
        ("update-available-button", "updates-page"),
        ("announcements-button", "announcements-page"),
    ] {
        app.check_way_to(button, opened);
    }

    app.open_settings();
    app.click("open-search-button");
    app.expect_only("search-palette");
    app.close_palette();

    app.check_keys_of(
        "app-rail-workflows",
        "workflows-page",
        "ControlOrMeta+Shift+L",
    );
    app.check_keys_of("usage-stats-button", "stats-page", "ControlOrMeta+Shift+U");

    command_terminal(&app);
    find(&app);

    app.open_settings();
    app.expect_shown("app-status-bar");
    app.expect_dim_to("statusBar?.getBoundingClientRect().top");
}

/// Its keys hide it when it is open, but not from the settings.
#[track_caller]
fn command_terminal(app: &App) {
    let button = app.part("app-rail-command-terminal");
    button.click();
    app.expect_shown("command-terminal-panel");
    app.open_settings();
    app.page.press("Control+Shift+P");
    app.expect_only("command-terminal-panel");
    expect(&button).to_have_attribute("data-active", "true");
    button.click();
    app.expect_gone("command-terminal-panel");
}

#[track_caller]
fn find(app: &App) {
    app.open_settings();
    app.page.press(FIND);
    app.expect_only("search-palette");
    app.close_palette();

    // The search can lie over the rail, so its keys open the settings here.
    app.page.press(FIND);
    app.expect_shown("search-palette");
    app.page.press("ControlOrMeta+Shift+S");
    expect(&app.panel).to_be_visible();
    app.expect_shown("search-palette");
    app.page.press(FIND);
    app.expect_only("search-palette");
    app.close_palette();
}

fn dim_without_status_bar() {
    let app = App::open(false);
    app.open_settings();
    app.expect_gone("app-status-bar");
    app.expect_dim_to("innerHeight");
}
