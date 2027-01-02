//! Goes through these screens as `examples/original/walk.ts` went through the original's, and
//! compares what it draws, asks, tells and reports after every step. The focus is compared in a browser.
//!
//! `fixtures/walks.json` is what the original did. To make it again, serve the original as
//! `examples/original/main.tsx` says, open it with `?page=walks`, and save what this answers there:
//!
//! ```js
//! const { record } = await import('/crates/renderer/components/backlog/examples/original/walk.ts');
//! JSON.stringify({ cases: await record() })
//! ```

use std::any::Any;
use std::cell::Cell;
use std::collections::HashSet;
use std::fmt::Write;
use std::future::Future;
use std::rc::Rc;
use std::task::{Context, Waker};

use dioxus::core::{
    AttributeValue, DynamicNode, ElementId, NoOpMutations, TemplateAttribute, TemplateNode,
};
use dioxus::prelude::*;
use dioxus_html::input_data::keyboard_types::{Code, Key, Location, Modifiers};
use dioxus_html::{
    PlatformEventData, SerializedFocusData, SerializedFormData, SerializedHtmlEventConverter,
    SerializedKeyboardData, SerializedMouseData, set_event_converter,
};
use kangentic_core_link::Failure;
use kangentic_ui_backlog::connect::linear::LinearScreens;
use kangentic_ui_backlog::import::import_providers::SourcePickerProps;
use serde::Deserialize;
use serde_json::{Value, json};

use self::stage::{HeldCore, Stage, Walk};

use crate::drawn;
#[path = "../examples/pages/stage.rs"]
mod stage;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Step {
    Click(String),
    ClickText(String),
    DoubleClick(String),
    ContextMenu(String),
    Type(String, String),
    Key(String, String),
    Blur(String),
    Answer(String, Value),
    Refuse(String, String),
    Remove(bool),
    Submit(bool),
}

#[derive(Deserialize)]
struct Steps {
    steps: Vec<Step>,
}

#[derive(Deserialize)]
struct Seen {
    heard: Vec<Value>,
    markup: Vec<usize>,
}

#[derive(Deserialize)]
struct Recorded {
    pieces: Vec<String>,
    steps: Vec<Seen>,
}

#[derive(Deserialize)]
struct Case {
    input: (Value,),
    output: Recorded,
}

#[derive(Deserialize)]
struct Recording {
    cases: Vec<Case>,
}

/// What a step looks for.
#[derive(Clone, Copy)]
enum Wanted<'a> {
    Named {
        /// `tag` for the element's own name.
        attribute: &'a str,
        value: &'a str,
        /// How many of the same name still come before it.
        before: &'a Cell<usize>,
    },
    /// A button with this text, after that many of them.
    Button(&'a str, &'a Cell<usize>),
    /// The first field.
    Input,
}

#[derive(Clone, Copy)]
struct Found {
    /// Itself, or the nearest one around it that can listen.
    element: Option<ElementId>,
    is_disabled: bool,
    is_checkbox: bool,
    is_submit: bool,
}

