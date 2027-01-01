//! Plays recorded scenarios on the viewer in a stand-in browser. `fixtures/record/page.ts` is the same
//! stand-in for the original, and both have to place an element, focus it and time a frame the same way.

use std::cell::{Cell, RefCell, RefMut};
use std::collections::{BTreeMap, HashSet, VecDeque};
use std::rc::Rc;

use kangentic_port_fixtures::load;
use kangentic_shared_content::artifacts::designer_sign::{
    DESIGNER_FADE_OUT_MS, designer_breath_start,
};
use kangentic_shared_content::artifacts::view_zoom::WheelTurn;
use kangentic_shared_content::keybindings::combo_match::ComboKeyState;
use serde_json::{Value, json};

use super::*;
use crate::loose::tests::loose;

const ORIGIN: &str = "http://127.0.0.1:7000/";
const FRAME_MS: f64 = 16.0;
const HEADER_HEIGHT: f64 = 36.0;

type Node = usize;
const ROOT: Node = 0;
const BODY: Node = 1;
const CANVAS: Node = 2;
const PDF: Node = 3;
const LAYER: Node = 4;
const DESIGNER_DOTS: Node = 5;
/// In no place, because the original has none. So nothing that is recorded from it can see this one.
const DESIGNER_EDGE: Node = 6;
/// How many pixels a letter of a title is wide.
const LETTER_WIDTH: f64 = 8.0;
/// `performance.timeOrigin`.
const TIME_ORIGIN: f64 = 1_798_000_001_234.5;

#[derive(Default)]
struct Element {
    tag: String,
    /// Set for a text, which has no tag.
    text: Option<String>,
    parent: Option<Node>,
    nodes: Vec<Node>,
    attributes: BTreeMap<String, String>,
    styles: BTreeMap<String, String>,
}

enum Frame {
    Glide,
    /// Called after this many more frames.
    Paint(u32, Box<dyn FnOnce()>),
}

struct Browser {
    query: BTreeMap<String, String>,
    reduced_motion: bool,
    can_move: bool,
    elements: Vec<Element>,
    width: f64,
    height: f64,
    active: Node,
    focus_visible: bool,
    now: f64,
    timers: Vec<(Timer, f64)>,
    frames: Vec<Frame>,
    fetches: Vec<(String, Fetch)>,
    pictures: VecDeque<u32>,
    buttons: HashSet<Node>,
    frames_to_load: HashSet<Node>,
    /// Focus events, which the viewer hears once it is done with what it was at.
    held: VecDeque<(Node, ButtonEvent)>,
}

type Log = Rc<RefCell<Vec<Value>>>;

#[derive(Clone)]
struct FakePage {
    browser: Rc<RefCell<Browser>>,
    log: Log,
}

impl Browser {
    fn up(&self, node: Node) -> impl Iterator<Item = Node> {
        std::iter::successors(Some(node), |node| self.elements[*node].parent)
    }

    fn contains(&self, ancestor: Node, node: Node) -> bool {
        self.up(node).any(|up| up == ancestor)
    }

    fn attribute(&self, node: Node, name: &str) -> Option<&str> {
        self.elements[node].attributes.get(name).map(String::as_str)
    }

    fn class(&self, node: Node) -> &str {
        self.attribute(node, "class").unwrap_or_default()
    }

    fn has_class(&self, node: Node, class: &str) -> bool {
        self.class(node).split(' ').any(|name| name == class)
    }

    fn closest(&self, node: Node, class: &str) -> Option<Node> {
        self.up(node).find(|up| self.has_class(*up, class))
    }

    fn children(&self, node: Node) -> Vec<Node> {
        let nodes = self.elements[node].nodes.iter().copied();
        nodes
            .filter(|node| self.elements[*node].text.is_none())
            .collect()
    }

    /// An element and everything in it, in document order.
    fn all(&self, node: Node) -> Vec<Node> {
        let children = self.children(node);
        let inside = children.into_iter().flat_map(|child| self.all(child));
        std::iter::once(node).chain(inside).collect()
    }

    fn detach(&mut self, node: Node) {
        let Some(parent) = self.elements[node].parent else {
            return;
        };
        if self.contains(node, self.active) {
            let last = std::mem::replace(&mut self.active, BODY);
            self.tell(last, ButtonEvent::Blur);
        }
        self.elements[parent].nodes.retain(|other| *other != node);
        self.elements[node].parent = None;
    }

