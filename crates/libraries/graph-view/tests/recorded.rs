//! The same answers as three.js and camera-controls. `fixtures/record.ts` has the inputs.

use std::cell::Cell;
use std::fs;
use std::path::Path;
use std::rc::Rc;

use kangentic_graph_view::camera::{Camera, ViewOffset};
use kangentic_graph_view::color::{from_css, from_hsl};
use kangentic_graph_view::controls::{
    Area, Controls, Event, Pointer, PointerKind, Wheel, is_mac_platform,
};
use kangentic_graph_view::math::{Matrix4, Quaternion, Sphere, Vector3};
use kangentic_graph_view::pick::points_near;
use kangentic_port_fixtures::load;
use serde::{Deserialize, Serialize};
use serde_json::Value;

const CRATE: &str = env!("CARGO_MANIFEST_DIR");

/// To six places, a half always up, as the recording does it.
fn round(value: f64) -> f64 {
    (value * 1e6 + 0.5).floor() / 1e6
}

type Triple = [f64; 3];

const fn exact(value: f64) -> f64 {
    value
}

/// What the library answered to each case, where a test compares with a little room: two programs differ in the last
/// digits of a sine, and many steps add that up.
fn answers(recording: &str) -> Vec<Value> {
    let file = Path::new(CRATE)
        .join("fixtures")
        .join(format!("{recording}.json"));
    let text = fs::read_to_string(file).expect("the recording");
    let mut recording: Value = serde_json::from_str(&text).expect("a recording");
    let cases = recording["cases"].as_array_mut().expect("its cases");
    cases.iter_mut().map(|case| case["output"].take()).collect()
}

/// A number may be off by a millionth of itself, and one below 1 by a millionth. All else is the same.
fn assert_close(expected: &Value, actual: &Value, at: &str) {
    match (expected, actual) {
        (Value::Number(expected), Value::Number(actual)) => {
            let (expected, actual) = (expected.as_f64(), actual.as_f64());
            let (Some(expected), Some(actual)) = (expected, actual) else {
                return assert_eq!(expected, actual, "{at}");
            };
            let room = 1e-6 * expected.abs().max(1.0);
            assert!(
                (expected - actual).abs() <= room,
                "{at}: {actual} is not {expected}"
            );
        }
        (Value::Array(expected), Value::Array(actual)) => {
            assert_eq!(expected.len(), actual.len(), "{at}");
            for (index, (expected, actual)) in expected.iter().zip(actual).enumerate() {
                assert_close(expected, actual, &format!("{at}[{index}]"));
            }
        }
        (Value::Object(expected), Value::Object(actual)) if expected.get("$js").is_none() => {
            assert!(expected.keys().eq(actual.keys()), "{at}");
            for (key, expected) in expected {
                assert_close(expected, &actual[key], &format!("{at}.{key}"));
            }
        }
        // No number, or one without an end.
        (Value::Object(_), actual) => assert!(actual.is_null(), "{at}: {actual} is not {expected}"),
        _ => assert_eq!(expected, actual, "{at}"),
    }
}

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
            kind: PointerKind::named(&input.kind),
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

fn play(setting: &Setting, steps: Vec<Step>, is_mac: bool, keep: fn(f64) -> f64) -> Vec<After> {
    let triple = |vector: Vector3| [vector.x, vector.y, vector.z].map(keep);
    let mut area = Area::from(setting.area);
    let mut camera = Camera::new(45.0, area.width / area.height, 0.1, 4000.0);
    let mut controls = Controls::new(&mut camera, area);
    controls.min_distance = 1.0;
    controls.max_distance = setting.max_distance;
    controls.smooth_time = 0.18;
    controls.dragging_smooth_time = 0.1;
    controls.dolly_to_cursor = setting.dolly_to_cursor;
    controls.is_mac = is_mac;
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
                rotation: [turn.x, turn.y, turn.z, turn.w].map(keep),
                zoom: keep(camera.zoom),
            }
        })
        .collect()
}

#[test]
fn controls() {
    for case in load(CRATE, "controls") {
        case.assert_returns(&play(&case.argument(0), case.argument(1), false, round));
    }
}

#[test]
fn a_wheel_counts_more_on_a_mac() {
    for case in load(CRATE, "controls-mac") {
        case.assert_returns(&play(&case.argument(0), case.argument(1), true, round));
    }
}