/// `find` of `examples/original/walk.ts`: a test id, or `attribute=value@place`.
fn named<T>(name: &str, act: impl FnOnce(Wanted<'_>) -> T) -> T {
    let (attribute, rest) = name.split_once('=').unwrap_or(("data-testid", name));
    let (value, place) = rest.split_once('@').unwrap_or((rest, "0"));
    let before = Cell::new(place.parse().expect("a place"));
    act(Wanted::Named {
        attribute,
        value,
        before: &before,
    })
}

struct Page {
    dom: VirtualDom,
    core: HeldCore,
}

/// The list of teams is in the crate of a task's window, which has a recording of it.
fn linear_teams(props: SourcePickerProps) -> Element {
    rsx! {
        div { "data-testid": "linear-team-picker",
            button { "data-testid": "linear-back", onclick: move |_| props.onback.call(()) }
        }
    }
}

impl Page {
    fn new(walk: Walk) -> Self {
        set_event_converter(Box::new(SerializedHtmlEventConverter));
        let core = HeldCore::default();
        let linear = LinearScreens {
            setup_dialog: |_| rsx! { div { "data-testid": "linear-setup-dialog" } },
            team_picker: linear_teams,
        };
        let mut dom = VirtualDom::new(Stage)
            .with_root_context(core.clone())
            .with_root_context(linear);
        dom.rebuild_in_place();
        let mut page = Self { dom, core };
        page.show(Some(walk));
        page
    }

    fn show(&mut self, walk: Option<Walk>) {
        self.dom
            .in_scope(ScopeId::ROOT, || stage::show(&self.core, walk));
        self.settle();
    }

    fn settle(&mut self) {
        let mut context = Context::from_waker(Waker::noop());
        while std::pin::pin!(self.dom.wait_for_work())
            .poll(&mut context)
            .is_ready()
        {
            self.dom.render_immediate(&mut NoOpMutations);
        }
    }

    /// Sends it to the element. Nothing happens where there is none, which the next look shows.
    fn send<Data: 'static>(&self, name: &str, data: Data, bubbles: bool, wanted: Wanted<'_>) {
        let Some(found) = find(&self.dom, self.dom.base_scope().root_node(), wanted) else {
            return;
        };
        // A browser clicks no disabled button.
        if name == "click" && found.is_disabled {
            return;
        }
        // And it tells of a click on a checkbox that it changed.
        if name == "click" && found.is_checkbox {
            let changed = SerializedFormData::new("true".to_owned(), Vec::new());
            self.tell("change", changed, true, found);
        }
        self.tell(name, data, bubbles, found);
        // Its button sends a form.
        if name == "click" && found.is_submit {
            self.submit();
        }
    }

    fn submit(&self) {
        let form = SerializedFormData::new(String::new(), Vec::new());
        named("tag=form", |wanted| self.send("submit", form, true, wanted));
    }

    fn tell<Data: 'static>(&self, name: &str, data: Data, bubbles: bool, found: Found) {
        let data = Rc::new(PlatformEventData::new(Box::new(data))) as Rc<dyn Any>;
        let event = Event::new(data, bubbles);
        let element = found.element.expect("something that listens");
        self.dom.runtime().handle_event(name, event, element);
    }

    fn act(&mut self, step: Step) {
        match step {
            // The walk is from 0.74.0, where any click on the picture's backdrop closes it. Since then it takes a press
            // and a release on the backdrop itself, which only a browser has. So its X closes it here.
            Step::Click(name) if name == PICTURE => named(PICTURE_CLOSE, |wanted| {
                self.send("click", SerializedMouseData::default(), true, wanted);
            }),
            Step::Click(name) => named(&name, |wanted| {
                self.send("click", SerializedMouseData::default(), true, wanted);
            }),
            Step::DoubleClick(name) => named(&name, |wanted| {
                self.send("doubleclick", SerializedMouseData::default(), true, wanted);
            }),
            Step::ContextMenu(name) => named(&name, |wanted| {
                self.send("contextmenu", SerializedMouseData::default(), true, wanted);
            }),
            Step::ClickText(text) => {
                let (text, place) = text.split_once('@').unwrap_or((&text, "0"));
                let before = Cell::new(place.parse().expect("a place"));
                let wanted = Wanted::Button(text, &before);
                self.send("click", SerializedMouseData::default(), true, wanted);
            }
            Step::Type(name, text) => {
                let data = SerializedFormData::new(text, Vec::new());
                named(&name, |wanted| self.send("input", data, true, wanted));
            }
            Step::Key(name, key) => {
                let key = key.parse::<Key>().expect("a key");
                let data = SerializedKeyboardData::new(
                    key,
                    Code::Unidentified,
                    Location::Standard,
                    false,
                    Modifiers::empty(),
                    false,
                );
                named(&name, |wanted| self.send("keydown", data, true, wanted));
            }
            Step::Blur(name) => {
                let data = SerializedFocusData::default();
                named(&name, |wanted| self.send("focusout", data, true, wanted));
            }
            Step::Answer(channel, value) => self.core.answer(&channel, Ok(value)),
            Step::Refuse(channel, message) => {
                self.core
                    .answer(&channel, Err(Failure::new("Error", message)));
            }
            Step::Submit(is_sent) => {
                assert!(is_sent, "there is no other way");
                self.submit();
            }
            Step::Remove(is_gone) => {
                assert!(is_gone, "there is no other way");
                self.show(None);
            }
        }
        self.settle();
    }

    /// What stands on the stage, then the popovers, then the dialogs.
    fn markup(&self) -> Vec<String> {
        let mut markup = dioxus_ssr::render(&self.dom);
        // On a layer that is still fading in, which ends by the clock and not by a step.
        for fade in [
            "overlay-backdrop-in",
            "overlay-content-in",
            "overlay-popover-in",
        ] {
            markup = markup.replace(fade, "");
        }
        let mut pieces = drawn::drawn(&markup);
        pieces.remove(0);
        pieces.pop();
        drawn::by_layer(pieces)
    }
}