    fn append(&mut self, parent: Node, node: Node) {
        self.detach(node);
        self.elements[node].parent = Some(parent);
        self.elements[parent].nodes.push(node);
    }

    fn focus(&mut self, node: Node) {
        let is_hidden = |up: Node| self.attribute(up, "data-hidden") == Some("true");
        if node == self.active || !self.contains(ROOT, node) || self.up(node).any(is_hidden) {
            return;
        }
        let last = std::mem::replace(&mut self.active, node);
        self.tell(last, ButtonEvent::Blur);
        self.tell(node, ButtonEvent::Focus);
    }

    fn tell(&mut self, node: Node, event: ButtonEvent) {
        if self.buttons.contains(&node) {
            self.held.push_back((node, event));
        }
    }

    fn style_size(&self, node: Node, name: &str) -> f64 {
        let style = self.elements[node].styles.get(name);
        style.map_or(0.0, |style| style.trim_end_matches("px").parse().unwrap())
    }

    fn bounds(&self, node: Node) -> Bounds {
        let at = |left, top, width, height| Bounds {
            left,
            top,
            width,
            height,
        };
        if self.attribute(CANVAS, "hidden").is_some() || !self.contains(ROOT, node) {
            return Bounds::default();
        }
        if node == CANVAS {
            return at(0.0, 0.0, self.width, self.height);
        }
        let moved = self.elements[LAYER].styles.get("transform");
        let (Some(section), Some(moved)) = (self.closest(node, "board"), moved) else {
            return Bounds::default();
        };
        let numbers: Vec<f64> = moved
            .split(['(', ')', ',', ' '])
            .filter_map(|part| part.trim_end_matches("px").parse().ok())
            .collect();
        let [view_x, view_y, zoom] = numbers[..] else {
            panic!("a transform nobody writes: {moved}")
        };
        let mut inside = self.all(section).into_iter();
        let frame = inside.find(|inner| self.elements[*inner].tag == "iframe");
        let width = self.style_size(section, "width");
        let height = frame.map_or(0.0, |frame| self.style_size(frame, "height"));
        let place = |x, y, wide, high| {
            at(
                view_x + (self.style_size(section, "left") + x) * zoom,
                view_y + (self.style_size(section, "top") + y) * zoom,
                wide * zoom,
                high * zoom,
            )
        };
        let tag = &self.elements[node].tag;
        if tag == "iframe" || self.class(node) == "board-frame" {
            return place(0.0, HEADER_HEIGHT, width, height);
        }
        if tag == "button" {
            let index = match self.class(node) {
                "board-action board-fit" => 0.0,
                "board-action board-copy" => 1.0,
                _ => 2.0,
            };
            return if self.closest(node, "board-side-tab").is_some() {
                place(width + 2.0, HEADER_HEIGHT + index * 30.0, 84.0, 28.0)
            } else {
                place(width - 180.0 + index * 60.0, 4.0, 58.0, 24.0)
            };
        }
        place(0.0, 0.0, width, HEADER_HEIGHT + height)
    }

    fn html(&self, node: Node) -> String {
        let element = &self.elements[node];
        if let Some(text) = &element.text {
            return text.clone();
        }
        let attributes = element.attributes.iter();
        let attributes: String = attributes
            .map(|(name, value)| format!(" {name}=\"{value}\""))
            .collect();
        let styles: Vec<String> = element
            .styles
            .iter()
            .map(|(name, value)| format!("{name}:{value}"))
            .collect();
        let style = if styles.is_empty() {
            String::new()
        } else {
            format!(" style=\"{}\"", styles.join(";"))
        };
        let inside: String = element.nodes.iter().map(|node| self.html(*node)).collect();
        let tag = &element.tag;
        format!("<{tag}{attributes}{style}>{inside}</{tag}>")
    }

