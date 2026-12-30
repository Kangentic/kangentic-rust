//! A changed setting shows at once, and is written to the file afterwards. What somebody typed or picked stays while writes land behind
//! it. 0.74.0 shows a setting only when its file was written and read again, so these play on the Rust app alone.
use kangentic_browser_page::Media;
use serde_json::{Value, json};

use crate::app::{create_project, launch_page, open_settings, run_id, settle_frames};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "Terminal font size > the last size typed shows at once, and an earlier write that lands does not bring its own back",
        earlier_write_lands,
    ),
    (
        "Terminal font size > a change from outside to a size typed earlier shows in the field",
        changed_from_outside,
    ),
    (
        "Theme > a tile picked before the follow switch is saved becomes the dark theme of the pair",
        tile_before_the_switch,
    ),
]);

/// Holds back each write of the font size until the test lets it through.
const HOLD_SIZES: &str = "() => {
  const config = window.electronAPI.config;
  const save = config.set;
  const held = [];
  window.__held = held;
  config.set = (partial) => {
    const size = partial?.terminal?.fontSize;
    if (typeof size !== 'number') return save(partial);
    return new Promise((resolve, reject) => {
      const write = { size, isReleased: false };
      write.release = () => {
        write.isReleased = true;
        return save(partial).then(resolve, reject);
      };
      held.push(write);
    });
  };
  window.__releaseAll = async () => {
    for (const write of held) if (!write.isReleased) await write.release();
    config.set = save;
  };
}";
/// The same for what is saved for a project, all at once.
const HOLD_PROJECT: &str = "() => {
  const config = window.electronAPI.config;
  const save = config.setProjectOverridesByPath.bind(config);
  let open;
  const gate = new Promise((resolve) => { open = resolve; });
  window.__openGate = () => {
    config.setProjectOverridesByPath = save;
    open();
  };
  config.setProjectOverridesByPath = async (...values) => {
    await gate;
    return save(...values);
  };
}";

/// The app with a project.
#[track_caller]
fn with_project() -> Page {
    let page = launch_page();
    create_project(&page, &format!("Settings Ahead {}", run_id()));
    page
}

#[track_caller]
fn open_tab(page: &Page, name: &str) {
    open_settings(page);
    page.get_by_role(&Role::exactly("button", name)).click();
}

/// The font size with its writes held back.
struct Sizes {
    page: Page,
    field: Locator,
}

impl Sizes {
    #[track_caller]
    fn open() -> Self {
        let page = with_project();
        open_tab(&page, "Terminal");
        page.evaluate(HOLD_SIZES);
        let field = page
            .get_by_test_id("setting-row-terminal.fontSize")
            .locator("input");
        Self { page, field }
    }

    #[track_caller]
    fn held(&self) -> Vec<i64> {
        self.page.read(
            "() => window.__held.map((write) => write.size)",
            Value::Null,
        )
    }

    /// What the page has, which is what the field and the terminals read.
    #[track_caller]
    fn shown(&self) -> Value {
        self.page.evaluate(
            "() => window.__zustandStores.config.getState().globalConfig.terminal.fontSize",
        )
    }

    #[track_caller]
    fn saved(&self) -> Value {
        self.page
            .evaluate("async () => (await window.electronAPI.config.getGlobal()).terminal.fontSize")
    }

    #[track_caller]
    fn expect_saved(&self, size: i64) {
        poll(|| self.saved()).timeout(3_000).to_be(size);
    }

    #[track_caller]
    fn release(&self, place: usize) {
        self.page
            .evaluate_with("(place) => window.__held[place].release()", place);
    }

    #[track_caller]
    fn release_all(&self) {
        self.page.evaluate("() => window.__releaseAll()");
    }