fn find(dom: &VirtualDom, node: &VNode, wanted: Wanted<'_>) -> Option<Found> {
    let mut roots = node.template.roots.iter();
    roots.find_map(|root| find_in_template(dom, node, root, wanted))
}

/// All the text in it.
fn text_of(dom: &VirtualDom, node: &VNode, template: &TemplateNode) -> String {
    let all = |node: &VNode| -> String {
        let roots = node.template.roots.iter();
        roots.map(|root| text_of(dom, node, root)).collect()
    };
    match template {
        TemplateNode::Text { text } => (*text).to_owned(),
        TemplateNode::Dynamic { id } => match &node.dynamic_nodes[*id] {
            DynamicNode::Component(component) => {
                let scope = component.mounted_scope(*id, node, dom);
                scope.map_or_else(String::new, |scope| all(scope.root_node()))
            }
            DynamicNode::Fragment(nodes) => nodes.iter().map(all).collect(),
            DynamicNode::Text(text) => text.value.clone(),
            DynamicNode::Placeholder(_) => String::new(),
        },
        TemplateNode::Element { children, .. } => {
            let children = children.iter();
            children.map(|child| text_of(dom, node, child)).collect()
        }
    }
}

fn find_in_template(
    dom: &VirtualDom,
    node: &VNode,
    template: &TemplateNode,
    wanted: Wanted<'_>,
) -> Option<Found> {
    match template {
        TemplateNode::Text { .. } => None,
        TemplateNode::Dynamic { id } => match &node.dynamic_nodes[*id] {
            DynamicNode::Component(component) => {
                let scope = component.mounted_scope(*id, node, dom)?;
                find(dom, scope.root_node(), wanted)
            }
            DynamicNode::Fragment(nodes) => nodes.iter().find_map(|node| find(dom, node, wanted)),
            DynamicNode::Text(_) | DynamicNode::Placeholder(_) => None,
        },
        TemplateNode::Element {
            tag,
            attrs,
            children,
            ..
        } => {
            let mut is_it = match wanted {
                Wanted::Named {
                    attribute, value, ..
                } => attribute == "tag" && *tag == value,
                Wanted::Button(text, _) => *tag == "button" && text_of(dom, node, template) == text,
                Wanted::Input => *tag == "input",
            };
            let is_named = |name: &str, given: &str| matches!(wanted, Wanted::Named { attribute, value, .. } if (attribute, value) == (name, given));
            let mut is_checkbox = false;
            let mut is_disabled = false;
            let mut is_submit = false;
            // `LEAVES` of `examples/original/walk.ts`: nobody presses what fades out.
            let mut leaves = false;
            let mut element = None;
            for attribute in *attrs {
                match attribute {
                    TemplateAttribute::Static { name, value, .. } => {
                        is_it |= is_named(name, value);
                        is_checkbox |= *name == "type" && *value == "checkbox";
                        is_submit |= *name == "type" && *value == "submit";
                        leaves |= *name == "class" && value.contains("overlay-popover-out");
                    }
                    TemplateAttribute::Dynamic { id } => {
                        element = element.or_else(|| node.mounted_dynamic_attribute(*id, dom));
                        for attribute in node.dynamic_attrs[*id].iter() {
                            match (&attribute.value, attribute.name) {
                                (AttributeValue::Bool(is_set), "disabled") => is_disabled = *is_set,
                                (AttributeValue::Text(text), name) => {
                                    is_it |= is_named(name, text);
                                    is_submit |= name == "type" && text == "submit";
                                    leaves |=
                                        name == "class" && text.contains("overlay-popover-out");
                                }
                                _ => {}
                            }
                        }
                    }
                }
            }
            if leaves {
                return None;
            }
            if let Wanted::Named { before, .. } | Wanted::Button(_, before) = wanted
                && is_it
                && before.get() > 0
            {
                before.set(before.get() - 1);
                is_it = false;
            }
            let mut inside = children.iter();
            // A click on a label is one on the field in it.
            if is_it && *tag == "label" {
                return inside.find_map(|child| find_in_template(dom, node, child, Wanted::Input));
            }
            if is_it {
                return Some(Found {
                    element,
                    is_disabled,
                    is_checkbox,
                    is_submit,
                });
            }
            let mut found = inside.find_map(|child| find_in_template(dom, node, child, wanted))?;
            found.element = found.element.or(element);
            Some(found)
        }
    }
}