    /// What shows the most, logged after a step that changed it.
    fn glance(&self) -> String {
        let style = |node: Node, name: &str| {
            self.elements[node]
                .styles
                .get(name)
                .cloned()
                .unwrap_or_default()
        };
        let read = |node: Node, names: &[&str]| {
            let read = |name: &&str| {
                self.attribute(node, &format!("data-{name}"))
                    .unwrap_or("-")
                    .to_owned()
            };
            names.iter().map(read).collect::<Vec<_>>().join(" ")
        };
        let root = [
            "viewer-state",
            "still",
            "still-height",
            "still-width",
            "still-reason",
        ];
        [
            style(LAYER, "transform"),
            style(CANVAS, "background-position"),
            format!(
                "{}.{}",
                self.elements[self.active].tag,
                self.class(self.active)
            ),
            read(CANVAS, &["tool", "marking", "panning"]),
            read(ROOT, &root),
            format!("{} {}", self.all(LAYER).len(), self.children(BODY).len()),
        ]
        .join(" | ")
    }
}

impl FakePage {
    fn new(query: &str, reduced_motion: bool, can_move: bool) -> Self {
        let pairs = query.trim_start_matches('?').split('&');
        let query = pairs
            .filter_map(|pair| pair.split_once('='))
            .map(|(name, value)| (name.to_owned(), value.replace("%23", "#")))
            .collect();
        let page = Self {
            browser: Rc::new(RefCell::new(Browser {
                query,
                reduced_motion,
                can_move,
                elements: Vec::new(),
                width: 1000.0,
                height: 700.0,
                active: BODY,
                focus_visible: false,
                now: 0.0,
                timers: Vec::new(),
                frames: Vec::new(),
                fetches: Vec::new(),
                pictures: VecDeque::new(),
                buttons: HashSet::new(),
                frames_to_load: HashSet::new(),
                held: VecDeque::new(),
            })),
            log: Log::default(),
        };
        for (tag, parent, id) in [
            ("html", None, None),
            ("body", Some(ROOT), None),
            ("div", Some(BODY), Some("canvas")),
            ("iframe", Some(BODY), Some("document")),
            ("div", Some(CANVAS), Some("layer")),
            ("div", Some(CANVAS), Some("designer-dots")),
            ("div", None, Some("designer-edge")),
        ] {
            let node = page.create(tag);
            if let Some(parent) = parent {
                page.append(&parent, &node);
            }
            if let Some(id) = id {
                page.set_attribute(&node, "id", id);
            }
        }
        page.set_attribute(&PDF, "hidden", "");
        page.move_before(&CANVAS, &DESIGNER_DOTS, Some(&LAYER));
        page
    }

    fn browser(&self) -> RefMut<'_, Browser> {
        self.browser.borrow_mut()
    }

    fn write(&self, entry: Value) {
        self.log.borrow_mut().push(entry);
    }
}

impl Page for FakePage {
    type Node = Node;
    type Window = Option<Node>;

    fn part(&self, part: Part) -> Node {
        match part {
            Part::Root => ROOT,
            Part::Body => BODY,
            Part::Canvas => CANVAS,
            Part::Layer => LAYER,
            Part::DesignerDots => DESIGNER_DOTS,
            Part::DesignerEdge => DESIGNER_EDGE,
            Part::Document => PDF,
        }
    }

    fn create(&self, tag: &str) -> Node {
        let mut browser = self.browser();
        browser.elements.push(Element {
            tag: tag.to_owned(),
            ..Element::default()
        });
        browser.elements.len() - 1
    }

    fn create_svg(&self, tag: &str) -> Node {
        self.create(tag)
    }

    fn append(&self, parent: &Node, child: &Node) {
        self.browser().append(*parent, *child);
    }

    fn append_text(&self, parent: &Node, text: &str) {
        let node = self.create("");
        let mut browser = self.browser();
        browser.elements[node].text = Some(text.to_owned());
        browser.append(*parent, node);
    }

    fn clear(&self, node: &Node) {
        let mut browser = self.browser();
        for child in browser.elements[*node].nodes.clone() {
            browser.detach(child);
        }
    }

    fn remove(&self, node: &Node) {
        self.browser().detach(*node);
    }

    fn children(&self, node: &Node) -> Vec<Node> {
        self.browser().children(*node)
    }

    fn parent(&self, node: &Node) -> Option<Node> {
        self.browser().elements[*node].parent
    }

    fn contains(&self, ancestor: &Node, node: &Node) -> bool {
        self.browser().contains(*ancestor, *node)
    }

