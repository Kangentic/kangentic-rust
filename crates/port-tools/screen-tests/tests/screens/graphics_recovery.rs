//! After the graphics failed again and again, the app starts without them. It says so once, and Settings > Performance has the switch
//! that turns them back on. A page that starts asks for the notice, because one that is sent to it could come too early and be lost.
use serde::Serialize;
use serde_json::json;

use crate::app::{fill, launch_seeded};
use crate::counted::present;
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role, pattern};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "the graphics recovery toast > fires on the launch that recovered, and carries a Settings button",
        says_so_once,
    ),
    (
        "the graphics recovery toast > draws the Settings button below the body, not inside it",
        button_below_the_body,
    ),
    (
        "the graphics recovery toast > never auto-dismisses, while an ordinary toast raised beside it does",
        stays,
    ),
    (
        "the graphics recovery toast > opens Settings on Performance when the action is clicked",
        opens_the_settings,
    ),
    (
        "Settings > Performance > re-reads config after the notice fires, so the toggle is not stale",
        reads_the_settings_again,
    ),
    (
        "Settings > Performance > explains the downgrade only when Kangentic was the one that made it",
        explains_its_own_choice,
    ),
    (
        "Settings > Performance > turning it off asks to restart, and Cancel leaves the saved value and the switch alone",
        cancel,
    ),
    (
        "Settings > Performance > Restart now saves the new value and restarts in one call",
        restarts,
    ),
    (
        "Settings > Performance > turning it back on after Kangentic turned it off asks to restart with acceleration",
        turns_back_on,
    ),
    (
        "Settings > Performance > says so when the restart fails, and leaves the switch on the saved value",
        restart_fails,
    ),
    (
        "Settings > Performance > a second confirm while the restart is still pending sends only one request",
        restarts_once,
    ),
    (
        "Settings > Performance > the restart dialog shows the restart icon, not the warning triangle",
        icon_of_the_question,
    ),
    (
        "Settings > Performance > says nothing when the user turned it off themselves",
        silent_on_the_users_choice,
    ),
]);

/// How the app starts. An open project brings a checklist for new users, which takes the clicks.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Start {
    /// The last run ended because of the graphics, and nobody was told yet.
    recovered: bool,
    /// This run draws without the graphics.
    software: bool,
    enabled: bool,
    /// Who turned them off: `app` or `user`.
    off_by: Option<&'static str>,
    /// The core saves that they are off only after the page has read the settings.
    saved_late: bool,
    project: bool,
    restart_fails: bool,
}

/// All is well, and no project is open.
const WELL: Start = Start {
    recovered: false,
    software: false,
    enabled: true,
    off_by: None,
    saved_late: false,
    project: false,
    restart_fails: false,
};

const RECOVERED: Start = Start {
    recovered: true,
    software: true,
    ..WELL
};

const fn off_by(who: &'static str) -> Start {
    Start {
        software: true,
        enabled: false,
        off_by: Some(who),
        ..WELL
    }
}

struct App {
    page: Page,
}

impl App {
    #[track_caller]
    fn start(how: &Start) -> Self {
        let how = json!(how).to_string();
        let seed = fill(include_str!("seeds/graphics_recovery.js"), &[("HOW", &how)]);
        Self {
            page: launch_seeded(&seed),
        }
    }

    #[track_caller]
    fn start_in_performance(how: &Start) -> Self {
        let app = Self::start(how);
        app.open_performance();
        app
    }

    #[track_caller]
    fn open_performance(&self) {
        self.page.evaluate(
            "() => {
              const settings = window.__zustandStores.config.getState();
              settings.setLastSettingsTab('performance');
              settings.setSettingsOpen(true);
            }",
        );
    }

    fn toast(&self) -> Locator {
        self.page.get_by_test_id("toast")
    }

    fn switch(&self) -> Locator {
        self.page
            .get_by_role(&Role::named("switch", "Graphics acceleration"))
    }

    #[track_caller]
    fn expect_switched(&self, is_on: bool) {
        let state = if is_on { "true" } else { "false" };
        expect(&self.switch()).to_have_attribute("aria-checked", state);
    }

    /// The question about the restart.
    fn question(&self) -> Locator {
        self.page.get_by_test_id("graphics-restart-confirm")
    }

    fn answer(&self, name: &str) -> Locator {
        self.question().get_by_role(&Role::named("button", name))
    }

    /// The restarts the core was asked for, each with or without the graphics.
    #[track_caller]
    fn restarts(&self) -> Vec<bool> {
        self.page
            .read("() => window.__mockGraphicsRestartRequests ?? []", ())
    }

    /// The line that says who turned the graphics off.
    fn explanation(&self) -> Locator {
        self.page.get_by_test_id("graphics-acceleration-notice")
    }
}

fn says_so_once() {
    let app = App::start(&Start {
        project: true,
        ..RECOVERED
    });
    let toast = app.toast();
    expect(&toast).to_have_count(1);
    expect(&toast.get_by_test_id("toast-title")).to_have_text("Graphics acceleration off");
    expect(&toast.get_by_test_id("toast-body"))
        .to_have_text("Repeated failures shut down your last run.");
    // It names no cause, because nobody knows it, and no number.
    expect(&toast).not().to_contain_text(pattern("driver", "i"));
    expect(&toast).not().to_contain_text(pattern(r"\d", ""));
    expect(&toast.get_by_role(&Role::exactly("button", "Settings"))).to_be_visible();
}