#[test]
fn controls_start_with_the_same_settings() {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Defaults {
        min_distance: f64,
        has_farthest: bool,
        smooth_time: f64,
        dragging_smooth_time: f64,
        dolly_to_cursor: bool,
    }
    let mut camera = Camera::new(45.0, 1.0, 0.1, 4000.0);
    let controls = Controls::new(&mut camera, Area::default());
    for case in load(CRATE, "controls-defaults") {
        case.assert_returns(&Defaults {
            min_distance: controls.min_distance,
            has_farthest: controls.max_distance.is_finite(),
            smooth_time: controls.smooth_time,
            dragging_smooth_time: controls.dragging_smooth_time,
            dolly_to_cursor: controls.dolly_to_cursor,
        });
    }
}

/// `PORT_SAMPLES=3000 node scripts/port-record.mjs crates/libraries/graph-view/fixtures/record.ts` makes many more of all
/// that is random here. Record again without it afterwards.
#[test]
fn controls_in_any_order() {
    #[derive(Serialize)]
    struct Short {
        told: Vec<String>,
        places: Vec<Vec<f64>>,
    }
    let cases = load(CRATE, "controls-random");
    for (index, (case, expected)) in cases.iter().zip(answers("controls-random")).enumerate() {
        let all = play(&case.argument(0), case.argument(1), false, exact);
        let told = all.iter().map(|after| {
            let moved = after
                .moved
                .map_or("null".to_owned(), |moved| moved.to_string());
            format!("{}|{moved}|{}", after.events.join(" "), after.active)
        });
        let places = all.iter().enumerate();
        let short = Short {
            told: told.collect(),
            places: places
                .filter(|(index, _)| index % 7 == 6 || index + 1 == all.len())
                .map(|(_, after)| {
                    let mut place = [after.position, after.target, after.camera].concat();
                    place.extend(after.rotation);
                    place.push(after.zoom);
                    place
                })
                .collect(),
        };
        let short = serde_json::to_value(short).expect("plain values");
        assert_close(&expected, &short, &format!("case {index}"));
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

/// The part of a larger picture, set and taken away again, and all that is read from a camera.
#[test]
fn a_camera_of_any_shape() {
    #[derive(Deserialize)]
    struct Shape {
        fov: f64,
        aspect: f64,
        near: f64,
        far: f64,
        zoom: f64,
    }
    #[derive(Serialize)]
    struct Seen {
        aspect: f64,
        fov: f64,
        projection: [f64; 16],
        inverse: [f64; 16],
        view: [f64; 16],
        clip: [f64; 16],
        short: [f32; 16],
        points: Vec<Triple>,
        direction: Triple,
        ray: [Triple; 2],
    }
    let plain = |vector: Vector3| [vector.x, vector.y, vector.z];
    let cases = load(CRATE, "camera");
    for (index, (case, expected)) in cases.iter().zip(answers("camera")).enumerate() {
        let shape: Shape = case.argument(0);
        let mut camera = Camera::new(shape.fov, shape.aspect, shape.near, shape.far);
        camera.zoom = shape.zoom;
        camera.update_projection();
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
        if case.argument(2) {
            camera.clear_view_offset();
        }
        camera.position = vector(case.argument(3));
        camera.look_at(vector(case.argument(4)));
        camera.update_matrices();
        let [x, y]: [f64; 2] = case.argument(6);
        let ray = camera.ray(x, y);
        let clip = camera.projection.times(&camera.view);
        let seen = Seen {
            aspect: camera.aspect,
            fov: camera.effective_fov(),
            projection: camera.projection.0,
            inverse: camera.projection_inverse.0,
            view: camera.view.0,
            clip: clip.0,
            short: clip.to_f32(),
            points: case
                .argument::<Vec<Triple>>(5)
                .into_iter()
                .map(|point| plain(camera.project(vector(point))))
                .collect(),
            direction: plain(camera.direction()),
            ray: [plain(ray.origin), plain(ray.direction)],
        };
        let seen = serde_json::to_value(seen).expect("plain values");
        assert_close(&expected, &seen, &format!("case {index}"));
    }
}

#[test]
fn a_turn_comes_back_from_its_matrix() {
    let cases = load(CRATE, "turns");
    for (index, (case, expected)) in cases.iter().zip(answers("turns")).enumerate() {
        let [x, y, z, w] = case.argument(0);
        let matrix = Matrix4::placed(Vector3::ZERO, Quaternion { x, y, z, w });
        let turn = Quaternion::from_rotation(&matrix);
        let turn = serde_json::json!([turn.x, turn.y, turn.z, turn.w]);
        assert_close(&expected, &turn, &format!("case {index}"));
    }
}

#[test]
fn a_view_along_any_axis() {
    let cases = load(CRATE, "looking-at");
    for (index, (case, expected)) in cases.iter().zip(answers("looking-at")).enumerate() {
        let [eye, target, up] = [0, 1, 2].map(|index| vector(case.argument(index)));
        let matrix = serde_json::json!(Matrix4::looking_at(eye, target, up).0);
        assert_close(&expected, &matrix, &format!("case {index}"));
    }
}

#[test]
fn a_matrix_and_one_that_has_no_inverse() {
    let cases = load(CRATE, "inverse");
    for (index, (case, expected)) in cases.iter().zip(answers("inverse")).enumerate() {
        let inverse = serde_json::json!(Matrix4(case.argument(0)).inverted().0);
        assert_close(&expected, &inverse, &format!("case {index}"));
    }
}

/// Also by a matrix that no camera makes, whose last row has more than a depth in it.
#[test]
fn a_place_goes_through_any_matrix() {
    let cases = load(CRATE, "transformed");
    for (index, (case, expected)) in cases.iter().zip(answers("transformed")).enumerate() {
        let place = vector(case.argument(0)).transformed(&Matrix4(case.argument(1)));
        let place = serde_json::json!([place.x, place.y, place.z]);
        assert_close(&expected, &place, &format!("case {index}"));
    }
}

#[test]
fn pick() {
    pick_all("pick");
}

/// Also with a point whose place is no number, and two in one place.
#[test]
fn pick_any() {
    pick_all("pick-random");
}

fn pick_all(recording: &str) {
    for case in load(CRATE, recording) {
        let raw = case.raw_argument(0).and_then(Value::as_array);
        let positions: Vec<f32> = raw.expect("a list").iter().map(part_of_place).collect();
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

/// One that JSON has no form for is written as a text.
fn part_of_place(value: &Value) -> f32 {
    let odd = || value["value"].as_str().and_then(|text| text.parse().ok());
    value.as_f64().or_else(odd).expect("a number") as f32
}

#[test]
fn css_color() {
    for case in ["css-color", "css-color-random"]
        .into_iter()
        .flat_map(|recording| load(CRATE, recording))
    {
        case.assert_returns(&from_css(&case.argument::<String>(0)).map(|color| color.map(round)));
    }
}

/// A canvas never writes them, so the caller never has one.
#[test]
fn css_colors_that_only_three_js_reads() {
    for css in ["#fff", "rgb(10%, 20%, 30%)", "hsl(120, 50%, 50%)", "tomato"] {
        assert_eq!(from_css(css), None, "{css}");
    }
}

#[test]
fn hsl() {
    for case in load(CRATE, "hsl") {
        case.assert_returns(
            &from_hsl(case.argument(0), case.argument(1), case.argument(2)).map(round),
        );
    }
    let cases = load(CRATE, "hsl-random");
    for (index, (case, expected)) in cases.iter().zip(answers("hsl-random")).enumerate() {
        let color = from_hsl(case.argument(0), case.argument(1), case.argument(2));
        assert_close(
            &expected,
            &serde_json::json!(color),
            &format!("case {index}"),
        );
    }
}

/// The names of `pointerType` and of `navigator.platform`. The page tests compare both with the library.
#[test]
fn a_pointer_and_a_computer_by_their_names() {
    assert_eq!(PointerKind::named("mouse"), PointerKind::Mouse);
    assert_eq!(PointerKind::named("touch"), PointerKind::Touch);
    for name in ["pen", "", "Mouse"] {
        assert_eq!(PointerKind::named(name), PointerKind::Pen);
    }
    assert!(is_mac_platform("MacIntel") && is_mac_platform("MacPPC"));
    for name in ["Win32", "Linux x86_64", "iPhone", "macos", ""] {
        assert!(!is_mac_platform(name), "{name}");
    }
}