    fn is_connected(&self, node: &Node) -> bool {
        self.browser().contains(ROOT, *node)
    }

    fn closest(&self, node: &Node, class: &str) -> Option<Node> {
        self.browser().closest(*node, class)
    }

    fn find(&self, node: &Node, selector: &str) -> Option<Node> {
        let number = selector
            .strip_prefix(".mark-badge[data-number=\"")
            .and_then(|rest| rest.strip_suffix("\"]:not([data-pending])"))
            .expect("the one selector the viewer uses");
        let browser = self.browser();
        browser.all(*node).into_iter().find(|node| {
            browser.has_class(*node, "mark-badge")
                && browser.attribute(*node, "data-number") == Some(number)
                && browser.attribute(*node, "data-pending").is_none()
        })
    }

    fn can_move(&self) -> bool {
        self.browser().can_move
    }

    fn move_before(&self, parent: &Node, node: &Node, before: Option<&Node>) {
        let mut browser = self.browser();
        let nodes = &mut browser.elements[*parent].nodes;
        nodes.retain(|other| other != node);
        let place = before.map_or(nodes.len(), |before| {
            nodes.iter().position(|other| other == before).unwrap()
        });
        nodes.insert(place, *node);
    }

    fn attribute(&self, node: &Node, name: &str) -> Option<String> {
        self.browser().attribute(*node, name).map(str::to_owned)
    }

    fn set_attribute(&self, node: &Node, name: &str, value: &str) {
        let mut browser = self.browser();
        browser.elements[*node]
            .attributes
            .insert(name.to_owned(), value.to_owned());
    }

    fn remove_attribute(&self, node: &Node, name: &str) {
        self.browser().elements[*node].attributes.remove(name);
    }

    fn set_style(&self, node: &Node, property: &str, value: &str) {
        let styles = &mut self.browser().elements[*node].styles;
        if value.is_empty() {
            styles.remove(property);
        } else {
            styles.insert(property.to_owned(), value.to_owned());
        }
    }

    fn client_size(&self, _: &Node) -> Size {
        let browser = self.browser();
        if browser.attribute(CANVAS, "hidden").is_some() {
            Size::default()
        } else {
            Size::new(browser.width, browser.height)
        }
    }

    fn offset_size(&self, node: &Node) -> Size {
        let browser = self.browser();
        if browser.width == 0.0 {
            return Size::default();
        }
        let element = &browser.elements[*node];
        let has = |name: &str| element.attributes.contains_key(name);
        let in_side_tab = || browser.closest(*node, "board-side-tab").is_some();
        match browser.class(*node) {
            "board-actions" if in_side_tab() => Size::new(84.0, 92.0),
            "board-actions" if has("data-icons") => Size::new(92.0, 28.0),
            "board-actions" => Size::new(180.0, 28.0),
            "board-title" => {
                let text = browser.elements[element.nodes[0]].text.as_ref().unwrap();
                Size::new(text.len() as f64 * LETTER_WIDTH, 20.0)
            }
            "board-status" if has("data-icon-only") => Size::new(18.0, 18.0),
            "board-status" => Size::new(74.0, 18.0),
            "board-fidelity" => Size::new(70.0, 18.0),
            "viewer-tip" => Size::new(180.0, 24.0),
            _ => Size::default(),
        }
    }

    fn bounds(&self, node: &Node) -> Bounds {
        self.browser().bounds(*node)
    }

    fn window_size(&self) -> Size {
        let browser = self.browser();
        Size::new(browser.width, browser.height)
    }

    fn focus(&self, node: &Node) {
        self.browser().focus(*node);
    }

    fn focused(&self) -> Option<Node> {
        Some(self.browser().active)
    }

    fn is_focus_visible(&self, _: &Node) -> bool {
        self.browser().focus_visible
    }

    fn capture_pointer(&self, pointer: i32) {
        self.write(json!(["capture", pointer]));
    }

    fn watch_button(&self, button: &Node) {
        self.browser().buttons.insert(*button);
    }

    fn watch_frame(&self, frame: &Node) {
        self.browser().frames_to_load.insert(*frame);
    }

