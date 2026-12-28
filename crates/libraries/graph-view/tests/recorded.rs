//! The same answers as three.js and camera-controls. `fixtures/record.ts` has the inputs.

use std::cell::Cell;
use std::rc::Rc;

use kangentic_graph_view::camera::{Camera, ViewOffset};
use kangentic_graph_view::color::{from_css, from_hsl};
use kangentic_graph_view::controls::{Area, Controls, Event, Pointer, PointerKind, Wheel};
use kangentic_graph_view::math::{Sphere, Vector3};
use kangentic_graph_view::pick::points_near;
use kangentic_port_fixtures::load;
use serde::{Deserialize, Serialize};

const CRATE: &str = env!("CARGO_MANIFEST_DIR");

/// To six places, a half always up, as the recording does it.
fn round(value: f64) -> f64 {
    (value * 1e6 + 0.5).floor() / 1e6
}

type Triple = [f64; 3];

fn vector([x, y, z]: Triple) -> Vector3 {
    Vector3::new(x, y, z)
}

fn triple(vector: Vector3) -> Triple {
    [vector.x, vector.y, vector.z].map(round)
}

#[derive(Deserialize, Clone, Copy)]
struct AreaInput {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

impl From<AreaInput> for Area {
    fn from(
        AreaInput {
            x,
            y,
            width,
            height,
        }: AreaInput,
    ) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Setting {
    area: AreaInput,
    dolly_to_cursor: bool,
    max_distance: f64,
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
            kind: match input.kind.as_str() {
                "mouse" => PointerKind::Mouse,
                "touch" => PointerKind::Touch,
                _ => PointerKind::Pen,
            },
            buttons: input.buttons,
            x: input.x,
            y: input.y,
        }
    }
}

#[derive(Deserialize)]
#[serde(tag = "do", rename_all = "camelCase", rename_all_fields = "camelCase")]
enum Step {
    Look {
        position: Triple,
        target: Triple,
        animate: bool,
    },
    Update {
        delta: f64,
    },
    Frame,
    Down {
        pointer: PointerInput,
    },
    Move {
        pointer: PointerInput,
    },
    Up {
        pointer: PointerInput,
    },
    Cancel {
        pointer: PointerInput,
    },
    Wheel {
        delta_y: f64,
        by_line: bool,
        ctrl: bool,
        x: f64,
        y: f64,
    },
    Orbit {
        point: Triple,
    },
    OrbitWhenAsleep {
        point: Triple,
    },
    Forward {
        distance: f64,
        animate: bool,
    },
    Truck {
        x: f64,
        y: f64,
        animate: bool,
    },
    Area {
        area: AreaInput,
    },
}

#[derive(Serialize)]
struct After {
    events: Vec<&'static str>,
    moved: Option<bool>,
    active: bool,
    position: Triple,
    target: Triple,
    camera: Triple,
    rotation: [f64; 4],
    zoom: f64,
}

fn name(event: Event) -> &'static str {
    match event {
        Event::ControlStart => "controlstart",
        Event::Control => "control",
        Event::ControlEnd => "controlend",
        Event::TransitionStart => "transitionstart",
    }
}

