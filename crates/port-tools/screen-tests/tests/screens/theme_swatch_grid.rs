//! The tiles on the Theme tab, one for each theme in its own colors. Without this a user can lose the keyboard there, be left in a theme
//! they only tried, or not get the one they chose for the dark or the light side of their system.
//!
//! No test names a color. Each compares an element with itself before and after a change.
use kangentic_browser_page::Media;
use serde_json::{Value, json};

use crate::app::{create_project, launch_page, open_settings, run_id};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role};
use crate::page::Page;
use crate::runner::File;
use crate::values::matches;

pub const FILE: File = File::free(&[
    (
        "Theme swatch grid > is a radiogroup with one named radio per theme, still inside the registry row",
        one_radio_for_each,
    ),
    (
        "Theme swatch grid > each swatch carries its own theme class, so the palette comes from index.css",
        own_class,
    ),
    (
        "Theme swatch grid > clicking a tile writes the project override and re-themes the app",
        click_saves,
    ),
    (
        "Theme swatch grid > a tile keeps its own palette when the app switches to a light theme",
        keeps_its_colors,
    ),
    (
        "Theme swatch grid > arrow keys, Home and End move the selection and re-theme live",
        arrows,
    ),
    (
        "Theme swatch grid > a letter jumps to the next theme starting with it, and an unmatched letter does nothing",
        letters,
    ),
    (
        "Theme swatch grid > resting the pointer on a tile previews it without committing, and leaving reverts",
        preview,
    ),
    (
        "Theme swatch grid > committing the hovered theme never flashes the old one on the way",
        no_flash,
    ),
    (
        "Theme swatch grid > a keyboard move ends a hover preview instead of being masked by it",
        key_ends_preview,
    ),
    (
        "Theme swatch grid > closing the panel mid-preview reverts to the committed theme",
        close_ends_preview,
    ),
    (
        "Theme swatch grid > Escape still closes the panel with a tile focused",
        escape_closes,
    ),
    (
        "Theme swatch grid > following the system keeps the shown theme and gives each base its own choice",
        follows_the_system,
    ),
    (
        "Theme swatch grid > the OS side decides which choice paints, and an OS flip repaints with no write",
        system_changes_sides,
    ),
    (
        "Theme swatch grid > turning following off keeps whichever theme is showing",
        follows_no_longer,
    ),
    (
        "Theme swatch grid > the FOUC key in localStorage only ever holds a committed theme, never a preview",
        key_for_the_next_start,
    ),
]);

/// The id and the name of each theme, in the order of the tiles.
const THEMES: [(&str, &str); 12] = [
    ("dark", "Graphite"),
    ("rust", "Rust"),
    ("moon", "Moon"),
    ("forest", "Forest"),
    ("ocean", "Ocean"),
    ("ember", "Ember"),
    ("light", "Paper"),
    ("clay", "Clay"),
    ("sand", "Sand"),
    ("mint", "Mint"),
    ("sky", "Sky"),
    ("peach", "Peach"),
];

/// The Theme tab of a new project, which has the theme `dark`.
struct Tab {
    page: Page,
}

impl Tab {
    #[track_caller]
    fn open() -> Self {
        Self::open_on("light")
    }

    /// The same, on a system that is `dark` or `light`.
    #[track_caller]
    fn open_on(side: &str) -> Self {
        let page = launch_page();
        create_project(&page, &format!("Theme Grid {}", run_id()));
        let tab = Self { page };
        tab.set_system(side);
        open_settings(&tab.page);
        tab.page
            .get_by_role(&Role::exactly("button", "Theme"))
            .click();
        tab.page.get_by_test_id("theme-grid").wait_visible(3_000);
        tab
    }

    #[track_caller]
    fn set_system(&self, side: &str) {
        self.page.emulate_media(&Media {
            color_scheme: side.to_owned(),
            ..Media::default()
        });
    }