    fn is_window_of(&self, window: &Option<Node>, frame: &Node) -> bool {
        window.as_ref() == Some(frame) && self.is_connected(frame)
    }

    fn post_press(&self, frame: &Node, press: &BoardPress) {
        if self.is_connected(frame) {
            let address = self.attribute(frame, "src");
            self.write(json!(["post", address, press.message(), "*"]));
        }
    }

    fn is_frame(&self, node: &Node) -> bool {
        self.browser().elements[*node].tag == "iframe"
    }

    fn start_timer(&self, timer: Timer, milliseconds: f64) {
        self.stop_timer(timer);
        let mut browser = self.browser();
        let due = browser.now + milliseconds;
        browser.timers.push((timer, due));
    }

    fn stop_timer(&self, timer: Timer) {
        self.browser().timers.retain(|(other, _)| *other != timer);
    }

    fn request_frame(&self) {
        self.browser().frames.push(Frame::Glide);
    }

    fn cancel_frame(&self) {
        let mut browser = self.browser();
        browser
            .frames
            .retain(|frame| !matches!(frame, Frame::Glide));
    }

    fn after_paint(&self, then: Box<dyn FnOnce()>) {
        self.browser().frames.push(Frame::Paint(1, then));
    }

    fn now(&self) -> f64 {
        self.browser().now
    }

    fn wall_clock(&self) -> f64 {
        TIME_ORIGIN + self.now()
    }

    fn fetch(&self, url: &str, fresh: bool, fetch: Fetch) {
        self.write(json!([
            "fetch",
            url,
            if fresh { "no-store" } else { "no-cache" }
        ]));
        self.browser().fetches.push((url.to_owned(), fetch));
    }

    fn decode(&self, _: &Node, request: u32) {
        self.browser().pictures.push_back(request);
    }

    fn query(&self, name: &str) -> Option<String> {
        self.browser().query.get(name).cloned()
    }

    fn resolve(&self, relative: &str) -> String {
        format!("{ORIGIN}{}", relative.strip_prefix("../").unwrap())
    }

    fn prefers_reduced_motion(&self) -> bool {
        self.browser().reduced_motion
    }

    fn anchor_breath(&self, node: &Node) {
        let breathes = self.attribute(node, "data-breathes").is_some();
        let start = breathes.then(|| designer_breath_start(TIME_ORIGIN));
        self.write(json!(["breath", start]));
    }

    fn supports_color(&self, text: &str) -> bool {
        text.starts_with('#') || text.starts_with("rgb(") || text == "white"
    }
}

struct Player {
    page: FakePage,
    viewer: Viewer<FakePage>,
    /// `next()` is called again after each answer, as the view does.
    pumps: bool,
    answered: Rc<Cell<bool>>,
    /// What promises brought. JavaScript reads those once the code that is running has returned.
    promised: Log,
}

impl Player {
    fn open(page: FakePage) -> Self {
        let mut player = Self {
            viewer: Viewer::new(page.clone()),
            page,
            pumps: false,
            answered: Rc::default(),
            promised: Log::default(),
        };
        player.act(Viewer::open_address);
        player
    }

    fn act<R>(&mut self, act: impl FnOnce(&mut Viewer<FakePage>) -> R) -> R {
        let result = act(&mut self.viewer);
        loop {
            let held = self.page.browser().held.pop_front();
            let Some((node, event)) = held else { break };
            self.viewer.on_button(&node, event);
        }
        loop {
            let promised = self.promised.take();
            self.page.log.borrow_mut().extend(promised);
            if !(self.pumps && self.answered.replace(false)) {
                return result;
            }
            self.pump();
        }
    }

    fn pump(&mut self) {
        let (log, answered) = (Rc::clone(&self.promised), Rc::clone(&self.answered));
        let answer = move |events: Value| {
            log.borrow_mut().push(json!(["events", events]));
            answered.set(true);
        };
        self.viewer
            .run_later(Command::Next, &Loose::Missing, Box::new(answer));
    }

