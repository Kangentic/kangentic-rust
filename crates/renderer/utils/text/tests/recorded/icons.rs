//! The icons a user picks: their names, their drawings, and how the ones a board needs get loaded.

use std::rc::Rc;

use futures_util::FutureExt;
use futures_util::future::{LocalBoxFuture, ready};
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_ui_utils_board::page::Spawn;
use kangentic_ui_utils_text::icon_registry::{
    CatalogIcon, ICON_CATALOG_TEXT, IconCatalog, IconCatalogSource, IconRegistry,
    canonical_icon_name, to_display_label, to_kebab_case,
};
use kangentic_ui_utils_text::swimlane_icons::{
    COLUMN_DOT_FALLBACK_COLOR, COLUMN_ICON_STROKE_WIDTH, column_dot_size, shortcut_icon,
    swimlane_icon_name, used_icons,
};
use serde_json::{Value, json};

use crate::cases;
use crate::page::{FakeSpawn, Log};
use crate::samples::swimlane;

fn drawn(icon: &CatalogIcon) -> String {
    format!("{}\n{}", icon.classes, icon.shapes)
}

/// FNV-1a, as in the recorder.
fn hash(text: &str) -> u32 {
    let step = |value: u32, byte: u8| (value ^ u32::from(byte)).wrapping_mul(0x0100_0193);
    text.bytes().fold(0x811c_9dc5, step)
}

#[test]
fn has_every_icon_of_the_picker() {
    let catalog = IconCatalog::read(ICON_CATALOG_TEXT);
    let line =
        |icon: &Rc<CatalogIcon>| format!("{}|{}|{}", icon.name, icon.label, hash(&drawn(icon)));
    let lines: Vec<String> = catalog.icons().iter().map(line).collect();
    for case in cases("icon-catalog") {
        case.assert_returns(&lines);
    }
}

#[test]
fn names_icons() {
    for case in cases("icon-names") {
        let name: String = case.argument(0);
        case.assert_returns(&json!({
            "kebab": to_kebab_case(&name),
            "label": to_display_label(&name),
            "canonical": canonical_icon_name(&name),
        }));
    }
}

struct WholeCatalog(Log);

impl IconCatalogSource for WholeCatalog {
    fn load(&self) -> LocalBoxFuture<'static, Result<String, CaughtError>> {
        self.0.add("load");
        ready(Ok(ICON_CATALOG_TEXT.to_owned())).boxed_local()
    }
}

fn said_of(names: &[Option<String>], icons: &IconRegistry) -> Vec<Value> {
    let say = |name: &Option<String>| {
        let lane_icon = |role: Value| {
            let lane = swimlane(&json!({ "icon": name, "role": role }));
            swimlane_icon_name(&lane, icons).map(str::to_owned)
        };
        let name = name.as_deref();
        json!({
            "icon": icons.resolve(name).map(|icon| drawn(&icon)),
            "pending": icons.is_pending(name),
            "shortcut": shortcut_icon(name, icons).map(|icon| drawn(&icon)),
            "lanes": [lane_icon(Value::Null), lane_icon(json!("todo")), lane_icon(json!("done"))],
        })
    };
    names.iter().map(say).collect()
}

#[test]
fn loads_the_catalog_once_for_all_who_need_it() {
    for case in cases("icon-registry") {
        let names: Vec<Option<String>> = case.argument(0);
        let (loads, heard) = (Log::default(), Log::default());
        let spawn = Rc::new(FakeSpawn::default());
        let source = Rc::new(WholeCatalog(loads.clone()));
        let icons = IconRegistry::new(source, Rc::clone(&spawn) as Rc<dyn Spawn>);
        let (listener, version_of) = (heard.clone(), Rc::downgrade(&icons));
        let _one = icons.subscribe(move || {
            listener.add(format!("one {}", version_of.upgrade().unwrap().version()));
        });
        let listener = heard.clone();
        drop(icons.subscribe(move || listener.add("two")));
        let before = said_of(&names, &icons);
        let waits_for =
            |name: &Option<String>| icons.ensure([Some("zap"), None, name.as_deref()]).is_some();
        let waits: Vec<bool> = names.iter().map(waits_for).collect();
        let is_loaded = icons.loaded_catalog().is_some();
        // Nobody waits for the load any more, and it ends all the same.
        spawn.run();
        let waits_after = |name: &Option<String>| icons.ensure([name.as_deref()]).is_some();
        case.assert_returns(&json!({
            "before": before,
            "waits": waits,
            "isLoaded": is_loaded,
            "heard": heard.take(),
            "after": said_of(&names, &icons),
            "isLoadedAfter": icons.loaded_catalog().is_some(),
            "waitsAfter": names.iter().map(waits_after).collect::<Vec<_>>(),
        }));
        assert_eq!(loads.take(), ["load"]);
    }
}

#[test]
fn marks_the_icons_other_columns_have() {
    for case in cases("used-icons") {
        let lanes: Vec<Value> = case.argument(0);
        let lanes: Vec<_> = lanes.iter().map(swimlane).collect();
        let exclude: Option<String> = case.argument(1);
        case.assert_returns(&used_icons(&lanes, exclude.as_deref()));
    }
}

#[test]
fn draws_a_column_without_an_icon() {
    for case in cases("column-dot-size") {
        case.assert_returns(&column_dot_size(case.argument(0)));
    }
    for case in cases("column-glyph") {
        case.assert_returns(&json!({
            "strokeWidth": COLUMN_ICON_STROKE_WIDTH,
            "fallbackColor": COLUMN_DOT_FALLBACK_COLOR,
        }));
    }
}
