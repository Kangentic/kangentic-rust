//! The search of the panel. It looks through all tabs at once.
use super::{close_settings, header, with_project};
use crate::app::open_settings;
use crate::expect::expect;
use crate::locator::{Find, Locator, Role, pattern};
use crate::page::Page;

#[track_caller]
fn open_search() -> (Page, Locator) {
    let page = with_project();
    open_settings(&page);
    let search = page.get_by_test_id("settings-search");
    (page, search)
}

pub fn finds() {
    let (page, search) = open_search();
    let theme = page.get_by_test_id("setting-row-theme");
    let font_size = page.get_by_test_id("setting-row-terminal.fontSize");
    let nothing = page.get_by_text("No settings found");
    let tab = |name: &str| page.get_by_role(&Role::exactly("button", name));

    // No two searches in a row have the same answer, so none is taken for the one before.
    search.fill("font");
    expect(&page.get_by_text_exactly("Font size")).to_be_visible();
    expect(&page.get_by_text_exactly("Font family")).to_be_visible();
    expect(&theme).not().to_be_visible();

    search.fill("theme");
    expect(&theme).to_be_visible();
    expect(&font_size).to_have_count(0);
    // The name of the tab counts too, so both of its rows match. The tabs without a match are dimmed.
    let dimmed = || pattern("opacity-40", "");
    let theme_tab = page.get_by_role(&Role::named("button", "Theme 2"));
    expect(&theme_tab).not().to_have_class(dimmed());
    expect(&theme_tab.get_by_test_id("settings-search-count-theme")).to_have_text("2");
    expect(&tab("General")).to_have_class(dimmed());
    expect(&tab("Terminal").first()).to_have_class(dimmed());

    // The name of each theme leads to the row where it is picked.
    search.fill("peach");
    expect(&theme).to_be_visible();
    expect(&page.get_by_role(&Role::named("button", "Theme 1"))).to_be_visible();
    expect(&font_size).to_have_count(0);

    search.fill("context bar");
    for part in ["showShell", "showVersion", "showProgressBar"] {
        expect(&page.get_by_test_id(&format!("setting-row-contextBar.{part}"))).to_be_visible();
    }

    search.fill("xyznonexistent");
    expect(&nothing).to_be_visible();

    search.fill("worktree");
    expect(&page.get_by_role(&Role::named("switch", "Worktrees"))).to_be_visible();
    expect(&page.get_by_text("Auto-cleanup")).to_be_visible();

    // The one setting with this word was taken out.
    search.fill("backspace");
    expect(&nothing).to_be_visible();
    expect(&page.get_by_text("Word delete on Backspace")).to_have_count(0);
    close_settings(&page);
}

/// All that was found is on one tab, so that tab stays open.
pub fn cleared() {
    let (page, search) = open_search();
    search.fill("font");
    expect(&page.get_by_text_exactly("Font size")).to_be_visible();
    search.fill("");
    expect(&page.get_by_test_id("setting-row-terminal.shell")).to_be_visible();
    close_settings(&page);
}

pub fn escape_clears_first() {
    let (page, search) = open_search();
    search.fill("font");
    page.press("Escape");
    expect(&search).to_have_value("");
    expect(&header(&page)).to_be_visible();
    close_settings(&page);
}