    /// Types 10 and then 16. Both writes stay held.
    #[track_caller]
    fn type_two(&self) {
        let field = &self.field;
        expect(field).to_have_value("14");
        field.click();
        field.press("ControlOrMeta+a");
        field.press_sequentially("10");
        poll(|| self.held()).to_be([10]);
        poll(|| self.shown()).to_be(10);
        field.press("Backspace");
        expect(field).to_have_value("1");
        field.press_sequentially("6");
        expect(field).to_have_value("16");
        poll(|| self.held()).to_be([10, 16]);
    }

    /// The field still works when all writes are through.
    #[track_caller]
    fn put_back(&self) {
        self.release_all();
        self.field.fill("14");
        self.field.blur();
        self.expect_saved(14);
    }
}

fn earlier_write_lands() {
    let sizes = Sizes::open();
    let field = &sizes.field;
    sizes.type_two();
    poll(|| sizes.shown()).to_be(16);
    assert_eq!(sizes.saved(), 14);

    sizes.release(0);
    sizes.expect_saved(10);
    settle_frames(&sizes.page, 2);
    assert_eq!(sizes.shown(), 16);
    expect(field).to_have_value("16");
    expect(field).to_be_focused();

    sizes.release(1);
    sizes.expect_saved(16);
    settle_frames(&sizes.page, 2);
    assert_eq!(sizes.shown(), 16);
    expect(field).to_have_value("16");
    expect(field).to_have_attribute("aria-invalid", "false");
    sizes.put_back();
}

fn changed_from_outside() {
    let sizes = Sizes::open();
    let field = &sizes.field;
    sizes.type_two();
    sizes.release(0);
    sizes.release(1);
    sizes.expect_saved(16);
    settle_frames(&sizes.page, 2);
    expect(field).to_have_value("16");

    // This size is refused, so the field has a text of its own when the change comes.
    field.press_sequentially("0");
    expect(field).to_have_value("160");
    expect(field).to_have_attribute("aria-invalid", "true");

    sizes.release_all();
    sizes.page.evaluate(
        "async () => {
          await window.__zustandStores.config.getState().updateConfig({ terminal: { fontSize: 10 } });
        }",
    );
    poll(|| sizes.shown()).timeout(3_000).to_be(10);
    expect(field).to_have_value("10");
    expect(field).to_have_attribute("aria-invalid", "false");
    expect(field).to_be_focused();
    sizes.put_back();
}

fn tile_before_the_switch() {
    let page = with_project();
    let set_system = |side: &str| {
        page.emulate_media(&Media {
            color_scheme: side.to_owned(),
            ..Media::default()
        });
    };
    let shown = || {
        page.evaluate(
            "() => {
              const theme = [...document.documentElement.classList].find((name) => name.startsWith('theme-'));
              return theme ? theme.slice('theme-'.length) : 'dark';
            }",
        )
    };
    set_system("dark");
    open_tab(&page, "Theme");
    page.get_by_test_id("theme-grid").wait_visible(3_000);
    page.evaluate(HOLD_PROJECT);
    let saved = || {
        page.evaluate(
            "async () => {
              const saved = await window.electronAPI.config.getProjectOverrides();
              return { follows: saved?.themeFollowsSystem ?? null, dark: saved?.themeDark ?? null };
            }",
        )
    };

    let follow = page.get_by_role(&Role::named("switch", "Follow system appearance"));
    let moon = page.get_by_test_id("theme-tile-moon");
    follow.click();
    expect(&follow).to_have_attribute("aria-checked", "true");
    moon.click();
    assert_eq!(saved(), json!({ "follows": false, "dark": "dark" }));

    page.evaluate("() => { window.__openGate(); }");
    poll(saved).to_be(json!({ "follows": true, "dark": "moon" }));
    // A tile shows its theme while the pointer is on it, so the pointer goes to the heading.
    page.get_by_test_id("setting-row-theme")
        .locator(":scope > div")
        .first()
        .hover();
    poll(shown).to_be("moon");
    expect(&moon).to_have_attribute("aria-checked", "true");
    // A tile that is still tried out would look the same up to here, and stay when the system goes light.
    set_system("light");
    poll(shown).to_be("light");
}
