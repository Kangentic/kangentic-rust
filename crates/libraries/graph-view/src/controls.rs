//! Turning, moving and approaching with a pointer, with a glide after it lets go.
//!
//! Follows camera-controls 3.1.2, with its default buttons and touches. What the graph does not set is not here: a
//! boundary, things to collide with, a pointer lock, limits of the angles, `saveState` and `reset`.
//! Copyright (c) 2017 Akihiro Oyamada (@yomotsu). MIT License.
//!
//! The page's events come in as plain values, so all of this runs without a page.

use std::f64::consts::PI;

use crate::camera::Camera;
use crate::math::{Spherical, Vector3};

const EPSILON: f64 = 1e-5;
const REST_THRESHOLD: f64 = 0.01;
const TRUCK_SPEED: f64 = 2.0;
const DRAG_DOLLY_FACTOR: f64 = 1.0 / 8.0;
const MIN_ZOOM: f64 = 0.01;

/// What a listener of the original's is told. `sleep` has a way of its own: see [`Controls::update`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    /// A pointer went down on it. The wheel tells nothing of the kind.
    ControlStart,
    /// The pointer or the wheel moved the view.
    Control,
    ControlEnd,
    /// A glide began, by the user or by a call.
    TransitionStart,
}

/// The canvas on the page.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Area {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PointerKind {
    Mouse,
    Touch,
    Pen,
}

impl PointerKind {
    /// `name` is an event's `pointerType`. One that a browser does not know is empty, and counts as a pen.
    #[must_use]
    pub fn named(name: &str) -> Self {
        match name {
            "mouse" => Self::Mouse,
            "touch" => Self::Touch,
            _ => Self::Pen,
        }
    }
}

/// Whether `platform`, the browser's `navigator.platform`, is a Mac's.
#[must_use]
pub fn is_mac_platform(platform: &str) -> bool {
    platform.contains("Mac")
}

/// `buttons` is the event's: 1 for the left, 2 for the right, 4 for the middle.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pointer {
    pub id: i32,
    pub kind: PointerKind,
    pub buttons: u16,
    pub x: f64,
    pub y: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Wheel {
    pub delta_y: f64,
    /// The wheel counts in lines and not in pixels.
    pub by_line: bool,
    /// Also set by a pinch on a touch pad.
    pub ctrl: bool,
    pub x: f64,
    pub y: f64,
}

const LEFT: u16 = 1;
const RIGHT: u16 = 2;
const MIDDLE: u16 = 4;

/// What the pointers that are down do now.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Action {
    rotate: bool,
    truck: bool,
    dolly: bool,
    /// Two fingers: they move and approach at once.
    pinch: bool,
}

impl Action {
    const fn of_touches(count: usize) -> Self {
        Self {
            rotate: count == 1,
            pinch: count == 2,
            truck: count == 3,
            dolly: false,
        }
    }