    /// Escape, and the settings are gone.
    #[track_caller]
    fn close(&self) {
        self.page.press("Escape");
        self.page
            .locator(r#"h2:has-text("Settings")"#)
            .wait_hidden(2_000);
    }

    fn tile(&self, theme: &str) -> Locator {
        self.page.get_by_test_id(&format!("theme-tile-{theme}"))
    }

    fn group(&self, name: &'static str) -> Locator {
        self.page.get_by_role(&Role::named("radiogroup", name))
    }

    fn follow_switch(&self) -> Locator {
        self.page
            .get_by_role(&Role::named("switch", "Follow system appearance"))
    }

    #[track_caller]
    fn expect_checked(&self, theme: &str, is_checked: bool) {
        expect(&self.tile(theme)).to_have_attribute("aria-checked", is_checked.to_string());
    }

    #[track_caller]
    fn expect_follows(&self, follows: bool) {
        expect(&self.follow_switch()).to_have_attribute("aria-checked", follows.to_string());
    }

    /// Waits until the whole app is in this theme.
    #[track_caller]
    fn expect_shown(&self, theme: &str) {
        let shown = || {
            self.page.evaluate(
                "() => {
                  const name = [...document.documentElement.classList].find((one) => one.startsWith('theme-'));
                  return name ? name.slice('theme-'.length) : 'dark';
                }",
            )
        };
        poll(shown).to_be(theme);
    }

    /// Takes the pointer off the tiles, to the words beside them.
    #[track_caller]
    fn leave_tiles(&self) {
        self.page
            .get_by_test_id("setting-row-theme")
            .locator(":scope > div")
            .first()
            .hover();
    }

    /// What is saved for the project.
    #[track_caller]
    fn saved(&self) -> Value {
        self.page.evaluate(
            "async () => {
              const saved = await window.electronAPI.config.getProjectOverrides();
              return {
                theme: saved?.theme ?? null, follows: saved?.themeFollowsSystem ?? null,
                light: saved?.themeLight ?? null, dark: saved?.themeDark ?? null,
              };
            }",
        )
    }

    #[track_caller]
    fn expect_saved(&self, wanted: &Value) {
        poll(|| self.saved()).until(|saved| matches(saved, wanted));
    }

    /// The theme that the next start begins with, before it has read any setting.
    #[track_caller]
    fn next_start(&self) -> Value {
        self.page
            .evaluate("() => localStorage.getItem('kng-resolved-theme')")
    }
}

#[track_caller]
fn background(element: &Locator) -> Value {
    element.evaluate("(element) => getComputedStyle(element).backgroundColor")
}

fn one_radio_for_each() {
    let tab = Tab::open();
    // The search of the settings finds the tiles by this row.
    expect(&tab.page.get_by_test_id("setting-row-theme")).to_be_visible();
    let group = tab.group("Theme");
    expect(&group).to_be_visible();
    for (_, name) in THEMES {
        expect(&group.get_by_role(&Role::exactly("radio", name))).to_be_visible();
    }
    expect(&group.get_by_role(&Role::of("radio"))).to_have_count(THEMES.len());

    // Tab stops at the chosen one alone.
    tab.expect_checked("dark", true);
    expect(&tab.tile("dark")).to_have_attribute("tabindex", "0");
    tab.expect_checked("moon", false);
    expect(&tab.tile("moon")).to_have_attribute("tabindex", "-1");
}

fn own_class() {
    let tab = Tab::open();
    for (theme, _) in THEMES {
        expect(&tab.tile(theme).locator(&format!(".theme-{theme}"))).to_have_count(1);
    }
}

fn click_saves() {
    let tab = Tab::open();
    tab.tile("moon").click();
    tab.expect_checked("moon", true);
    tab.expect_checked("dark", false);
    tab.expect_shown("moon");
    // For this project, and not for all.
    tab.expect_saved(&json!({ "theme": "moon" }));
}