    fn call(&mut self, step: &Value) {
        let name = step["command"].as_str().unwrap();
        let command = Command::ALL
            .into_iter()
            .find(|command| command.name() == name)
            .unwrap();
        let argument = |index: usize| step["with"].get(index).map(loose).unwrap_or_default();
        let (first, second) = (argument(0), argument(1));
        if command.answers_later() {
            let log = Rc::clone(&self.promised);
            let entry = move |value: Value| {
                log.borrow_mut()
                    .push(json!(["answer", command.name(), value]));
            };
            self.act(|viewer| viewer.run_later(command, &first, Box::new(entry)));
        } else {
            self.act(|viewer| {
                let reply = viewer.run(command, &first, &second);
                viewer.page().write(json!(["answer", name, reply]));
            });
        }
    }

    fn advance(&mut self, wait: f64) {
        let end = self.page.now() + wait;
        loop {
            let (timer, frame_at) = {
                let browser = self.page.browser();
                let mut timer: Option<(Timer, f64)> = None;
                for next in &browser.timers {
                    if timer.is_none_or(|(_, due)| next.1 < due) {
                        timer = Some(*next);
                    }
                }
                let frame_at = if browser.frames.is_empty() {
                    f64::INFINITY
                } else {
                    ((browser.now / FRAME_MS).floor() + 1.0) * FRAME_MS
                };
                (timer, frame_at)
            };
            let next = timer.map_or(f64::INFINITY, |(_, due)| due).min(frame_at);
            if next > end {
                break;
            }
            let now = self.page.now().max(next);
            self.page.browser().now = now;
            if let Some((timer, _)) = timer.filter(|(_, due)| *due <= frame_at) {
                self.page.stop_timer(timer);
                self.act(|viewer| viewer.on_timer(timer));
                continue;
            }
            let frames = std::mem::take(&mut self.page.browser().frames);
            for frame in frames {
                match frame {
                    Frame::Glide => self.act(|viewer| viewer.on_frame(now)),
                    Frame::Paint(0, then) => self.act(|_| then()),
                    Frame::Paint(more, then) => {
                        self.page
                            .browser()
                            .frames
                            .push(Frame::Paint(more - 1, then));
                    }
                }
            }
        }
        self.page.browser().now = end;
    }

    fn target(&self, step: &Value) -> Option<Node> {
        let on = step.get("on").and_then(Value::as_str).unwrap_or("canvas");
        let browser = self.page.browser();
        match on {
            "canvas" => return Some(CANVAS),
            "active" => return Some(browser.active),
            _ => {}
        }
        let is_named = |node: &Node| match on {
            "iframe" => browser.elements[*node].tag == "iframe" && *node != PDF,
            class => browser.class(*node) == class,
        };
        let nodes: Vec<Node> = browser.all(BODY).into_iter().filter(is_named).collect();
        let nth = step.get("nth").and_then(Value::as_u64).unwrap_or(0) as usize;
        (!nodes.is_empty()).then(|| nodes[nth % nodes.len()])
    }