    const fn of_buttons(buttons: u16) -> Self {
        Self {
            rotate: buttons & LEFT != 0,
            truck: buttons & RIGHT != 0,
            dolly: buttons & MIDDLE != 0,
            pinch: false,
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct Down {
    id: i32,
    x: f64,
    y: f64,
    button: Option<u16>,
}

/// A dragged part settles faster than one a call moves.
#[derive(Debug, Clone, Copy, Default)]
struct Dragged {
    rotate: bool,
    dolly: bool,
    truck: bool,
    zoom: bool,
}

#[derive(Debug, Clone, Copy, Default)]
struct Velocities {
    theta: f64,
    phi: f64,
    radius: f64,
    zoom: f64,
    target: Vector3,
    offset: Vector3,
}

/// Where the view is, or where it is going.
#[derive(Debug, Clone, Copy)]
struct Pose {
    target: Vector3,
    around: Spherical,
    /// Moves the camera beside its orbit, in its own directions. It is how the orbit gets another center without the
    /// picture moving.
    offset: Vector3,
    zoom: f64,
}

#[derive(Debug, Clone)]
pub struct Controls {
    pub min_distance: f64,
    pub max_distance: f64,
    /// About how many seconds a glide takes.
    pub smooth_time: f64,
    /// The same while a pointer drags.
    pub dragging_smooth_time: f64,
    /// The wheel approaches what is under the pointer and not the center.
    pub dolly_to_cursor: bool,
    /// A wheel's step counts threefold there.
    pub is_mac: bool,

    now: Pose,
    end: Pose,
    velocities: Velocities,
    dragged: Dragged,
    last_distance: f64,
    /// How much of the approach has not moved the target toward the pointer yet.
    changed_dolly: f64,
    dolly_at: (f64, f64),
    has_rested: bool,
    needs_update: bool,
    updated_last_time: bool,

    action: Action,
    area: Area,
    pointers: Vec<Down>,
    drag_needs_update: bool,
    drag_start: (f64, f64),
    last_drag: (f64, f64),
    pinch_distance: f64,
    events: Vec<Event>,
}

impl Controls {
    /// Takes the camera where it is, and turns it to the origin.
    #[must_use]
    pub fn new(camera: &mut Camera, area: Area) -> Self {
        let around = Spherical::from_vector(camera.position);
        let pose = Pose {
            target: Vector3::ZERO,
            around,
            offset: Vector3::ZERO,
            zoom: camera.zoom,
        };
        let mut controls = Self {
            min_distance: f64::EPSILON,
            max_distance: f64::INFINITY,
            smooth_time: 0.25,
            dragging_smooth_time: 0.125,
            dolly_to_cursor: false,
            is_mac: false,
            now: pose,
            end: pose,
            velocities: Velocities::default(),
            dragged: Dragged::default(),
            last_distance: around.radius,
            changed_dolly: 0.0,
            dolly_at: (0.0, 0.0),
            has_rested: true,
            needs_update: true,
            updated_last_time: false,
            action: Action::default(),
            area,
            pointers: Vec::new(),
            drag_needs_update: true,
            drag_start: (0.0, 0.0),
            last_drag: (0.0, 0.0),
            pinch_distance: 0.0,
            events: Vec::new(),
        };
        controls.update(camera, 0.0, |_, _| {});
        controls
    }

    /// What happened since the last call.
    pub fn take_events(&mut self) -> Vec<Event> {
        std::mem::take(&mut self.events)
    }

    /// The view is still moving.
    #[must_use]
    pub const fn is_active(&self) -> bool {
        !self.has_rested
    }

    /// Where the camera is going, without the offset of [`Self::set_orbit_point`].
    #[must_use]
    pub fn position(&self) -> Vector3 {
        self.end.around.to_vector() + self.end.target
    }

    /// What it is going to look at.
    #[must_use]
    pub const fn target(&self) -> Vector3 {
        self.end.target
    }

    pub fn pointer_down(&mut self, pointer: Pointer, area: Area) {
        let button = (pointer.kind == PointerKind::Mouse)
            .then(|| {
                [LEFT, MIDDLE, RIGHT]
                    .into_iter()
                    .find(|button| pointer.buttons & button != 0)
            })
            .flatten();
        // One whose release never came.
        if button.is_some()
            && let Some(at) = self.pointers.iter().position(|down| down.button == button)
        {
            self.pointers.remove(at);
        }
        self.pointers.push(Down {
            id: pointer.id,
            x: pointer.x,
            y: pointer.y,
            button,
        });
        self.start_dragging(pointer, area);
    }

    /// From anywhere on the page.
    pub fn pointer_move(&mut self, camera: &mut Camera, pointer: Pointer) {
        let Some(down) = self.pointers.iter_mut().find(|down| down.id == pointer.id) else {
            return;
        };
        down.x = pointer.x;
        down.y = pointer.y;
        self.action = self.action_of(pointer);
        self.drag(camera);
    }

    /// Also when the browser takes the pointer away.
    pub fn pointer_up(&mut self, pointer: Pointer) {
        if let Some(at) = self.pointers.iter().position(|down| down.id == pointer.id) {
            self.pointers.remove(at);
        }
        self.action = if pointer.kind == PointerKind::Touch {
            Action::of_touches(self.pointers.len())
        } else {
            Action::default()
        };
        self.last_drag = self.middle();
        self.drag_needs_update = false;
        if self.pointers.is_empty() {
            self.events.push(Event::ControlEnd);
        }
    }

    /// Whether a pointer is down on it, so the page's moves and releases matter.
    #[must_use]
    pub const fn is_held(&self) -> bool {
        !self.pointers.is_empty()
    }

    pub fn wheel(&mut self, wheel: Wheel, area: Area) {
        if self.dolly_to_cursor {
            self.area = area;
        }
        let per_line = if self.is_mac { -1.0 } else { -3.0 };
        let delta = if wheel.by_line && !wheel.ctrl {
            wheel.delta_y / per_line
        } else {
            wheel.delta_y / (per_line * 10.0)
        };
        let at = self.dolly_point((wheel.x, wheel.y));
        if wheel.ctrl {
            self.zoom_by(-delta);
            // An approach that still glides goes to here from now on.
            if self.dolly_to_cursor {
                self.dolly_at = at;
            }
            self.dragged.zoom = true;
        } else {
            self.dolly_by(-delta, at);
            self.dragged.dolly = true;
        }
        self.events.push(Event::Control);
    }

    fn action_of(&self, pointer: Pointer) -> Action {
        if pointer.kind == PointerKind::Touch {
            Action::of_touches(self.pointers.len())
        } else {
            Action::of_buttons(pointer.buttons)
        }
    }

    /// The middle of all pointers that are down. There is none without a pointer, as in the original.
    fn middle(&self) -> (f64, f64) {
        let count = self.pointers.len() as f64;
        let sum = self
            .pointers
            .iter()
            .fold((0.0, 0.0), |sum, down| (sum.0 + down.x, sum.1 + down.y));
        (sum.0 / count, sum.1 / count)
    }

    fn start_dragging(&mut self, pointer: Pointer, area: Area) {
        let middle = self.middle();
        self.area = area;
        self.drag_start = middle;
        self.last_drag = middle;
        if let [first, second, ..] = self.pointers[..] {
            self.pinch_distance = distance(middle, (second.x, second.y));
            self.last_drag = ((first.x + second.x) * 0.5, (first.y + second.y) * 0.5);
        }
        self.action = self.action_of(pointer);
        // What the drag is about to move stops where it is.
        let Action {
            rotate,
            truck,
            dolly,
            pinch,
        } = self.action;
        if rotate {
            self.end.around.theta = self.now.around.theta;
            self.end.around.phi = self.now.around.phi;
            self.velocities.theta = 0.0;
            self.velocities.phi = 0.0;
        }
        if truck || pinch {
            self.end.target = self.now.target;
            self.velocities.target = Vector3::ZERO;
        }
        if dolly || pinch {
            self.end.around.radius = self.now.around.radius;
            self.velocities.radius = 0.0;
        }
        self.events.push(Event::ControlStart);
    }

    /// Once for each [`Self::update`]. Between two of them a move only remembers where the pointer is.
    fn drag(&mut self, camera: &mut Camera) {
        if !self.drag_needs_update {
            return;
        }
        self.drag_needs_update = false;
        let middle = self.middle();
        let delta = (self.last_drag.0 - middle.0, self.last_drag.1 - middle.1);
        self.last_drag = middle;
        let Action {
            rotate,
            truck,
            dolly,
            pinch,
        } = self.action;
        if rotate {
            self.rotate_by(delta);
            self.dragged.rotate = true;
        }
        if dolly {
            let at = self.dolly_point(self.drag_start);
            self.dolly_by(delta.1 * DRAG_DOLLY_FACTOR, at);
            self.dragged.dolly = true;
        }
        if pinch && let Some(second) = self.pointers.get(1) {
            let apart = distance(middle, (second.x, second.y));
            let closer = self.pinch_distance - apart;
            self.pinch_distance = apart;
            let at = self.dolly_point(self.last_drag);
            self.dolly_by(closer * DRAG_DOLLY_FACTOR, at);
            self.dragged.dolly = true;
        }
        if truck || pinch {
            self.truck_by(camera, delta);
            self.dragged.truck = true;
        }
        self.events.push(Event::Control);
    }

    /// A place on the page as one in the picture, x and y from -1 to 1.
    fn dolly_point(&self, at: (f64, f64)) -> (f64, f64) {
        if !self.dolly_to_cursor {
            return (0.0, 0.0);
        }
        (
            (at.0 - self.area.x) / self.area.width * 2.0 - 1.0,
            (at.1 - self.area.y) / self.area.height * -2.0 + 1.0,
        )
    }

    fn rotate_by(&mut self, delta: (f64, f64)) {
        // Both by the height, so a wide canvas turns no slower.
        let theta = PI * 2.0 * delta.0 / self.area.height;
        let phi = PI * 2.0 * delta.1 / self.area.height;
        self.dragged.rotate = false;
        self.end.around.theta += theta;
        self.end.around.phi = (self.end.around.phi + phi).clamp(0.0, PI);
        self.end.around.make_safe();
        self.needs_update = true;
        let (now, end) = (self.now.around, self.end.around);
        self.start_transition(is_at(now.theta, end.theta) && is_at(now.phi, end.phi));
    }

    fn truck_by(&mut self, camera: &mut Camera, delta: (f64, f64)) {
        let away = (camera.position - self.now.target).length();
        let reach = away * (camera.effective_fov() * (PI / 180.0) * 0.5).tan();
        self.truck(
            camera,
            TRUCK_SPEED * delta.0 * reach / self.area.height,
            TRUCK_SPEED * delta.1 * reach / self.area.height,
            true,
        );
    }

    fn dolly_by(&mut self, delta: f64, at: (f64, f64)) {
        let scale = 0.95_f64.powf(-delta);
        let last = self.end.around.radius;
        let distance = (last * scale).min(self.max_distance).max(self.min_distance);
        self.dolly_to_unlimited(distance, true);
        if self.dolly_to_cursor {
            self.changed_dolly += distance - last;
            self.dolly_at = at;
        }
    }

    fn dolly_to_unlimited(&mut self, distance: f64, animate: bool) {
        self.end.around.radius = distance;
        self.needs_update = true;
        if !animate {
            self.now.around.radius = distance;
        }
        self.start_transition(!animate || is_at(self.now.around.radius, distance));
    }

    fn zoom_by(&mut self, delta: f64) {
        self.dragged.zoom = false;
        self.end.zoom = (self.now.zoom * 0.95_f64.powf(delta)).max(MIN_ZOOM);
        self.needs_update = true;
        self.start_transition(is_at(self.now.zoom, self.end.zoom));
    }

    fn start_transition(&mut self, is_there: bool) {
        if !is_there {
            self.has_rested = false;
            self.events.push(Event::TransitionStart);
        }
    }

    /// Moves the view and what it looks at to its own right and down.
    pub fn truck(&mut self, camera: &mut Camera, x: f64, y: f64, animate: bool) {
        camera.update_matrix();
        let offset = camera.matrix.axis(0) * x + camera.matrix.axis(1) * -y;
        self.move_to(self.end.target + offset, animate);
    }

    /// Moves the view and what it looks at ahead, level with the ground.
    pub fn forward(&mut self, camera: &Camera, distance: f64, animate: bool) {
        let ahead = Vector3::UP.cross(camera.matrix.axis(0)) * distance;
        self.move_to(self.end.target + ahead, animate);
    }

    fn move_to(&mut self, target: Vector3, animate: bool) {
        self.dragged.truck = false;
        self.end.target = self.end.target + (target - self.end.target);
        self.needs_update = true;
        if !animate {
            self.now.target = self.end.target;
        }
        self.start_transition(!animate || is_near(self.now.target, self.end.target));
    }

    pub fn set_look_at(&mut self, position: Vector3, target: Vector3, animate: bool) {
        self.dragged.rotate = false;
        self.dragged.dolly = false;
        self.dragged.truck = false;
        self.changed_dolly = 0.0;
        self.end.target = target;
        self.end.around = Spherical::from_vector(position - target);
        self.needs_update = true;
        if !animate {
            self.now.target = self.end.target;
            self.now.around = self.end.around;
        }
        let (now, end) = (self.now.around, self.end.around);
        self.start_transition(
            !animate
                || is_near(self.now.target, self.end.target)
                    && is_at(now.theta, end.theta)
                    && is_at(now.phi, end.phi)
                    && is_at(now.radius, end.radius),
        );
    }

    /// Turns around `target` from now on, and the picture stays as it is. Not while the view moves: it reads the
    /// camera's place, and that is only the last frame's.
    pub fn set_orbit_point(&mut self, camera: &mut Camera, target: Vector3) {
        camera.update_matrices();
        let distance = target.distance(camera.position);
        let ahead = target - camera.position;
        let mut offset = camera.view.axis(0) * ahead.x
            + camera.view.axis(1) * ahead.y
            + camera.view.axis(2) * ahead.z;
        offset.z += distance;
        self.dragged.dolly = false;
        self.changed_dolly = 0.0;
        self.dolly_to_unlimited(
            distance.min(self.max_distance).max(self.min_distance),
            false,
        );
        self.end.offset = Vector3::new(-offset.x, offset.y, -offset.z);
        self.now.offset = self.end.offset;
        self.move_to(target, false);
    }

    /// Moves the camera on by `delta` seconds, and says whether it moved.
    ///
    /// `asleep` is called when it stops, and before the rest of the call. What it changes counts from there on: a new
    /// orbit point it sets does not wake the view again.
    pub fn update(
        &mut self,
        camera: &mut Camera,
        delta: f64,
        asleep: impl FnOnce(&mut Self, &mut Camera),
    ) -> bool {
        let is_there = self.glide(delta);
        self.follow_cursor(camera);
        if camera.zoom != self.now.zoom {
            camera.zoom = self.now.zoom;
            camera.update_projection();
            self.needs_update = true;
        }
        self.drag_needs_update = true;
        self.place(camera);

        let updated = self.needs_update;
        if updated && !self.updated_last_time {
            self.has_rested = false;
        } else if updated {
            self.has_rested |= is_there;
        } else if self.updated_last_time {
            asleep(self, camera);
        }
        self.last_distance = self.now.around.radius;
        self.updated_last_time = updated;
        self.needs_update = false;
        updated
    }

    /// Takes each part a step toward its end, and says whether all of them were as good as there before.
    fn glide(&mut self, delta: f64) -> bool {
        let theta = self.end.around.theta - self.now.around.theta;
        let phi = self.end.around.phi - self.now.around.phi;
        let radius = self.end.around.radius - self.now.around.radius;
        let target = self.end.target - self.now.target;
        let offset = self.end.offset - self.now.offset;
        let zoom = self.end.zoom - self.now.zoom;
        let time = |is_dragged: bool| {
            if is_dragged {
                self.dragging_smooth_time
            } else {
                self.smooth_time
            }
        };
        let times = (
            time(self.dragged.rotate),
            time(self.dragged.dolly),
            time(self.dragged.truck),
            time(self.dragged.zoom),
        );
        let (now, end, speed) = (&mut self.now, &self.end, &mut self.velocities);
        let mut moved = false;
        moved |= step(
            &mut now.around.theta,
            end.around.theta,
            &mut speed.theta,
            times.0,
            delta,
        );
        moved |= step(
            &mut now.around.phi,
            end.around.phi,
            &mut speed.phi,
            times.0,
            delta,
        );
        moved |= step(
            &mut now.around.radius,
            end.around.radius,
            &mut speed.radius,
            times.1,
            delta,
        );
        moved |= step_vector(
            &mut now.target,
            end.target,
            &mut speed.target,
            times.2,
            delta,
        );
        moved |= step_vector(
            &mut now.offset,
            end.offset,
            &mut speed.offset,
            self.smooth_time,
            delta,
        );
        // Whether the zoom moved shows on the camera, a little later.
        step(&mut now.zoom, end.zoom, &mut speed.zoom, times.3, delta);
        self.needs_update |= moved;
        [
            theta, phi, radius, target.x, target.y, target.z, offset.x, offset.y, offset.z, zoom,
        ]
        .into_iter()
        .all(|left| left.abs() < REST_THRESHOLD)
    }

    /// Moves the target so that an approach goes to where the pointer was.
    fn follow_cursor(&mut self, camera: &Camera) {
        if !self.dolly_to_cursor || self.changed_dolly == 0.0 {
            return;
        }
        let amount = self.now.around.radius - self.last_distance;
        let radius = self.end.around.radius;
        let ahead = -(self.now.around.to_vector() * (1.0 / self.now.around.radius));
        let mut across = ahead.cross(Vector3::UP).normalized();
        if across.length_squared() == 0.0 {
            across.x = 1.0;
        }
        let up = across.cross(ahead);
        let reach = radius * (camera.effective_fov() * (PI / 180.0) * 0.5).tan();
        let share = ((radius - amount) - radius) / radius;
        let cursor = self.end.target
            + across * (self.dolly_at.0 * reach * camera.aspect)
            + up * (self.dolly_at.1 * reach);
        let target = self.end.target.lerp(cursor, share);
        let moved = target - self.end.target;
        self.end.target = target;
        self.now.target = self.now.target + moved;
        self.changed_dolly -= amount;
        if is_zero(self.changed_dolly) {
            self.changed_dolly = 0.0;
        }
    }

    fn place(&mut self, camera: &mut Camera) {
        self.now.around.make_safe();
        camera.position = self.now.around.to_vector() + self.now.target;
        camera.look_at(self.now.target);
        let offset = self.now.offset;
        if !(is_zero(offset.x) && is_zero(offset.y) && is_zero(offset.z)) {
            camera.update_matrix();
            camera.position = camera.position
                + (camera.matrix.axis(0) * offset.x
                    + camera.matrix.axis(1) * -offset.y
                    + camera.matrix.axis(2) * offset.z);
            camera.update_matrices();
        }
    }
}

fn is_zero(value: f64) -> bool {
    value.abs() < EPSILON
}

/// Near enough that nothing has to glide.
fn is_at(first: f64, second: f64) -> bool {
    (first - second).abs() < REST_THRESHOLD
}

fn is_near(first: Vector3, second: Vector3) -> bool {
    is_at(first.x, second.x) && is_at(first.y, second.y) && is_at(first.z, second.z)
}

fn distance(first: (f64, f64), second: (f64, f64)) -> f64 {
    let (x, y) = (first.0 - second.0, first.1 - second.1);
    (x * x + y * y).sqrt()
}

/// Whether it still had to move.
fn step(now: &mut f64, end: f64, velocity: &mut f64, time: f64, delta: f64) -> bool {
    if is_zero(end - *now) {
        *velocity = 0.0;
        *now = end;
        return false;
    }
    let (rate, kept) = damping(time, delta);
    let change = *now - end;
    let moved = (*velocity + rate * change) * delta;
    *velocity = (*velocity - rate * moved) * kept;
    // Not `end` itself: the last digit decides below whether it is past the end.
    let next = (*now - change) + (change + moved) * kept;
    // Never past the end.
    if (end - *now > 0.0) == (next > end) {
        *velocity = 0.0;
        *now = end;
    } else {
        *now = next;
    }
    true
}

fn step_vector(
    now: &mut Vector3,
    end: Vector3,
    velocity: &mut Vector3,
    time: f64,
    delta: f64,
) -> bool {
    let left = end - *now;
    if is_zero(left.x) && is_zero(left.y) && is_zero(left.z) {
        *velocity = Vector3::ZERO;
        *now = end;
        return false;
    }
    let (rate, kept) = damping(time, delta);
    let change = *now - end;
    let moved = (*velocity + change * rate) * delta;
    *velocity = (*velocity - moved * rate) * kept;
    // It can go past the end and come back. The library means to stop it there, as `step` does, but it looks at the
    // place it has just written and not at the one before.
    *now = (*now - change) + (change + moved) * kept;
    true
}

/// How fast the way to the end closes, and how much of the speed is left after `delta`.
fn damping(time: f64, delta: f64) -> (f64, f64) {
    let rate = 2.0 / time.max(0.0001);
    let x = rate * delta;
    (rate, 1.0 / (1.0 + x + 0.48 * x * x + 0.235 * x * x * x))
}