fn button_below_the_body() {
    let app = App::start(&Start {
        project: true,
        ..RECOVERED
    });
    let toast = app.toast();
    expect(&toast).to_have_count(1);
    expect(&toast.get_by_test_id("toast-action")).to_have_text("Settings");
    let place: Option<(bool, bool)> = serde_json::from_value(toast.evaluate(
        r#"(card) => {
          const body = card.querySelector('[data-testid="toast-body"]');
          const button = card.querySelector('[data-testid="toast-action"]');
          if (!body || !button) return null;
          const follows = body.compareDocumentPosition(button) & Node.DOCUMENT_POSITION_FOLLOWING;
          return [body.contains(button), follows !== 0];
        }"#,
    ))
    .expect("two answers or none");
    let (is_inside, is_after) = present(place, "a body and a button");
    assert!(!is_inside, "the button is inside the body");
    assert!(is_after, "the button comes before the body");
}

fn stays() {
    let app = App::start(&Start {
        project: true,
        ..RECOVERED
    });
    let toasts = app.toast();
    expect(&toasts).to_have_count(1);
    // A usual toast beside it shows when the time for those is over.
    app.page.evaluate(
        "() => {
          const toast = { title: 'Usual', message: 'One that goes by itself.' };
          window.__zustandStores.toast.getState().addToast(toast);
        }",
    );
    expect(&toasts).to_have_count(2);
    expect(&toasts).timeout(9_000).to_have_count(1);
    expect(&toasts.get_by_test_id("toast-title")).to_have_text("Graphics acceleration off");
}

fn opens_the_settings() {
    let app = App::start(&RECOVERED);
    app.toast()
        .get_by_role(&Role::exactly("button", "Settings"))
        .click();
    expect(&app.page.get_by_text_exactly("Graphics acceleration")).to_be_visible();
    expect(&app.page.get_by_text_exactly("Animations")).to_be_visible();
}

fn reads_the_settings_again() {
    // An open project would read the settings once more by itself, and hide that the notice did not.
    let app = App::start(&Start {
        saved_late: true,
        ..RECOVERED
    });
    expect(&app.toast()).to_have_count(1);
    app.open_performance();
    app.expect_switched(false);
}

fn explains_its_own_choice() {
    let app = App::start_in_performance(&Start {
        project: true,
        ..off_by("app")
    });
    expect(&app.explanation()).to_be_visible();
    expect(&app.explanation())
        .to_contain_text("Kangentic turned this off after repeated failures.");
}

fn cancel() {
    let app = App::start_in_performance(&WELL);
    app.expect_switched(true);
    app.switch().click();
    let question = app.question();
    expect(&question).to_be_visible();
    expect(&question).to_contain_text("Restart without graphics acceleration?");
    expect(&question).to_contain_text("Kangentic restarts to apply this.");
    app.answer("Cancel").click();

    expect(&question).to_have_count(0);
    app.expect_switched(true);
    assert_eq!(app.restarts(), [false; 0]);
}

fn restarts() {
    let app = App::start_in_performance(&WELL);
    app.switch().click();
    app.answer("Restart now").click();
    expect(&app.question()).to_have_count(0);
    poll(|| app.restarts()).to_be(vec![false]);
    app.expect_switched(false);
}

fn turns_back_on() {
    let app = App::start_in_performance(&off_by("app"));
    app.switch().click();
    expect(&app.question()).to_contain_text("Restart with graphics acceleration?");
    app.answer("Restart now").click();
    poll(|| app.restarts()).to_be(vec![true]);
    expect(&app.explanation()).to_have_count(0);
}

fn restart_fails() {
    let app = App::start_in_performance(&Start {
        restart_fails: true,
        ..WELL
    });
    app.switch().click();
    app.answer("Restart now").click();
    expect(&app.question()).to_have_count(0);
    let toast = app.toast().having_text("Couldn't restart");
    expect(&toast).to_have_count(1);
    expect(&toast.get_by_test_id("toast-body"))
        .to_have_text("Restart Kangentic to apply the change.");
    app.expect_switched(true);
}

fn restarts_once() {
    let app = App::start_in_performance(&WELL);
    // The restart has no end, so the question stays for a second answer.
    app.page
        .evaluate("() => { window.__mockGraphicsRestartHold = true; }");
    app.switch().click();
    let question = app.question();
    expect(&question).to_be_visible();
    app.answer("Restart now").click();
    poll(|| app.restarts()).until(|restarts| restarts.len() == 1);
    expect(&question).to_be_visible();
    app.answer("Restart now").click();
    // A second request would be made during the click.
    assert_eq!(app.restarts().len(), 1);

    app.page
        .evaluate("() => { window.__mockGraphicsRestartHoldRelease?.(); }");
    expect(&question).to_have_count(0);
    assert_eq!(app.restarts(), [false]);
}

fn icon_of_the_question() {
    let app = App::start_in_performance(&WELL);
    app.switch().click();
    let question = app.question();
    expect(&question).to_be_visible();
    expect(&question.locator("svg.lucide-rotate-cw")).to_have_count(1);
    let warning = "svg.lucide-triangle-exclamation-point, svg.lucide-triangle-alert, svg.lucide-alert-triangle";
    expect(&question.locator(warning)).to_have_count(0);
}

fn silent_on_the_users_choice() {
    let app = App::start_in_performance(&Start {
        project: true,
        ..off_by("user")
    });
    expect(&app.page.get_by_text_exactly("Graphics acceleration")).to_be_visible();
    expect(&app.explanation()).to_have_count(0);
}