const PICTURE: &str = "attachment-preview-overlay";

/// The X of a picture at full size.
const PICTURE_CLOSE: &str =
    "class=absolute top-4 right-4 p-2 text-fg-muted hover:text-fg-secondary transition-colors";

/// With one line for a picture at full size. It is drawn in another way since 0.74.0, and the tests of `ui-common`
/// compare it with that.
fn without_picture(pieces: Vec<&str>) -> Vec<&str> {
    let mut is_in_picture = false;
    let keep = pieces.into_iter().filter_map(|piece| {
        if is_in_picture {
            is_in_picture = piece != "</div";
            return None;
        }
        is_in_picture = piece.contains(PICTURE);
        Some(if is_in_picture { PICTURE } else { piece })
    });
    keep.collect()
}

/// With the name alone of each column to move to. Its row is drawn in another way since 0.74.0, and the tests of
/// `ui-common` compare it with that.
fn with_plain_targets(pieces: Vec<&str>) -> Vec<String> {
    const OLD_MARK: &str = "<div | class=w-2 h-2 rounded-full flex-shrink-0 | ";
    let mut plain = Vec::new();
    let mut is_in_target = false;
    let mut pieces = pieces.into_iter().peekable();
    while let Some(piece) = pieces.next() {
        if is_in_target {
            is_in_target = piece != "</button";
            if !piece.starts_with('<') {
                plain.push(format!("a column to move to: {piece}"));
            }
            continue;
        }
        let has_old_mark = pieces.peek().is_some_and(|next| next.starts_with(OLD_MARK));
        is_in_target = piece.starts_with("<button | ")
            && (piece.contains(" | data-swimlane-id=") || has_old_mark);
        if !is_in_target {
            plain.push(piece.to_owned());
        }
    }
    plain
}

/// Without the rows of a long list and how high they are together, and without those of the backlog's table. None
/// is in view where nothing has a height. The walks of `backlog-cells` draw the table's cells.
fn without_rows(pieces: Vec<&str>) -> Vec<&str> {
    let mut kept = Vec::new();
    // How many elements are open inside the list.
    let mut depth = None;
    let mut is_in_row = false;
    let mut pieces = pieces.into_iter().peekable();
    while let Some(piece) = pieces.next() {
        let is_row = piece.starts_with("<tr | ") && piece.contains("data-testid=backlog-task-row");
        let is_space =
            |next: &&str| next.starts_with("<td | colspan=") && next.contains(" | style=height: ");
        if is_in_row || is_row || (piece == "<tr" && pieces.peek().is_some_and(is_space)) {
            is_in_row = piece != "</tr";
            continue;
        }
        if let Some(open) = depth.as_mut() {
            if piece == "</div" {
                if *open > 0 {
                    *open -= 1;
                    continue;
                }
                depth = None;
            } else {
                *open += usize::from(piece.split(" | ").next() == Some("<div"));
                continue;
            }
        } else if piece.starts_with("<div | style=height: ")
            && piece.ends_with("position: relative")
        {
            depth = Some(0);
            kept.push("the rows");
            continue;
        }
        kept.push(piece);
    }
    kept
}

/// `rgb(1, 2, 3)` as a hex color, which is how the originals write one.
fn hex_colors(style: &str) -> String {
    let mut parts = style.split("rgb(");
    let mut plain = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        let (color, rest) = part.split_once(')').expect("a closed color");
        plain.push('#');
        for part in color.split(',') {
            let part: u8 = part.trim().parse().expect("a part of a color");
            write!(plain, "{part:02x}").expect("a text takes it");
        }
        plain.push_str(rest);
    }
    plain
}

