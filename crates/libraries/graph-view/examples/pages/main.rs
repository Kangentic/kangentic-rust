//! A small scene on a canvas for the page tests, which make one, turn it and look at it: `examples/original` has the same with
//! three.js and camera-controls. It draws only when it is told to, so a test says how much time goes by.

use std::cell::RefCell;
use std::rc::Rc;

use kangentic_graph_view::camera::Camera;
use kangentic_graph_view::controls::{Area, Controls, Event};
use kangentic_graph_view::draw::{Attribute, Blending, Layer, Pass, Shape, Surface};
use kangentic_graph_view::math::{Sphere, Vector3, vectors};
use kangentic_graph_view::pick::points_near;
use kangentic_graph_view::web::{Fault, GlSurface, Input, InputListener, SizeListener, is_mac};
use kangentic_page_counters as _;
use serde::Deserialize;
use wasm_bindgen::prelude::*;
use web_sys::{Element, HtmlCanvasElement};

const LINES: usize = 0;
const NODES: usize = 1;

#[derive(Deserialize)]
struct Scene {
    points: Vec<f32>,
    tints: Vec<f32>,
    sizes: Vec<f32>,
    lines: Vec<f32>,
    strengths: Vec<f32>,
}

struct Stage {
    canvas: HtmlCanvasElement,
    surface: GlSurface,
    camera: Camera,
    controls: Controls,
    points: Vec<f32>,
    around: Sphere,
    glow: f32,
    opacity: f32,
    order: Vec<usize>,
    heard: Vec<&'static str>,
}

impl Stage {
    fn take(&mut self, input: Input) -> bool {
        match input {
            Input::Down(pointer, area) => self.controls.pointer_down(pointer, area),
            Input::Move(pointer) => self.controls.pointer_move(&mut self.camera, pointer),
            Input::Up(pointer) => self.controls.pointer_up(pointer),
            Input::Wheel(wheel, area) => self.controls.wheel(wheel, area),
        }
        self.hear();
        self.controls.is_held()
    }

    fn hear(&mut self) {
        let told = self.controls.take_events().into_iter();
        self.heard.extend(told.map(|event| match event {
            Event::ControlStart => "controlstart",
            Event::Control => "control",
            Event::ControlEnd => "controlend",
            Event::TransitionStart => "transitionstart",
        }));
    }

    fn draw(&mut self) {
        self.camera.update_matrices();
        let nodes = [("glow", self.glow), ("unused", 1.0)];
        let lines = [("opacity", self.opacity)];
        let passes: Vec<Pass<'_>> = self
            .order
            .iter()
            .map(|&layer| Pass {
                layer,
                uniforms: if layer == NODES { &nodes } else { &lines },
            })
            .collect();
        self.surface.draw(
            &self.camera.view.to_f32(),
            &self.camera.projection.to_f32(),
            &passes,
        );
    }
}

/// A scene on a canvas, until `free` is called.
#[wasm_bindgen]
pub struct View {
    stage: Rc<RefCell<Stage>>,
    /// What the drawing told. It is apart from the stage, which is borrowed while the drawing tells.
    faults: Rc<RefCell<Vec<&'static str>>>,
    _input: InputListener,
}

#[wasm_bindgen]
impl View {
    /// `is_broken` gives the points a shader that does not build.
    #[wasm_bindgen(constructor)]
    pub fn new(canvas: &HtmlCanvasElement, is_broken: bool) -> Result<Self, JsError> {
        let scene: Scene = serde_json::from_str(include_str!("../scene.json"))?;
        let attribute = |name, size, data| Attribute { name, size, data };
        let layers = [
            Layer {
                shape: Shape::Lines,
                blending: Blending::Normal,
                vertex_shader: include_str!("../shaders/lines.vert"),
                fragment_shader: include_str!("../shaders/lines.frag"),
                attributes: vec![
                    attribute("position", 3, &scene.lines),
                    attribute("strength", 1, &scene.strengths),
                ],
            },
            Layer {
                shape: Shape::Points,
                blending: Blending::Additive,
                vertex_shader: include_str!("../shaders/nodes.vert"),
                fragment_shader: if is_broken {
                    include_str!("../shaders/broken.frag")
                } else {
                    include_str!("../shaders/nodes.frag")
                },
                attributes: vec![
                    attribute("position", 3, &scene.points),
                    attribute("tint", 3, &scene.tints),
                    attribute("size", 1, &scene.sizes),
                    // No shader asks for it.
                    attribute("nobody", 1, &scene.sizes),
                ],
            },
        ];
        let faults: Rc<RefCell<Vec<&'static str>>> = Rc::default();
        let kept = Rc::clone(&faults);
        let tell = move |fault: Fault| kept.borrow_mut().push(fault.word());
        let surface = GlSurface::new(canvas, &layers, tell)?;
        let mut camera = Camera::new(45.0, 1.5, 0.1, 4000.0);
        let mut controls = Controls::new(&mut camera, Area::default());
        controls.min_distance = 1.0;
        controls.max_distance = 600.0;
        controls.smooth_time = 0.18;
        controls.dragging_smooth_time = 0.1;
        controls.dolly_to_cursor = true;
        controls.is_mac = is_mac();
        let stage = Rc::new(RefCell::new(Stage {
            canvas: canvas.clone(),
            surface,
            camera,
            controls,
            around: Sphere::around(&scene.points),
            points: scene.points,
            glow: 1.0,
            opacity: 0.6,
            order: vec![LINES, NODES],
            heard: Vec::new(),
        }));
        let input = {
            let stage = Rc::clone(&stage);
            InputListener::new(canvas, move |input| stage.borrow_mut().take(input))
        };
        Ok(Self {
            stage,
            faults,
            _input: input,
        })
    }