    fn event(&mut self, step: &Value) {
        let Some(target) = self.target(step) else {
            return;
        };
        let name = step["type"].as_str().unwrap();
        let number = |key: &str| step.get(key).and_then(Value::as_f64).unwrap_or(0.0);
        let held = |key: &str| step.get(key).and_then(Value::as_bool).unwrap_or(false);
        let key = step.get("key").and_then(Value::as_str).unwrap_or_default();
        let (x, y) = (number("clientX"), number("clientY"));
        let pointer = PointerEvent {
            target,
            pointer: number("pointerId") as i32,
            button: number("button") as i16,
            x,
            y,
        };
        let is_escape = key == "Escape";
        let keys = KeyEvent {
            keys: ComboKeyState {
                key: key.to_owned(),
                code: step
                    .get("code")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned(),
                ctrl_key: held("ctrlKey"),
                meta_key: held("metaKey"),
                alt_key: held("altKey"),
                shift_key: held("shiftKey"),
            },
            repeat: held("repeat"),
            on_button: self.page.browser().elements[target].tag == "button",
        };
        let button = {
            let browser = self.page.browser();
            let on = browser.up(target).find(|up| browser.buttons.contains(up));
            let event = match name {
                "click" => Some(ButtonEvent::Click),
                "pointerenter" => Some(ButtonEvent::PointerEnter),
                "pointerleave" => Some(ButtonEvent::PointerLeave),
                "pointerdown" => Some(ButtonEvent::PointerDown),
                "keydown" => Some(ButtonEvent::KeyDown { is_escape }),
                _ => None,
            };
            on.zip(event)
        };
        let on_canvas = self.page.contains(&CANVAS, &target);
        self.act(|viewer| {
            let mut verdict = Verdict::PASS;
            let mut hear = |next: &mut dyn FnMut(&mut Viewer<FakePage>) -> Verdict,
                            viewer: &mut _| {
                if !verdict.stop {
                    let next = next(viewer);
                    verdict.prevent |= next.prevent;
                    verdict.stop = next.stop;
                }
            };
            if matches!(name, "pointerdown" | "keydown") {
                hear(
                    &mut |viewer| viewer.on_any_press(name == "keydown" && is_escape),
                    viewer,
                );
            }
            if let Some((node, event)) = button {
                hear(&mut |viewer| viewer.on_button(&node, event), viewer);
            }
            let mut listener = |viewer: &mut Viewer<FakePage>| {
                match name {
                    "keydown" => return viewer.on_key_down(&keys),
                    "keyup" => viewer.on_key_up(key),
                    "mouseup" => return viewer.on_mouse_up(pointer.button),
                    _ if !on_canvas => {}
                    "contextmenu" => return viewer.on_context_menu(Some(&target), x, y),
                    "pointerdown" => return viewer.on_pointer_down(&pointer),
                    "pointermove" => viewer.on_pointer_move(&pointer),
                    "pointerup" => viewer.on_pointer_up(&pointer),
                    "pointercancel" => viewer.on_pointer_cancel(&pointer),
                    "click" => viewer.on_click(number("detail") as i32),
                    "dblclick" => viewer.on_double_click(&target, x, y),
                    "wheel" => {
                        return viewer.on_wheel(&WheelEvent {
                            turn: WheelTurn {
                                delta_mode: number("deltaMode") as u32,
                                delta_x: number("deltaX"),
                                delta_y: number("deltaY"),
                                shift_key: held("shiftKey"),
                            },
                            zooms: held("ctrlKey") || held("metaKey"),
                            x,
                            y,
                        });
                    }
                    _ => {}
                }
                Verdict::PASS
            };
            hear(&mut listener, viewer);
            if verdict.prevent {
                viewer.page().write(json!(["prevented", name]));
            }
        });
    }

    fn take(&mut self, step: &Value) {
        let number = |key: &str| step[key].as_f64().unwrap();
        match step["do"].as_str().unwrap() {
            "call" => self.call(step),
            "pump" => {
                self.pumps = true;
                self.pump();
                self.act(|_| ());
            }
            "advance" => self.advance(number("wait")),
            "resize" => {
                {
                    let mut browser = self.page.browser();
                    browser.width = number("width");
                    browser.height = number("height");
                }
                self.act(Viewer::on_resized);
            }
            "answer" => {
                let url = step["url"].as_str().unwrap();
                let fetch = {
                    let mut browser = self.page.browser();
                    let index = browser
                        .fetches
                        .iter()
                        .position(|(asked, _)| asked.contains(url));
                    index.map(|index| browser.fetches.remove(index).1)
                };
                let fetched = step["status"].as_u64().map(|status| Fetched {
                    status: status as u16,
                    text: step["text"].as_str().unwrap().to_owned(),
                });
                if let Some(fetch) = fetch {
                    self.act(|viewer| viewer.on_fetched(fetch, fetched));
                }
            }
            "load" => {
                let frame = self.target(step);
                let first = |frame: &Node| self.page.browser().frames_to_load.remove(frame);
                if let Some(frame) = frame.filter(first) {
                    self.act(|viewer| viewer.on_frame_loaded(&frame));
                }
            }
            "message" => {
                let from = step["from"].as_u64();
                let from = from.and_then(|nth| self.target(&json!({ "on": "iframe", "nth": nth })));
                let mut data = loose(&step["data"]);
                if let Loose::Record(entries) = &mut data {
                    // A key that is there without a value, as the browser's `posted` reads it.
                    let without = entries.iter_mut().filter(|(_, value)| value.is_missing());
                    without.for_each(|(_, value)| *value = Loose::UNREADABLE);
                }
                let message = Message { source: from, data };
                self.act(|viewer| viewer.on_message(&message));
            }
            "focus" => {
                self.page.browser().focus_visible = step["visible"] == json!(true);
                if let Some(target) = self.target(step) {
                    self.act(|viewer| viewer.page().focus(&target));
                }
                self.page.browser().focus_visible = false;
            }
            "picture" => {
                let request = self.page.browser().pictures.pop_front();
                if let Some(request) = request.filter(|_| step["ok"] == json!(true)) {
                    self.act(|viewer| viewer.on_picture(request));
                }
            }
            "blurWindow" => self.act(Viewer::on_window_blur),
            "event" => self.event(step),
            "page" => {
                let html = self.page.browser().html(ROOT);
                self.page.write(json!(["page", html]));
            }
            other => panic!("no such step: {other}"),
        }
    }
}

