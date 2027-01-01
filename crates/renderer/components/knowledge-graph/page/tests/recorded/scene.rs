//! The map as something to draw, and its camera. The stories are played as the page plays them, on a graphics card that
//! only notes what it gets.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use kangentic_graph_view::camera::{Camera, ViewOffset};
use kangentic_graph_view::controls::{Area, Pointer, PointerKind, Wheel};
use kangentic_graph_view::draw::{Layer, Pass, Shape, Surface};
use kangentic_graph_view::math::Vector3;
use kangentic_graph_view::web::Input;
use kangentic_shared_types::{
    KnowledgeGraphEdge, KnowledgeGraphGranularity, KnowledgeGraphNode, Number,
};
use kangentic_ui_knowledge_graph::knowledge_graph_canvas::active_clustering::region_at;
use kangentic_ui_knowledge_graph::knowledge_graph_canvas::knowledge_graph_scene::{
    KnowledgeGraphScene, SceneNodeStyle, SceneOptions, ViewportInsets, apply_viewport,
    build_edge_strengths, cluster_hue, describe_viewport, fit_default_view,
};
use kangentic_ui_knowledge_graph::knowledge_graph_canvas::scene_host::{
    Modifiers, Pane, RememberedCamera, SceneHost, ViewInputs,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::load;
use crate::look::Insets;

/// To six places, a half always up, as the recording does it.
pub fn round(value: f64) -> f64 {
    (value * 1e6 + 0.5).floor() / 1e6
}

fn rounded(values: &[f64]) -> Vec<f64> {
    values.iter().copied().map(round).collect()
}

fn rounded_small(values: &[f32]) -> Vec<f64> {
    values
        .iter()
        .map(|&value| round(f64::from(value)))
        .collect()
}

type Triple = [f64; 3];

fn vector([x, y, z]: Triple) -> Vector3 {
    Vector3::new(x, y, z)
}

fn triple(vector: Vector3) -> Triple {
    [vector.x, vector.y, vector.z].map(round)
}

#[test]
fn cluster_hues() {
    for case in load("cluster-hue") {
        case.assert_returns(&round(cluster_hue(case.argument(0))));
    }
}

#[test]
fn edge_strengths() {
    for case in load("edge-strengths") {
        case.assert_returns(&rounded_small(&build_edge_strengths(
            &case.argument::<Vec<f64>>(0),
        )));
    }
}

#[test]
fn viewport() {
    for case in load("viewport") {
        let (width, height) = (case.argument(0), case.argument(1));
        let insets = case.argument::<Insets>(2).into();
        let viewport = describe_viewport(width, height, &insets);
        let mut camera = Camera::new(45.0, 1.0, 0.1, 4000.0);
        camera.set_view_offset(ViewOffset {
            full_width: 100.0,
            full_height: 100.0,
            x: 10.0,
            y: 20.0,
            width: 100.0,
            height: 100.0,
        });
        if width > 0.0 && height > 0.0 {
            assert_eq!(
                apply_viewport(&mut camera, width, height, &insets),
                viewport
            );
        }
        case.assert_returns(&json!({
            "numbers": rounded(&[
                viewport.aspect, viewport.offset_x, viewport.offset_y, viewport.safe_fraction_x, viewport.safe_fraction_y,
            ]),
            "projection": rounded(&camera.projection.0),
        }));
    }
}

#[test]
fn default_views() {
    for case in load("fit-default-view") {
        let points: Vec<Vector3> = case
            .argument::<Vec<Triple>>(0)
            .into_iter()
            .map(vector)
            .collect();
        let (width, height, insets): (f64, f64, Insets) = case.argument(1);
        let from = case.argument::<Option<Triple>>(2).map(vector);
        let framing = fit_default_view(
            &points,
            45.0,
            &describe_viewport(width, height, &insets.into()),
            from,
        );
        case.assert_returns(&framing.map(|framing| {
            json!({
                "center": triple(framing.center),
                "direction": triple(framing.direction),
                "distance": round(framing.distance),
            })
        }));
    }
}

/// What the graphics card has.
#[derive(Default)]
struct Card {
    size: (u32, u32),
    view: (u32, u32),
    /// `nodes.nodeSize` and the like.
    numbers: BTreeMap<String, Vec<f32>>,
    names: Vec<String>,
    drawn: Vec<&'static str>,
    uniforms: BTreeMap<&'static str, Value>,
    /// The view and the projection of the step's last frame.
    matrices: Option<([f32; 16], [f32; 16])>,
}

const LAYERS: [&str; 2] = ["links", "nodes"];

struct Noted(Rc<RefCell<Card>>);

impl Noted {
    fn new(layers: &[Layer<'_>], card: &Rc<RefCell<Card>>) -> Self {
        let mut noted = Card {
            size: card.borrow().size,
            view: card.borrow().view,
            ..Card::default()
        };
        // The recording has the nodes first.
        for (at, layer) in layers.iter().enumerate().rev() {
            assert_eq!(layer.shape == Shape::Points, LAYERS[at] == "nodes");
            for attribute in &layer.attributes {
                let name = format!("{}.{}", LAYERS[at], attribute.name);
                noted.names.push(name.clone());
                noted.numbers.insert(name, attribute.data.to_vec());
            }
        }
        card.replace(noted);
        Self(Rc::clone(card))
    }
}

impl Surface for Noted {
    fn write(&mut self, layer: usize, attribute: &'static str, data: &[f32]) {
        let mut card = self.0.borrow_mut();
        let numbers = card
            .numbers
            .get_mut(&format!("{}.{attribute}", LAYERS[layer]))
            .unwrap();
        assert_eq!(numbers.len(), data.len());
        numbers.copy_from_slice(data);
    }

    fn set_size(&mut self, canvas: (u32, u32), view: (u32, u32)) {
        let mut card = self.0.borrow_mut();
        (card.size, card.view) = (canvas, view);
    }

    fn draw(&mut self, view: &[f32; 16], projection: &[f32; 16], passes: &[Pass<'_>]) {
        let mut card = self.0.borrow_mut();
        card.matrices = Some((*view, *projection));
        for pass in passes {
            card.drawn.push(["lines", "points"][pass.layer]);
            let uniforms: Map<String, Value> = pass
                .uniforms
                .iter()
                .map(|(name, value)| ((*name).to_owned(), json!(round(f64::from(*value)))))
                .collect();
            card.uniforms
                .insert(LAYERS[pass.layer], Value::Object(uniforms));
        }
    }

    fn lose_context(&self) {}
}

#[derive(Deserialize)]
struct GraphMap {
    signature: String,
    nodes: Vec<KnowledgeGraphNode>,
    edges: Vec<KnowledgeGraphEdge>,
}

#[derive(Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
struct Given {
    map: String,
    insets: Insets,
    framing: Option<Vec<usize>>,
    extent: f64,
    key: Option<String>,
    edge_color: String,
}

#[derive(Deserialize)]
struct Setting {
    width: f64,
    height: f64,
    ratio: f64,
    reduced: bool,
    maps: Vec<GraphMap>,
    numbers: bool,
}

#[derive(Deserialize)]
struct PointerInput {
    id: i32,
    kind: String,
    buttons: u16,
    x: f64,
    y: f64,
}

impl From<PointerInput> for Pointer {
    fn from(input: PointerInput) -> Self {
        Self {
            id: input.id,
            kind: if input.kind == "mouse" {
                PointerKind::Mouse
            } else {
                PointerKind::Touch
            },
            buttons: input.buttons,
            x: input.x,
            y: input.y,
        }
    }
}

#[derive(Deserialize)]
struct Style {
    color: Triple,
    scale: f64,
    alpha: f64,
    #[serde(default)]
    ring: f64,
}

impl From<Style> for SceneNodeStyle {
    fn from(style: Style) -> Self {
        Self {
            color: style.color,
            scale: style.scale,
            alpha: style.alpha,
            ring: style.ring,
        }
    }
}

#[derive(Deserialize)]
#[serde(tag = "do", rename_all = "camelCase", rename_all_fields = "camelCase")]
enum Step {
    /// The fields that are other ones now.
    Draw {
        #[serde(flatten)]
        changed: Map<String, Value>,
    },
    Frame {
        ms: f64,
        times: Option<usize>,
    },
    Resize {
        width: f64,
        height: f64,
    },
    Down {
        pointer: PointerInput,
    },
    Move {
        pointer: PointerInput,
    },
    Up {
        pointer: PointerInput,
    },
    Wheel {
        delta_y: f64,
        x: f64,
        y: f64,
    },
    Keydown {
        key: String,
        #[serde(default)]
        ctrl: bool,
        #[serde(default)]
        meta: bool,
        #[serde(default)]
        alt: bool,
    },
    Keyup {
        key: String,
    },
    Blur,
    Reset,
    Anchor {
        index: Option<usize>,
    },
    Fly {
        indices: Vec<usize>,
    },
    Styles {
        styles: Vec<Style>,
        animate: bool,
    },
    Opacity {
        opacity: f64,
    },
    Pick {
        at: [f64; 2],
    },
    Leave,
}

#[derive(Serialize)]
struct After {
    answer: Value,
    framed: usize,
    drawn: Vec<&'static str>,
    waits: bool,
    shown: Value,
    remembered: Option<Value>,
}

/// The hook of the page, and the page.
struct Page<'story> {
    setting: &'story Setting,
    raw_given: Map<String, Value>,
    card: Rc<RefCell<Card>>,
    host: Option<SceneHost>,
    /// What the effects ran with.
    seen: Option<Given>,
    memory: Option<RememberedCamera>,
    pane: Pane,
    clock: f64,
    is_held: bool,
}

const NEW_CANVAS: (u32, u32) = (300, 150);

impl Page<'_> {
    fn draw(&mut self, changed: Map<String, Value>) {
        self.raw_given.extend(changed);
        let given: Given = serde_json::from_value(Value::Object(self.raw_given.clone())).unwrap();
        let inputs = ViewInputs {
            insets: given.insets.into(),
            framing_indices: given.framing.clone(),
            world_extent: given.extent,
            camera_memory_key: given.key.clone(),
        };
        if self.host.is_none() {
            self.seen = None;
            let mut card = self.card.borrow_mut();
            (card.size, card.view) = (NEW_CANVAS, NEW_CANVAS);
        }
        let host = self
            .host
            .get_or_insert_with(|| SceneHost::new(inputs.clone()));
        host.set_inputs(inputs);
        let seen = self.seen.replace(given.clone());
        let is_other = |differs: fn(&Given, &Given) -> bool| {
            seen.as_ref().is_none_or(|seen| differs(seen, &given))
        };
        let is_other_map = is_other(|seen, given| seen.map != given.map);
        if is_other_map && let Some((_, remembered)) = host.leave() {
            self.memory = Some(remembered);
        }
        if is_other(|seen, given| seen.extent.to_bits() != given.extent.to_bits()) {
            host.follow_extent();
        }
        if is_other_map {
            let map = self
                .setting
                .maps
                .iter()
                .find(|map| map.signature == given.map);
            let map = map.unwrap();
            let options = SceneOptions {
                nodes: &map.nodes,
                edges: &map.edges,
                edge_color: &given.edge_color,
                region_of: &|node: &KnowledgeGraphNode| -> Number {
                    region_at(node, KnowledgeGraphGranularity::Balanced)
                },
            };
            let scene = KnowledgeGraphScene::new(&options, self.setting.ratio, |layers| {
                Ok(Box::new(Noted::new(layers, &self.card)))
            });
            let remembered = self.memory.as_ref();
            host.arrive(
                scene.unwrap(),
                &map.signature,
                remembered,
                self.pane,
                false,
                self.clock,
            );
        }
        if is_other(|seen, given| seen.edge_color != given.edge_color) {
            if let Some(scene) = host.scene_mut() {
                scene.set_edge_color(&given.edge_color);
            }
            host.request_render(self.clock);
        }
        if is_other(|seen, given| {
            ViewportInsets::from(seen.insets) != ViewportInsets::from(given.insets)
        }) {
            host.aim(self.pane, self.clock);
        }
    }

    fn input(&mut self, input: Input) {
        if let Some(host) = &mut self.host {
            self.is_held = host.input(input, self.clock);
        }
    }

    const fn area(&self) -> Area {
        Area {
            x: 0.0,
            y: 0.0,
            width: self.pane.width,
            height: self.pane.height,
        }
    }

    /// The answer, and how many frames were drawn.
    fn play(&mut self, step: Step) -> (Value, usize) {
        let mut framed = 0;
        let mut answer = Value::Null;
        let (pane, area) = (self.pane, self.area());
        match step {
            Step::Draw { changed } => self.draw(changed),
            Step::Frame { ms, times } => {
                for _ in 0..times.unwrap_or(1) {
                    self.clock += ms;
                    if let Some(host) = self.host.as_mut().filter(|host| host.is_running()) {
                        host.step(self.clock, |_| framed += 1);
                    }
                }
            }
            Step::Down { pointer } => self.input(Input::Down(pointer.into(), area)),
            // The page hears of these only while a pointer is down on the canvas.
            Step::Move { pointer } if self.is_held => self.input(Input::Move(pointer.into())),
            Step::Up { pointer } if self.is_held => self.input(Input::Up(pointer.into())),
            Step::Move { .. } | Step::Up { .. } => {}
            Step::Wheel { delta_y, x, y } => self.input(Input::Wheel(
                Wheel {
                    delta_y,
                    by_line: false,
                    ctrl: false,
                    x,
                    y,
                },
                area,
            )),
            Step::Leave => {
                if let Some((_, remembered)) = self.host.take().and_then(|mut host| host.leave()) {
                    self.memory = Some(remembered);
                }
            }
            step => {
                let host = self.host.as_mut().unwrap();
                let now = self.clock;
                match step {
                    Step::Resize { width, height } => {
                        self.pane.width = (width + 0.5).floor();
                        self.pane.height = (height + 0.5).floor();
                        host.resized(width, height, self.pane, now);
                    }
                    Step::Keydown {
                        key,
                        ctrl,
                        meta,
                        alt,
                    } => {
                        answer = json!(host.key_down(&key, Modifiers { ctrl, meta, alt }, now));
                    }
                    Step::Keyup { key } => host.key_up(&key),
                    Step::Blur => host.let_keys_go(),
                    Step::Reset => host.reset_view(pane, now),
                    Step::Anchor { index } => host.set_orbit_anchor(index, now),
                    Step::Fly { indices } => host.frame_nodes(&indices, pane, now),
                    Step::Styles { styles, animate } => {
                        let styles: Vec<SceneNodeStyle> =
                            styles.into_iter().map(Into::into).collect();
                        let scene = host.scene_mut().unwrap();
                        scene.set_node_styles(&styles, animate, self.setting.reduced, now);
                        host.request_render(now);
                    }
                    Step::Opacity { opacity } => {
                        host.scene_mut().unwrap().set_edge_opacity(opacity);
                        host.request_render(now);
                    }
                    Step::Pick { at: [x, y] } => answer = json!(host.scene().unwrap().pick(x, y)),
                    _ => unreachable!(),
                }
            }
        }
        (answer, framed)
    }

    fn shown(&self) -> Value {
        let Some(scene) = self.host.as_ref().and_then(SceneHost::scene) else {
            return Value::Null;
        };
        let card = self.card.borrow();
        // The recording has the camera's own numbers, so the card has to be handed those.
        if let Some(matrices) = card.matrices {
            let camera = &scene.camera;
            assert_eq!(matrices, (camera.view.to_f32(), camera.projection.to_f32()));
        }
        let mut shown = Map::new();
        shown.insert("camera".into(), json!(triple(scene.camera.position)));
        shown.insert(
            "projection".into(),
            json!(rounded(&scene.camera.projection.0)),
        );
        shown.insert("view".into(), json!(rounded(&scene.camera.view.0)));
        shown.insert("canvas".into(), json!(card.size));
        shown.insert("stretched".into(), json!(card.view));
        for layer in ["nodes", "links"] {
            if let Some(uniforms) = card.uniforms.get(layer) {
                shown.insert(layer.into(), uniforms.clone());
            }
        }
        if self.setting.numbers {
            let numbers: Map<String, Value> = card
                .names
                .iter()
                .map(|name| (name.clone(), json!(rounded_small(&card.numbers[name]))))
                .collect();
            shown.insert("numbers".into(), Value::Object(numbers));
        }
        Value::Object(shown)
    }
}

fn play(setting: &Setting, raw_given: Map<String, Value>, steps: Vec<Step>) -> Vec<After> {
    let mut page = Page {
        setting,
        raw_given,
        card: Rc::default(),
        host: None,
        seen: None,
        memory: None,
        pane: Pane {
            width: setting.width,
            height: setting.height,
            device_pixel_ratio: setting.ratio,
        },
        clock: 1000.0,
        is_held: false,
    };
    let mut last = Value::Null;
    steps
        .into_iter()
        .map(|step| {
            {
                let mut card = page.card.borrow_mut();
                card.drawn.clear();
                card.uniforms.clear();
                card.matrices = None;
            }
            let (answer, framed) = page.play(step);
            let shown = page.shown();
            let is_same = shown == last;
            last.clone_from(&shown);
            After {
                answer,
                framed,
                drawn: page.card.borrow().drawn.clone(),
                waits: page.host.as_ref().is_some_and(SceneHost::is_running),
                shown: if is_same { json!("as before") } else { shown },
                remembered: page.memory.as_ref().map(|memory| {
                    json!({
                        "key": memory.key,
                        "signature": memory.signature,
                        "position": triple(memory.position),
                        "target": triple(memory.target),
                        "viewWasDefault": memory.view_was_default,
                    })
                }),
            }
        })
        .collect()
}

fn check(recording: &str) {
    for case in load(recording) {
        let setting: Setting = case.argument(0);
        let raw: Map<String, Value> = case.argument(0);
        let given = raw["given"].as_object().unwrap().clone();
        case.assert_returns(&play(&setting, given, case.argument(1)));
    }
}

#[test]
fn what_a_scene_draws() {
    check("scene");
}

#[test]
fn where_its_camera_goes() {
    check("scene-camera");
}