fn play(setting: &Setting, steps: Vec<Step>) -> Vec<After> {
    let mut area = Area::from(setting.area);
    let mut camera = Camera::new(45.0, area.width / area.height, 0.1, 4000.0);
    let mut controls = Controls::new(&mut camera, area);
    controls.min_distance = 1.0;
    controls.max_distance = setting.max_distance;
    controls.smooth_time = 0.18;
    controls.dragging_smooth_time = 0.1;
    controls.dolly_to_cursor = setting.dolly_to_cursor;
    controls.take_events();
    let mut waiting: Option<Vector3> = None;
    steps
        .into_iter()
        .map(|step| {
            let mut moved = None;
            match step {
                Step::Look {
                    position,
                    target,
                    animate,
                } => controls.set_look_at(vector(position), vector(target), animate),
                Step::Update { delta } => {
                    moved = Some(controls.update(&mut camera, delta, |controls, camera| {
                        if let Some(point) = waiting.take() {
                            controls.update(camera, 0.0, |_, _| {});
                            controls.set_orbit_point(camera, point);
                        }
                    }));
                }
                Step::Frame => camera.update_matrices(),
                Step::Down { pointer } => controls.pointer_down(pointer.into(), area),
                // The page's moves and releases are heard only while a pointer is down.
                Step::Move { pointer } if controls.is_held() => {
                    controls.pointer_move(&mut camera, pointer.into());
                }
                Step::Up { pointer } if controls.is_held() => controls.pointer_up(pointer.into()),
                Step::Move { .. } | Step::Up { .. } => {}
                Step::Cancel { pointer } => controls.pointer_up(pointer.into()),
                Step::Wheel {
                    delta_y,
                    by_line,
                    ctrl,
                    x,
                    y,
                } => controls.wheel(
                    Wheel {
                        delta_y,
                        by_line,
                        ctrl,
                        x,
                        y,
                    },
                    area,
                ),
                Step::Orbit { point } => controls.set_orbit_point(&mut camera, vector(point)),
                Step::OrbitWhenAsleep { point } => waiting = Some(vector(point)),
                Step::Forward { distance, animate } => controls.forward(&camera, distance, animate),
                Step::Truck { x, y, animate } => controls.truck(&mut camera, x, y, animate),
                Step::Area { area: next } => area = next.into(),
            }
            let turn = camera.rotation;
            After {
                events: controls.take_events().into_iter().map(name).collect(),
                moved,
                active: controls.is_active(),
                position: triple(controls.position()),
                target: triple(controls.target()),
                camera: triple(camera.position),
                rotation: [turn.x, turn.y, turn.z, turn.w].map(round),
                zoom: round(camera.zoom),
            }
        })
        .collect()
}

#[test]
fn controls() {
    for case in load(CRATE, "controls") {
        case.assert_returns(&play(&case.argument(0), case.argument(1)));
    }
}

/// The one call the controls make when the view stops, and never while it moves.
#[test]
fn tells_once_that_the_view_stopped() {
    let mut camera = Camera::new(45.0, 1.0, 0.1, 4000.0);
    let mut controls = Controls::new(&mut camera, Area::default());
    controls.set_look_at(Vector3::new(9.0, 3.0, 5.0), Vector3::ZERO, true);
    let stops = Rc::new(Cell::new(0));
    for _ in 0..200 {
        let stops = Rc::clone(&stops);
        controls.update(&mut camera, 0.016, move |controls, _| {
            assert!(!controls.is_active());
            stops.set(stops.get() + 1);
        });
    }
    assert_eq!(stops.get(), 1);
}

#[test]
fn project() {
    #[derive(Serialize)]
    struct Projected {
        points: Vec<Triple>,
        direction: Triple,
        ray: [Triple; 2],
    }
    for case in load(CRATE, "project") {
        let mut camera = Camera::new(45.0, case.argument(0), 0.1, 4000.0);
        if let Some([full_width, full_height, x, y, width, height]) =
            case.argument::<Option<[f64; 6]>>(1)
        {
            camera.set_view_offset(ViewOffset {
                full_width,
                full_height,
                x,
                y,
                width,
                height,
            });
        }
        camera.position = vector(case.argument(2));
        camera.look_at(vector(case.argument(3)));
        camera.update_matrices();
        let ray = camera.ray(0.3, -0.4);
        case.assert_returns(&Projected {
            points: case
                .argument::<Vec<Triple>>(4)
                .into_iter()
                .map(|point| triple(camera.project(vector(point))))
                .collect(),
            direction: triple(camera.direction()),
            ray: [triple(ray.origin), triple(ray.direction)],
        });
    }
}

#[test]
fn pick() {
    for case in load(CRATE, "pick") {
        let positions: Vec<f32> = case.argument(0);
        let mut camera = Camera::new(45.0, 1.5, 0.1, 4000.0);
        camera.position = vector(case.argument(1));
        camera.look_at(Vector3::ZERO);
        camera.update_matrices();
        let [x, y]: [f64; 2] = case.argument(2);
        case.assert_returns(&points_near(
            &camera.ray(x, y),
            &positions,
            &Sphere::around(&positions),
            case.argument(3),
        ));
    }
}

#[test]
fn css_color() {
    for case in load(CRATE, "css-color") {
        case.assert_returns(&from_css(&case.argument::<String>(0)).map(|color| color.map(round)));
    }
}

#[test]
fn hsl() {
    for case in load(CRATE, "hsl") {
        case.assert_returns(
            &from_hsl(case.argument(0), case.argument(1), case.argument(2)).map(round),
        );
    }
}