fn keeps_its_colors() {
    let tab = Tab::open();
    let swatch = tab.tile("dark").locator(".theme-dark");
    let panel = tab.page.get_by_test_id("settings-panel");
    let swatch_before = background(&swatch);
    let panel_before = background(&panel);
    tab.tile("clay").click();
    tab.expect_shown("clay");
    poll(|| background(&panel)).until(|color| *color != panel_before);
    poll(|| background(&swatch)).to_be(swatch_before);
}

fn arrows() {
    let tab = Tab::open();
    let press = |key: &str, theme: &str| {
        tab.page.press(key);
        tab.expect_checked(theme, true);
    };
    tab.tile("dark").click();
    expect(&tab.tile("dark")).to_be_focused();

    press("ArrowRight", "rust");
    expect(&tab.tile("rust")).to_be_focused();
    tab.expect_shown("rust");
    // A row has three tiles.
    press("ArrowDown", "ocean");
    expect(&tab.tile("ocean")).to_be_focused();
    // From the last row of the dark ones to the first of the light ones, and back.
    press("ArrowDown", "clay");
    press("ArrowUp", "ocean");

    press("End", "peach");
    press("ArrowRight", "dark");
    // Up in the first row and Down in the last one stay where they are, also in the middle.
    press("ArrowUp", "dark");
    tab.tile("moon").click();
    press("ArrowUp", "moon");
    tab.expect_shown("moon");
    tab.tile("mint").click();
    press("ArrowDown", "mint");
    tab.expect_shown("mint");

    tab.tile("dark").click();
    tab.expect_checked("dark", true);
    press("ArrowLeft", "peach");
    press("Home", "dark");
    tab.expect_shown("dark");
}