    /// In pixels of the page, as the app does it: a canvas has no part of a pixel, and the view is rounded.
    pub fn resize(&self, width: f64, height: f64, ratio: f64) {
        let mut stage = self.stage.borrow_mut();
        let (across, down) = (width * ratio, height * ratio);
        stage.surface.set_size(
            (across.floor() as u32, down.floor() as u32),
            (across.round() as u32, down.round() as u32),
        );
        stage.camera.aspect = width / height;
        stage.camera.update_projection();
    }

    pub fn look(&self, position: &[f64], target: &[f64], animate: bool) {
        let place = |place: &[f64]| Vector3::new(place[0], place[1], place[2]);
        let mut stage = self.stage.borrow_mut();
        stage
            .controls
            .set_look_at(place(position), place(target), animate);
        stage.hear();
    }

    /// Goes on by `delta` seconds and draws. Whether the view moved.
    pub fn frame(&self, delta: f64) -> bool {
        let mut stage = self.stage.borrow_mut();
        let Stage {
            controls, camera, ..
        } = &mut *stage;
        let moved = controls.update(camera, delta, |_, _| {});
        stage.draw();
        moved
    }

    pub fn draw(&self) {
        self.stage.borrow_mut().draw();
    }

    /// Which layers are drawn, and in which order. 0 are the lines and 1 the points.
    pub fn show(&self, order: Vec<usize>) {
        self.stage.borrow_mut().order = order;
    }

    pub fn shine(&self, glow: f32, opacity: f32) {
        let mut stage = self.stage.borrow_mut();
        (stage.glow, stage.opacity) = (glow, opacity);
    }

    pub fn write(&self, layer: usize, name: &str, data: &[f32]) {
        let name = ["tint", "size", "strength"]
            .into_iter()
            .find(|known| *known == name)
            .unwrap_or("none");
        self.stage.borrow_mut().surface.write(layer, name, data);
    }

    /// The words of the faults so far, with a space between two.
    pub fn faults(&self) -> String {
        self.faults.borrow().join(" ")
    }

    pub fn lose(&self) {
        self.stage.borrow().surface.lose_context();
    }

    /// The points near a place of the page, the nearest first.
    pub fn pick(&self, x: f64, y: f64) -> Vec<usize> {
        let stage = self.stage.borrow();
        let rect = stage.canvas.get_bounding_client_rect();
        let ray = stage.camera.ray(
            (x - rect.left()) / rect.width() * 2.0 - 1.0,
            (y - rect.top()) / rect.height() * -2.0 + 1.0,
        );
        points_near(&ray, &stage.points, &stage.around, 2.2)
    }

    /// As JSON. The numbers of the camera count in parts of ten thousand, so that a test sees more of them than two
    /// places after the point.
    pub fn state(&self) -> String {
        let stage = self.stage.borrow();
        let fine = |values: &[f64]| values.iter().map(|value| value * 1e4).collect::<Vec<_>>();
        let place = |place: Vector3| fine(&[place.x, place.y, place.z]);
        let Stage {
            controls, camera, ..
        } = &*stage;
        let turn = camera.rotation;
        let rect = stage.canvas.get_bounding_client_rect();
        let points: Vec<[f64; 2]> = vectors(&stage.points)
            .map(|point| {
                let seen = camera.project(point);
                [
                    rect.left() + (seen.x + 1.0) / 2.0 * rect.width(),
                    rect.top() + (1.0 - seen.y) / 2.0 * rect.height(),
                ]
            })
            .collect();
        serde_json::json!({
            "heard": stage.heard,
            "active": controls.is_active(),
            "position": place(controls.position()),
            "target": place(controls.target()),
            "camera": place(camera.position),
            "turn": fine(&[turn.x, turn.y, turn.z, turn.w]),
            "zoom": camera.zoom * 1e4,
            "points": points,
        })
        .to_string()
    }
}

/// The sizes an element had, until `free` is called.
#[wasm_bindgen]
pub struct Sizes {
    heard: Rc<RefCell<Vec<f64>>>,
    _listener: Option<SizeListener>,
}

#[wasm_bindgen]
impl Sizes {
    #[wasm_bindgen(constructor)]
    #[must_use]
    pub fn new(element: &Element, heard: &js_sys::Function) -> Self {
        let sizes: Rc<RefCell<Vec<f64>>> = Rc::default();
        let (kept, tell) = (Rc::clone(&sizes), heard.clone());
        let listener = SizeListener::new(element, move |width, height| {
            kept.borrow_mut().extend([width, height]);
            tell.call2(&JsValue::NULL, &width.into(), &height.into())
                .ok();
        });
        Self {
            heard: sizes,
            _listener: listener,
        }
    }

    /// Width and height, one after the other.
    #[must_use]
    pub fn heard(&self) -> Vec<f64> {
        self.heard.borrow().clone()
    }
}

/// A test makes the scene, so there is nothing to do at the start.
const fn main() {}