/// `#123` as `#112233`.
fn long_hex(value: &str) -> String {
    match value.strip_prefix('#') {
        Some(digits) if digits.len() == 3 => {
            let twice = digits.chars().flat_map(|digit| [digit, digit]);
            std::iter::once('#').chain(twice).collect()
        }
        _ => value.to_owned(),
    }
}

/// `color-mix(in srgb, red 14%, transparent 86%)` without the second share, which the browser writes and nobody gave.
fn one_share(rule: &str) -> String {
    let Some((mix, share)) = rule.split_once(", transparent ") else {
        return rule.to_owned();
    };
    let rest = share.trim_start_matches(|letter: char| letter.is_ascii_digit());
    format!(
        "{mix}, transparent{}",
        rest.strip_prefix('%').unwrap_or(rest)
    )
}

/// The recording has a style as the browser writes it, and the port as it was given.
fn same_style(piece: &str) -> String {
    // The browser rounds the places in the color picker. `hex-color-picker.json` has them as they are. What a
    // screen reader hears of a drag is `ui-kit`'s to hide.
    let is_unread = piece.contains("react-colorful__") || piece.contains("id=DndLiveRegion");
    let parts = piece.split(" | ").filter_map(|part| {
        // Counted from the first drag area of the page.
        if let Some((name, _)) = part.split_once("=Dnd") {
            let (kind, _) = part.rsplit_once('-')?;
            return name.is_ascii().then(|| format!("{kind}-N"));
        }
        // `INERT` of `ui-kit`: the page has it empty, as the original does.
        if part == "inert=true" {
            return Some("inert=".to_owned());
        }
        let Some(style) = part.strip_prefix("style=") else {
            return Some(part.to_owned());
        };
        let rules = style.split(';').filter_map(|rule| rule.split_once(':'));
        let rules = rules.filter(|(_, value)| !value.trim().is_empty());
        let rules = rules.map(|(name, value)| {
            one_share(&format!("{}: {}", name.trim(), long_hex(value.trim())))
        });
        let style = hex_colors(&rules.collect::<Vec<_>>().join("; ").to_lowercase());
        (!is_unread && !style.is_empty()).then(|| format!("style={style}"))
    });
    parts.collect::<Vec<_>>().join(" | ")
}

/// The first few differences, each with its place.
fn differences(expected: &[String], found: &[String]) -> Vec<String> {
    let longest = expected.len().max(found.len());
    let differ = (0..longest).filter(|&index| expected.get(index) != found.get(index));
    let shown = differ.take(4).map(|index| {
        format!(
            "    {index}: original {:?}\n        port     {:?}",
            expected.get(index),
            found.get(index)
        )
    });
    shown.collect()
}

/// How many the recording has. A shorter one would prove less and still pass.
const WALKS: usize = 191;

#[test]
fn a_dialog_goes_the_way_the_original_goes() {
    let recording: Recording =
        serde_json::from_str(include_str!("../fixtures/walks.json")).expect("a recording");
    let mut problems = Vec::new();
    let mut names = HashSet::new();
    for Case {
        input: (walk,),
        output,
    } in recording.cases
    {
        let Steps { steps } = Steps::deserialize(&walk).expect("steps");
        let walk = Walk::deserialize(&walk).expect("a walk");
        let name = walk.name.clone();
        assert_eq!(
            output.steps.len(),
            steps.len() + 1,
            "{name}: one look before the first step"
        );
        let mut page = Page::new(walk);
        let mut steps = steps.into_iter();
        for (index, expected) in output.steps.iter().enumerate() {
            let mut action = "at first".to_owned();
            if index > 0 {
                let step = steps.next().expect("as many steps");
                action = format!("{step:?}");
                page.act(step);
            }
            let heard = page.core.heard();
            if heard != expected.heard {
                let (original, port) = (Value::from(expected.heard.clone()), Value::from(heard));
                problems.push(format!(
                    "{name} {index} {action}\n    original {original}\n    port     {port}"
                ));
            }
            let markup: Vec<_> = expected
                .markup
                .iter()
                .map(|&place| output.pieces[place].as_str())
                .collect();
            let found = page.markup();
            let same = |pieces: Vec<&str>| -> Vec<String> {
                let pieces = with_plain_targets(without_picture(without_rows(pieces)));
                pieces.iter().map(|piece| same_style(piece)).collect()
            };
            let (markup, found) = (
                same(markup),
                same(found.iter().map(String::as_str).collect()),
            );
            let differ = differences(&markup, &found);
            if !differ.is_empty() {
                problems.push(format!("{name} {index} {action}\n{}", differ.join("\n")));
            }
        }
        assert!(names.insert(name), "two walks have one name");
    }
    assert_eq!(names.len(), WALKS, "as many walks as were recorded");
    assert!(
        problems.is_empty(),
        "{} steps differ:\n{}",
        problems.len(),
        problems.join("\n")
    );
}

