//! Components as HTML, with no browser. A screen crate tests its own the same way.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU32, Ordering};

use dioxus::core::NoOpMutations;
use dioxus::prelude::*;
use kangentic_port_fixtures::load;
use kangentic_ui_kit::icon::{LAYERS, LOADER_CIRCLE, PIN, TRIANGLE_ALERT};
use kangentic_ui_kit::{Icon, IconData, redraw_everything};
use serde::{Deserialize, Serialize};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct IconProps {
    #[serde(default = "usual_size")]
    size: f64,
    #[serde(default = "usual_width")]
    stroke_width: f64,
    #[serde(default)]
    class_name: String,
    #[serde(default = "no_fill")]
    fill: String,
    #[serde(rename = "aria-label")]
    label: Option<String>,
    #[serde(flatten)]
    others: BTreeMap<String, String>,
}

/// An attribute a caller passes by itself. It lives as long as the test, because `rsx!` takes no less.
fn passed((name, value): (String, String)) -> Attribute {
    Attribute::new(name.leak(), value, None, false)
}

fn usual_size() -> f64 {
    24.0
}

fn usual_width() -> f64 {
    2.0
}

fn no_fill() -> String {
    "none".to_owned()
}

#[derive(Serialize)]
struct Parts {
    attributes: BTreeMap<String, String>,
    inside: String,
}

/// The attributes of the first element by name, and what is inside it. The recording is taken apart the
/// same way, because an attribute's place says nothing.
fn parts(html: &str) -> Option<Parts> {
    let (tag, inside) = html.split_once('>')?;
    let mut attributes = BTreeMap::new();
    let mut rest = tag.split_once(' ')?.1;
    while let Some((name, after)) = rest.split_once("=\"") {
        let (value, after) = after.split_once('"')?;
        let value = value.replace("&quot;", "\"").replace("&#34;", "\"");
        let value = value.replace("&amp;", "&").replace("&#38;", "&");
        attributes.insert(name.trim().to_owned(), value);
        rest = after;
    }
    Some(Parts {
        attributes,
        inside: inside.to_owned(),
    })
}

#[test]
fn an_icon_is_the_one_lucide_draws() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "icon") {
        let icon: IconData = match case.argument::<String>(0).as_str() {
            "Layers" => LAYERS,
            "LoaderCircle" => LOADER_CIRCLE,
            "Pin" => PIN,
            "TriangleAlert" => TRIANGLE_ALERT,
            other => panic!("no icon {other}"),
        };
        let props: IconProps = case.argument(1);
        let others: Vec<Attribute> = props.others.into_iter().map(passed).collect();
        let html = dioxus_ssr::render_element(rsx! {
            Icon {
                icon,
                size: props.size,
                stroke_width: props.stroke_width,
                class: props.class_name,
                fill: props.fill,
                label: props.label,
                attributes: others,
            }
        });
        case.assert_returns(&parts(&html).unwrap());
    }
}

static WORD: AtomicU32 = AtomicU32::new(1);

#[component]
fn Shows() -> Element {
    let made_with = use_hook(|| WORD.load(Ordering::Relaxed));
    let word = WORD.load(Ordering::Relaxed);
    rsx! { "made {made_with} shows {word}" }
}

#[test]
fn everything_is_drawn_again_with_its_state() {
    // The child's props never change, so only a redraw of everything reaches it.
    let mut page = VirtualDom::new(|| rsx! { p { Shows {} } });
    page.rebuild_in_place();
    WORD.store(2, Ordering::Relaxed);
    page.render_immediate(&mut NoOpMutations);
    assert_eq!(dioxus_ssr::render(&page), "<p>made 1 shows 1</p>");
    page.in_runtime(redraw_everything);
    page.render_immediate(&mut NoOpMutations);
    assert_eq!(dioxus_ssr::render(&page), "<p>made 1 shows 2</p>");
}