fn letters() {
    let tab = Tab::open();
    let press = |key: &str, theme: &str| {
        tab.page.press(key);
        tab.expect_checked(theme, true);
    };
    tab.tile("dark").click();
    expect(&tab.tile("dark")).to_be_focused();

    press("m", "moon");
    expect(&tab.tile("moon")).to_be_focused();
    press("m", "mint");
    // After the last one with an M comes the first again.
    press("M", "moon");
    // No name begins with it.
    press("q", "moon");
    expect(&tab.group("Theme").locator(r#"[aria-checked="true"]"#)).to_have_count(1);
}

fn preview() {
    let tab = Tab::open();
    tab.tile("moon").hover();
    tab.expect_shown("moon");
    tab.expect_checked("dark", true);
    tab.expect_checked("moon", false);
    assert_ne!(tab.saved()["theme"], "moon");

    tab.leave_tiles();
    tab.expect_shown("dark");
}

fn no_flash() {
    let tab = Tab::open();
    tab.tile("clay").hover();
    tab.expect_shown("clay");
    // From here on, each class that the page had until something changed it.
    tab.page.evaluate(
        "() => {
          const seen = [];
          const observer = new MutationObserver((records) => seen.push(...records.map((record) => record.oldValue ?? '')));
          observer.observe(document.documentElement, { attributes: true, attributeFilter: ['class'], attributeOldValue: true });
          window.__themeClasses = () => {
            seen.push(...observer.takeRecords().map((record) => record.oldValue ?? ''));
            observer.disconnect();
            return seen;
          };
        }",
    );
    tab.tile("clay").click();
    tab.expect_saved(&json!({ "theme": "clay" }));

    // The first is from before the click, and the last is the one that is there now.
    let passed: Vec<String> = tab.page.read(
        "() => [...window.__themeClasses().slice(1), document.documentElement.className]",
        (),
    );
    let others: Vec<_> = passed
        .iter()
        .filter(|class| !class.contains("theme-clay"))
        .collect();
    assert_eq!(others, Vec::<&String>::new());
    tab.expect_shown("clay");
}

fn key_ends_preview() {
    let tab = Tab::open();
    tab.tile("dark").click();
    tab.tile("ember").hover();
    tab.expect_shown("ember");
    // The pointer still rests on that tile.
    tab.page.press("ArrowRight");
    tab.expect_checked("rust", true);
    tab.expect_shown("rust");
}

fn close_ends_preview() {
    let tab = Tab::open();
    tab.tile("sky").hover();
    tab.expect_shown("sky");
    tab.close();
    tab.expect_shown("dark");
}

fn escape_closes() {
    let tab = Tab::open();
    tab.tile("dark").click();
    expect(&tab.tile("dark")).to_be_focused();
    tab.close();
}

fn follows_the_system() {
    let tab = Tab::open_on("dark");
    tab.tile("moon").click();
    tab.expect_shown("moon");
    tab.follow_switch().click();
    tab.expect_follows(true);

    // Two groups now, each with a choice of its own. The theme from before is that of the dark side.
    for name in [
        "Dark, when the system is dark",
        "Light, when the system is light",
    ] {
        expect(&tab.group(name).get_by_role(&Role::of("radio"))).to_have_count(6);
    }
    tab.expect_checked("moon", true);
    tab.expect_checked("light", true);
    // All but the two chosen ones are pale.
    for theme in ["forest", "sky"] {
        expect(&tab.tile(theme)).to_have_attribute("data-muted", "true");
    }
    for theme in ["moon", "light"] {
        expect(&tab.tile(theme))
            .not()
            .to_have_some_attribute("data-muted");
    }
    // The long names are for a screen reader. The words on the screen stay short.
    let grid = tab.page.get_by_test_id("theme-grid");
    expect(&grid.get_by_text_exactly("Dark")).to_have_count(1);
    expect(&grid.get_by_text("Dark, when the system is dark")).to_have_count(0);
    tab.expect_shown("moon");
    tab.expect_saved(&json!({ "theme": "moon", "follows": true, "dark": "moon" }));
    // Nobody chose a light one yet, so it is the default or nothing.
    let light = tab.saved()["light"].clone();
    assert!(light == "light" || light.is_null(), "{light}");

    // The arrows stay in their group.
    tab.tile("ember").click();
    tab.page.press("ArrowRight");
    tab.expect_checked("dark", true);
    tab.expect_checked("light", true);
}

fn system_changes_sides() {
    let tab = Tab::open_on("dark");
    tab.follow_switch().click();
    tab.expect_follows(true);

    // A choice for the other side is saved, and shows only while the pointer is on it.
    tab.tile("sky").click();
    tab.expect_checked("sky", true);
    tab.leave_tiles();
    tab.expect_shown("dark");
    tab.expect_saved(&json!({ "follows": true, "light": "sky" }));

    let before = tab.saved();
    tab.set_system("light");
    tab.expect_shown("sky");
    tab.set_system("dark");
    tab.expect_shown("dark");
    assert_eq!(tab.saved(), before);
}

fn follows_no_longer() {
    let tab = Tab::open_on("light");
    tab.follow_switch().click();
    tab.tile("mint").click();
    tab.leave_tiles();
    tab.expect_shown("mint");

    tab.follow_switch().click();
    tab.expect_follows(false);
    expect(&tab.group("Theme").get_by_role(&Role::of("radio"))).to_have_count(THEMES.len());
    tab.expect_checked("mint", true);
    tab.expect_shown("mint");
    tab.expect_saved(&json!({ "theme": "mint", "follows": false }));
}

/// A theme that was only tried must not be the one of the next start.
fn key_for_the_next_start() {
    let tab = Tab::open();
    tab.tile("moon").click();
    tab.expect_shown("moon");
    poll(|| tab.next_start()).to_be("moon");

    tab.tile("ember").hover();
    tab.expect_shown("ember");
    assert_eq!(tab.next_start(), "moon");
    tab.expect_checked("moon", true);
    tab.expect_checked("ember", false);

    tab.tile("ember").click();
    poll(|| tab.next_start()).to_be("ember");
}