/// Plays a scenario and returns all that can be seen of it from outside.
pub fn play(scenario: &Value) -> Vec<Value> {
    let is_set = |key: &str| scenario.get(key) == Some(&json!(true));
    let query = scenario["query"].as_str().unwrap();
    let page = FakePage::new(query, is_set("reducedMotion"), !is_set("cannotMove"));
    let mut player = Player::open(page);
    let mut last = String::new();
    for (index, step) in scenario["steps"].as_array().unwrap().iter().enumerate() {
        player.page.write(json!(index));
        player.take(step);
        let shown = player.page.browser().glance();
        if shown != last {
            player.page.write(json!(shown));
        }
        last = shown;
    }
    player.page.log.take()
}

/// The original has no edge in this page, so no recording shows what it does.
#[test]
fn the_edge_does_what_the_dots_do_while_the_app_asks_for_it() {
    fn call(player: &mut Player, name: &str, with: &Value) -> Vec<Value> {
        player.page.log.take();
        player.call(&json!({ "command": name, "with": with }));
        player.page.log.take()
    }
    fn marks(player: &Player, node: Node) -> Vec<String> {
        let attributes = player.page.browser().elements[node].attributes.clone();
        attributes
            .into_keys()
            .filter(|name| name != "id" && name != "class")
            .collect()
    }
    let answered = |drawn: bool| json!(["answer", "setDesignerEdge", drawn]);
    let breath = json!(["breath", designer_breath_start(TIME_ORIGIN)]);
    let player = &mut Player::open(FakePage::new("?", false, true));
    let none: [&str; 0] = [];

    // Nobody works, so there is nothing to wait for.
    let said = call(player, "setDesignerEdge", &json!([true]));
    assert_eq!(said.last(), Some(&answered(true)));
    assert_eq!(marks(player, DESIGNER_EDGE), none);

    // Both start, and breathe from one moment on.
    let said = call(player, "setDesignerWorking", &json!([true, false]));
    assert_eq!(said[..2], [breath.clone(), breath.clone()]);
    let at_work = ["data-at-once", "data-breathes", "data-working"];
    assert_eq!(marks(player, DESIGNER_DOTS), at_work);
    assert_eq!(marks(player, DESIGNER_EDGE), at_work);

    // It is away, and the app hears so only after that was painted.
    assert!(call(player, "setDesignerEdge", &json!([false])).is_empty());
    assert!(marks(player, DESIGNER_EDGE).contains(&"hidden".to_owned()));
    player.advance(FRAME_MS * 3.0);
    assert_eq!(player.page.log.take(), [answered(false)]);

    // It comes back into a fade, as the dots are then, and its breath ends with theirs.
    call(player, "setDesignerWorking", &json!([false, false]));
    let said = call(player, "setDesignerEdge", &json!([true]));
    assert_eq!(said, [breath]);
    assert_eq!(marks(player, DESIGNER_EDGE), ["data-breathes"]);
    player.advance(f64::from(DESIGNER_FADE_OUT_MS));
    assert_eq!(marks(player, DESIGNER_DOTS), none);
    assert_eq!(marks(player, DESIGNER_EDGE), none);

    // It has no answer at once, so nobody takes one for it.
    let reply = player
        .viewer
        .run(Command::SetDesignerEdge, &Loose::Missing, &Loose::Missing);
    assert!(reply.is_none());
}

#[test]
fn does_what_the_original_does() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "viewer") {
        case.assert_returns(&play(case.raw_argument(1).unwrap()));
    }
}
