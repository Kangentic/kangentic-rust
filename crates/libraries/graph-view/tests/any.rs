//! Values no scene should get, and what has to hold for them all the same: no panic, and answers of a known kind.
//! `PROPTEST_CASES=100000 cargo test -p kangentic-graph-view any::` runs many more.

use kangentic_graph_view::camera::{Camera, ViewOffset};
use kangentic_graph_view::color::{from_css, from_hsl};
use kangentic_graph_view::controls::{Area, Controls, Pointer, PointerKind, Wheel};
use kangentic_graph_view::math::{Ray, Sphere, Vector3};
use kangentic_graph_view::pick::points_near;
use proptest::prelude::*;

/// Every number there is, and often one a scene could have.
fn number() -> impl Strategy<Value = f64> {
    prop_oneof![
        any::<f64>(),
        -1000.0..1000.0_f64,
        Just(0.0),
        Just(f64::NAN),
        Just(f64::INFINITY),
        Just(f64::NEG_INFINITY),
    ]
}

fn vector() -> impl Strategy<Value = Vector3> {
    (number(), number(), number()).prop_map(|(x, y, z)| Vector3::new(x, y, z))
}

fn area() -> impl Strategy<Value = Area> {
    (number(), number(), number(), number()).prop_map(|(x, y, width, height)| Area {
        x,
        y,
        width,
        height,
    })
}

fn pointer() -> impl Strategy<Value = Pointer> {
    (0..4_i32, 0..3_usize, any::<u16>(), number(), number()).prop_map(
        |(id, kind, buttons, x, y)| Pointer {
            id,
            kind: [PointerKind::Mouse, PointerKind::Touch, PointerKind::Pen][kind],
            buttons,
            x,
            y,
        },
    )
}

#[derive(Debug, Clone)]
enum Play {
    Look(Vector3, Vector3, bool),
    Update(f64),
    Down(Pointer, Area),
    Move(Pointer),
    Up(Pointer),
    Wheel(Wheel, Area),
    Orbit(Vector3),
    Forward(f64, bool),
    Truck(f64, f64, bool),
}

fn play() -> impl Strategy<Value = Play> {
    prop_oneof![
        (vector(), vector(), any::<bool>()).prop_map(|(at, to, slow)| Play::Look(at, to, slow)),
        number().prop_map(Play::Update),
        (pointer(), area()).prop_map(|(pointer, area)| Play::Down(pointer, area)),
        pointer().prop_map(Play::Move),
        pointer().prop_map(Play::Up),
        (number(), any::<bool>(), any::<bool>(), area()).prop_map(
            |(delta_y, by_line, ctrl, area)| {
                Play::Wheel(
                    Wheel {
                        delta_y,
                        by_line,
                        ctrl,
                        x: 1.0,
                        y: 2.0,
                    },
                    area,
                )
            }
        ),
        vector().prop_map(Play::Orbit),
        (number(), any::<bool>()).prop_map(|(far, slow)| Play::Forward(far, slow)),
        (number(), number(), any::<bool>()).prop_map(|(x, y, slow)| Play::Truck(x, y, slow)),
    ]
}

proptest! {
    #[test]
    fn controls_take_anything(plays in proptest::collection::vec(play(), 0..30)) {
        let mut camera = Camera::new(45.0, 1.5, 0.1, 4000.0);
        let mut controls = Controls::new(&mut camera, Area::default());
        controls.dolly_to_cursor = true;
        let mut downs = 0;
        for play in plays {
            match play {
                Play::Look(position, target, slow) => controls.set_look_at(position, target, slow),
                Play::Update(delta) => { controls.update(&mut camera, delta, |_, _| {}); }
                Play::Down(pointer, area) => { controls.pointer_down(pointer, area); downs += 1; }
                Play::Move(pointer) => controls.pointer_move(&mut camera, pointer),
                Play::Up(pointer) => controls.pointer_up(pointer),
                Play::Wheel(wheel, area) => controls.wheel(wheel, area),
                Play::Orbit(point) => controls.set_orbit_point(&mut camera, point),
                Play::Forward(distance, slow) => controls.forward(&camera, distance, slow),
                Play::Truck(x, y, slow) => controls.truck(&mut camera, x, y, slow),
            }
            prop_assert!(controls.take_events().len() <= 6);
        }
        prop_assert!(downs > 0 || !controls.is_held());
    }

    #[test]
    fn a_text_that_is_read_is_a_color(css in prop_oneof!["\\PC{0,20}", "#[0-9a-fA-F+]{4,8}", "rgba?\\([0-9,. +-]{0,24}\\)"]) {
        if let Some(color) = from_css(&css) {
            prop_assert!(color.iter().all(|part| (0.0..=1.000_001).contains(part)), "{:?}", color);
        }
    }

    #[test]
    fn a_hue_of_any_number_is_a_color(hue in number(), saturation in number(), lightness in number()) {
        let color = from_hsl(hue, saturation, lightness);
        if [hue, saturation, lightness].iter().all(|part| part.is_finite()) {
            prop_assert!(color.iter().all(|part| (-1e-9..=1.000_001).contains(part)), "{:?}", color);
        }
    }

    #[test]
    fn what_is_picked_is_there(points in proptest::collection::vec(number().prop_map(|part| part as f32), 0..40), origin in vector(), to in vector(), threshold in number()) {
        let ray = Ray { origin, direction: to.normalized() };
        let picked = points_near(&ray, &points, &Sphere::around(&points), threshold);
        prop_assert!(picked.iter().all(|index| index * 3 + 2 < points.len()));
    }

    #[test]
    fn a_camera_takes_any_part_of_a_picture(sizes in proptest::array::uniform6(number()), at in vector(), to in vector(), zoom in number()) {
        let [full_width, full_height, x, y, width, height] = sizes;
        let mut camera = Camera::new(45.0, 1.5, 0.1, 4000.0);
        camera.zoom = zoom;
        camera.set_view_offset(ViewOffset { full_width, full_height, x, y, width, height });
        camera.position = at;
        camera.look_at(to);
        let _ = camera.direction();
        let _ = camera.project(to);
        let _ = camera.ray(x, y);
    }
}