/// The four cases of `tests/ui/import-connect-dialog.spec.ts` that seed an answer the types of the original do not
/// have: `api-key` for Linear's `api_key`, and a GitLab sign-in with no `site`. Escape needs a browser, and does what
/// Back does in the walk "Escape goes back".
#[test]
fn a_pick_opens_the_step_that_its_sign_in_allows() {
    let click = |name: &str| Step::Click(name.to_owned());
    let answer = |channel: &str, value: Value| Step::Answer(channel.to_owned(), value);
    let picker = || {
        let walk = json!({ "name": "import-popover: a pick", "draw": "import-popover" });
        let mut page = Page::new(Walk::deserialize(walk).expect("a walk"));
        page.act(click("import-sources-btn"));
        page.act(answer("backlog:importSourcesList", json!([])));
        page.act(click("add-import-source-btn"));
        page
    };
    let shows = |page: &Page, expected: &[&str]| {
        let markup = dioxus_ssr::render(&page.dom);
        for part in [
            "gitlab-connect-dialog",
            "linear-setup-dialog",
            "linear-team-picker",
            "import-source-form",
            "import-source-url-input",
            "import-provider-linear",
        ] {
            let is_there = markup.contains(&format!("data-testid=\"{part}\""));
            assert_eq!(is_there, expected.contains(&part), "{part} in {markup}");
        }
    };
    let gitlab = "boards:gitlab:authStatus";
    let not_connected = json!({ "connected": false, "signInAvailable": true });
    let on_gitlab_com = json!({ "connected": true, "signInAvailable": true, "account": "dana" });
    let linear =
        json!({ "connected": true, "kind": "api_key", "userName": "Dev", "signInAvailable": true });
    let server = json!({ "ok": true, "site": "https://gitlab.com", "isGitLabCom": true, "signInAvailable": true });

    // "GitLab with no sign-in saved opens Connect on pick, and a later pick opens no dialog"
    let mut page = picker();
    page.act(click("import-provider-gitlab"));
    page.act(answer(gitlab, not_connected.clone()));
    page.act(answer("boards:gitlab:detectServer", server.clone()));
    shows(&page, &["gitlab-connect-dialog", "import-provider-linear"]);
    page.act(click("gitlab-connect-cancel-btn"));
    shows(&page, &["import-provider-linear"]);
    page.act(click("import-provider-script"));
    shows(&page, &["import-source-form", "import-source-url-input"]);
    page.act(click("import-submenu-back-btn"));
    page.act(click("import-provider-linear"));
    page.act(answer("boards:linear:authStatus", linear.clone()));
    shows(&page, &["linear-team-picker"]);

    // "the Linear team picker returns to the provider list from its Back row and from Escape"
    page.act(click("linear-back"));
    shows(&page, &["import-provider-linear"]);

    // "signing in to GitLab from the pick goes on to its form"
    let mut page = picker();
    page.act(click("import-provider-gitlab"));
    page.act(answer(gitlab, not_connected));
    page.act(answer("boards:gitlab:detectServer", server));
    page.act(click("gitlab-connect-choice-sign-in"));
    let signed_in = json!({ "ok": true, "site": "https://gitlab.com", "account": "dana" });
    page.act(answer("boards:gitlab:signIn", signed_in));
    page.act(answer("git:prSignInsMissing", json!({})));
    shows(&page, &["import-source-form", "import-source-url-input"]);

    // "a connected answer for a provider the user left does not replace the step they picked since"
    let mut page = picker();
    page.act(click("import-provider-gitlab"));
    page.act(click("import-provider-linear"));
    page.act(answer("boards:linear:authStatus", linear));
    shows(&page, &["linear-team-picker"]);
    page.act(answer(gitlab, on_gitlab_com));
    shows(&page, &["linear-team-picker"]);
}
