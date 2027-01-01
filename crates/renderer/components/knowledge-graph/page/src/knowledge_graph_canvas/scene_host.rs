//! The map's camera: where it looks at first, how it flies, and when a frame is needed. `useKnowledgeGraphScene.ts`
//! without its page, which is in [`crate::knowledge_graph_canvas::use_knowledge_graph_scene`].
//!
//! Frames are drawn only while something moves. Live terminals share the page, and a loop that never stops would take
//! their time.

use std::collections::BTreeSet;

use kangentic_graph_view::controls::{Area, Controls, Event};
use kangentic_graph_view::math::Vector3;
use kangentic_graph_view::web::Input;

use crate::knowledge_graph_canvas::knowledge_graph_scene::{
    Framing, KnowledgeGraphScene, ViewportInsets, WORLD_SIZE, default_view_direction,
    describe_viewport, fit_default_view,
};

/// So near that one can fly into a region.
const MIN_DISTANCE: f64 = 1.0;
const MAX_DISTANCE: f64 = WORLD_SIZE * 6.0;
/// What the keys fly in a second.
const FLY_SPEED: f64 = WORLD_SIZE * 0.55;
/// How much around a single node a fly shows, as a share of the map.
const FLY_MIN_RADIUS: f64 = 0.12;

/// The camera, as the last scene left it.
#[derive(Debug, Clone, PartialEq)]
pub struct RememberedCamera {
    /// Whose map it was: the open project.
    pub key: Option<String>,
    /// Which map it was.
    pub signature: String,
    pub position: Vector3,
    pub target: Vector3,
    /// Whether nobody had moved it. The next map is then shown whole again.
    pub view_was_default: bool,
}

/// The canvas now, in pixels of the page.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pane {
    pub width: f64,
    pub height: f64,
    pub device_pixel_ratio: f64,
}

/// What is held down beside a key.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Modifiers {
    pub ctrl: bool,
    pub meta: bool,
    pub alt: bool,
}

/// What the component gives the camera with each drawing.
#[derive(Debug, Clone, PartialEq)]
pub struct ViewInputs {
    /// What the panels cover.
    pub insets: ViewportInsets,
    /// What the filters left on the map, or `None` for all of it. The first view shows these. What a search found is
    /// not this: the camera flies there and comes back.
    pub framing_indices: Option<Vec<usize>>,
    /// How many projects' maps wide this one is.
    pub world_extent: f64,
    /// Whose map this is. A camera from another project is never flown from.
    pub camera_memory_key: Option<String>,
}

struct Live {
    scene: KnowledgeGraphScene,
    controls: Controls,
    /// Of this map. By the time it goes, the inputs have the next one's.
    key: Option<String>,
    signature: String,
    fitted: (f64, f64),
}

/// One canvas's camera, through all the maps it shows.
pub struct SceneHost {
    inputs: ViewInputs,
    live: Option<Live>,
    /// The camera is where we put it. Then another size of the canvas gives another view, and else it stays where the
    /// person flew it.
    view_is_default: bool,
    /// The scene began where the last one was, so its first view is a fly too.
    fly_on_arrival: bool,
    /// The panels were measured once. A later change of theirs moves nothing, or every opened detail would.
    aimed: bool,
    /// What a drag turns around, when that is a node and not the map.
    orbit_anchor: Option<Vector3>,
    framing_center: Option<Vector3>,
    /// The camera still moves, and turns around another place once it stops.
    orbit_waits: bool,
    held_keys: BTreeSet<char>,
    is_running: bool,
    previous_time: f64,
}

impl SceneHost {
    #[must_use]
    pub const fn new(inputs: ViewInputs) -> Self {
        Self {
            inputs,
            live: None,
            view_is_default: false,
            fly_on_arrival: false,
            aimed: false,
            orbit_anchor: None,
            framing_center: None,
            orbit_waits: false,
            held_keys: BTreeSet::new(),
            is_running: false,
            previous_time: 0.0,
        }
    }

    /// The newest inputs. They count from the next view on.
    pub fn set_inputs(&mut self, inputs: ViewInputs) {
        self.inputs = inputs;
    }

    pub fn follow_extent(&mut self) {
        if let Some(live) = &mut self.live {
            live.controls.max_distance = MAX_DISTANCE * self.inputs.world_extent;
        }
    }

    #[must_use]
    pub fn scene(&self) -> Option<&KnowledgeGraphScene> {
        self.live.as_ref().map(|live| &live.scene)
    }

    pub fn scene_mut(&mut self) -> Option<&mut KnowledgeGraphScene> {
        self.live.as_mut().map(|live| &mut live.scene)
    }

    /// Whether [`Self::step`] has to be called before the next frame.
    #[must_use]
    pub const fn is_running(&self) -> bool {
        self.is_running
    }

    /// Asks for a frame. While they run, that changes nothing.
    pub const fn request_render(&mut self, now: f64) {
        if !self.is_running {
            self.is_running = true;
            self.previous_time = now;
        }
    }

    /// Shows another map. `remembered` is what [`Self::leave`] gave for the last one.
    pub fn arrive(
        &mut self,
        scene: KnowledgeGraphScene,
        signature: &str,
        remembered: Option<&RememberedCamera>,
        pane: Pane,
        is_mac: bool,
        now: f64,
    ) {
        let mut scene = scene;
        self.orbit_anchor = None;
        self.orbit_waits = false;

        let mut controls = Controls::new(&mut scene.camera, Area::default());
        controls.min_distance = MIN_DISTANCE;
        controls.max_distance = MAX_DISTANCE * self.inputs.world_extent;
        controls.smooth_time = 0.18;
        controls.dragging_smooth_time = 0.1;
        controls.dolly_to_cursor = true;
        controls.is_mac = is_mac;

        // The view is fitted to the camera's shape, so the size comes first.
        scene.set_size(
            pane.width,
            pane.height,
            pane.device_pixel_ratio,
            &self.inputs.insets,
        );
        let key = self.inputs.camera_memory_key.clone();
        let remembered = remembered.filter(|remembered| remembered.key == key);
        if let Some(remembered) = remembered {
            controls.set_look_at(remembered.position, remembered.target, false);
        }
        self.live = Some(Live {
            scene,
            controls,
            key,
            signature: signature.to_owned(),
            fitted: (pane.width.round(), pane.height.round()),
        });
        // A new map inside an open graph is flown to and never cut to. The same map again takes its place back.
        self.fly_on_arrival =
            remembered.is_some_and(|remembered| remembered.signature != signature);
        if remembered.is_none_or(|remembered| remembered.view_was_default) {
            self.apply_default_view(self.fly_on_arrival, pane, now);
        } else {
            self.view_is_default = false;
        }
        self.request_render(now);
    }

    /// Ends the map, and gives its scene and where the next one flies from.
    pub fn leave(&mut self) -> Option<(KnowledgeGraphScene, RememberedCamera)> {
        self.is_running = false;
        self.orbit_waits = false;
        let live = self.live.take()?;
        let remembered = RememberedCamera {
            key: live.key,
            signature: live.signature,
            position: live.controls.position(),
            target: live.controls.target(),
            view_was_default: self.view_is_default,
        };
        Some((live.scene, remembered))
    }

    /// Moves everything on by the time since the last frame, and draws it. `on_frame` runs between the two, for what the
    /// page shows above the map.
    pub fn step(&mut self, now: f64, on_frame: impl FnOnce(&KnowledgeGraphScene)) {
        if self.live.is_none() {
            self.is_running = false;
            return;
        }
        // After a long pause the camera would jump.
        let delta = ((now - self.previous_time) / 1000.0).min(0.1);
        self.previous_time = now;

        let is_flying = self.fly_by_keys(delta);
        let Self {
            live: Some(live),
            orbit_waits,
            orbit_anchor,
            framing_center,
            ..
        } = self
        else {
            return;
        };
        let point = orbit_anchor.or(*framing_center);
        let has_moved = live
            .controls
            .update(&mut live.scene.camera, delta, |controls, camera| {
                if std::mem::take(orbit_waits)
                    && let Some(point) = point
                {
                    controls.update(camera, 0.0, |_, _| {});
                    controls.set_orbit_point(camera, point);
                }
            });
        on_frame(&live.scene);
        let is_easing = live.scene.render_frame(now);
        // What the camera told of asks for frames, and they run.
        live.controls.take_events();
        self.is_running = is_flying || has_moved || is_easing;
    }

    /// Both by the camera's own sides, so one flies through the map and is not held by a center.
    fn fly_by_keys(&mut self, delta: f64) -> bool {
        let Some(live) = &mut self.live else {
            return false;
        };
        let step = FLY_SPEED * delta;
        let camera = &mut live.scene.camera;
        for (key, ahead, right, down) in [
            ('w', step, 0.0, 0.0),
            ('s', -step, 0.0, 0.0),
            ('a', 0.0, -step, 0.0),
            ('d', 0.0, step, 0.0),
            ('q', 0.0, 0.0, -step),
            ('e', 0.0, 0.0, step),
        ] {
            if !self.held_keys.contains(&key) {
                continue;
            }
            if matches!(key, 'w' | 's') {
                live.controls.forward(camera, ahead, false);
            } else {
                live.controls.truck(camera, right, down, false);
            }
        }
        !self.held_keys.is_empty()
    }

    /// Whether the key flies. `key` is the event's.
    pub fn key_down(&mut self, key: &str, held: Modifiers, now: f64) -> bool {
        // A shortcut. On a Mac a letter that goes up while Cmd is held is not even told.
        if held != Modifiers::default() {
            return false;
        }
        let Some(key) = fly_key(key) else {
            return false;
        };
        self.held_keys.insert(key);
        self.request_render(now);
        true
    }

    pub fn key_up(&mut self, key: &str) {
        if let Some(key) = fly_key(key) {
            self.held_keys.remove(&key);
        }
    }

    /// The canvas lost the keyboard, and hears of no key that goes up.
    pub fn let_keys_go(&mut self) {
        self.held_keys.clear();
    }

    /// The pointer or the wheel. Answers whether a pointer is down.
    pub fn input(&mut self, input: Input, now: f64) -> bool {
        let Some(live) = &mut self.live else {
            return false;
        };
        let mut wakes = false;
        let mut takes_over = false;
        match input {
            Input::Down(pointer, area) => {
                live.controls.pointer_down(pointer, area);
                wakes = true;
            }
            Input::Move(pointer) => live.controls.pointer_move(&mut live.scene.camera, pointer),
            Input::Up(pointer) => live.controls.pointer_up(pointer),
            Input::Wheel(wheel, area) => {
                live.controls.wheel(wheel, area);
                takes_over = true;
            }
        }
        for event in live.controls.take_events() {
            match event {
                // Only the person starts one. Our own flies tell of a move and not of this.
                Event::ControlStart => takes_over = true,
                Event::Control | Event::TransitionStart => wakes = true,
                Event::ControlEnd => {}
            }
        }
        let is_held = live.controls.is_held();
        if takes_over {
            self.view_is_default = false;
        }
        if takes_over || wakes {
            self.request_render(now);
        }
        is_held
    }

    /// The canvas has another size, `width` by `height` with their fractions. It is also told of the first one.
    pub fn resized(&mut self, width: f64, height: f64, pane: Pane, now: f64) {
        let insets = self.inputs.insets;
        let Some(live) = &mut self.live else {
            return;
        };
        let size = (width.round(), height.round());
        let is_other = size != live.fitted;
        live.fitted = size;
        live.scene
            .set_size(width, height, pane.device_pixel_ratio, &insets);
        // At once and not as a fly: a window that is dragged larger tells this with every frame.
        if self.view_is_default {
            self.apply_default_view(!is_other && self.fly_on_arrival, pane, now);
        }
        self.request_render(now);
    }

    /// The panels were measured. Only the first time matters here, and later ones count with the next view.
    pub fn aim(&mut self, pane: Pane, now: f64) {
        let insets = self.inputs.insets;
        let Some(live) = &mut self.live else {
            return;
        };
        if self.aimed {
            return;
        }
        self.aimed = true;
        live.scene
            .set_size(pane.width, pane.height, pane.device_pixel_ratio, &insets);
        if self.view_is_default {
            self.apply_default_view(self.fly_on_arrival, pane, now);
        }
        self.request_render(now);
    }

    /// Moves no pixel, and a drag then turns around another place.
    fn apply_orbit_point(&mut self, now: f64) {
        let Some(point) = self.orbit_anchor.or(self.framing_center) else {
            return;
        };
        let Some(live) = &mut self.live else {
            return;
        };
        let camera = &mut live.scene.camera;
        // It reads the camera's place, which only this brings up to date.
        live.controls.update(camera, 0.0, |_, _| {});
        live.controls.set_orbit_point(camera, point);
        live.controls.take_events();
        self.request_render(now);
    }

    /// The whole map, or what the filters left of it, as large as the free part of the canvas allows.
    fn apply_default_view(&mut self, animate: bool, pane: Pane, now: f64) {
        let insets = self.inputs.insets;
        let Some(live) = &mut self.live else {
            return;
        };
        // The panels may have changed since the camera was last told of them.
        live.scene
            .set_size(pane.width, pane.height, pane.device_pixel_ratio, &insets);
        let viewport = describe_viewport(pane.width, pane.height, &insets);
        let positions = live.scene.positions();
        let scope = self.inputs.framing_indices.as_deref().unwrap_or_default();
        let subset = places_of(positions, scope);
        let framed = if subset.is_empty() {
            positions
        } else {
            &subset
        };
        let framing = fit_default_view(framed, live.scene.camera.fov, &viewport, None)
            .unwrap_or_else(|| Framing {
                center: Vector3::ZERO,
                direction: default_view_direction(),
                distance: WORLD_SIZE * 1.6,
            });
        look_from(&mut live.controls, &framing, framing.distance, animate);
        live.controls.take_events();
        self.framing_center = Some(framing.center);
        self.view_is_default = true;
        // The view has its own center now. Not while it flies there.
        if !animate && self.orbit_anchor.is_some() {
            self.apply_orbit_point(now);
        }
        self.request_render(now);
    }

    /// Flies back to the whole map, and turns around its middle again.
    pub fn reset_view(&mut self, pane: Pane, now: f64) {
        self.orbit_anchor = None;
        self.orbit_waits = false;
        self.apply_default_view(true, pane, now);
    }

    /// A drag turns around this node from now on, or around the map with `None`.
    pub fn set_orbit_anchor(&mut self, index: Option<usize>, now: f64) {
        let Some(live) = &self.live else {
            return;
        };
        let position = index
            .and_then(|index| live.scene.positions().get(index))
            .copied();
        if position.is_none() && self.orbit_anchor.is_none() {
            return;
        }
        self.orbit_anchor = position;
        self.orbit_waits = live.controls.is_active();
        if !self.orbit_waits {
            self.apply_orbit_point(now);
        }
    }

    /// Flies to these nodes, from the side the camera is on. With none of them it stays where it is.
    pub fn frame_nodes(&mut self, indices: &[usize], pane: Pane, now: f64) {
        let Some(live) = &mut self.live else {
            return;
        };
        let points = places_of(live.scene.positions(), indices);
        let viewport = describe_viewport(pane.width, pane.height, &self.inputs.insets);
        let from_target = live.controls.position() - live.controls.target();
        let direction = if from_target.length_squared() < 1e-6 {
            default_view_direction()
        } else {
            from_target.normalized()
        };
        let fov = live.scene.camera.fov;
        let Some(framing) = fit_default_view(&points, fov, &viewport, Some(direction)) else {
            return;
        };

        // A single node has no size, so this shows some of what is around it.
        let half_fov = kangentic_graph_view::camera::half_tangent(fov);
        let half_angle = (half_fov * viewport.safe_fraction_y)
            .min(half_fov * viewport.aspect.max(0.0001) * viewport.safe_fraction_x)
            .atan();
        let distance = framing
            .distance
            .max((WORLD_SIZE * FLY_MIN_RADIUS) / half_angle.sin());

        self.view_is_default = false;
        self.orbit_anchor = None;
        self.orbit_waits = false;
        look_from(&mut live.controls, &framing, distance, true);
        live.controls.take_events();
        self.request_render(now);
    }
}

fn look_from(controls: &mut Controls, framing: &Framing, distance: f64, animate: bool) {
    controls.set_look_at(
        framing.center + framing.direction * distance,
        framing.center,
        animate,
    );
}

fn places_of(positions: &[Vector3], indices: &[usize]) -> Vec<Vector3> {
    indices
        .iter()
        .filter_map(|&index| positions.get(index))
        .copied()
        .collect()
}

fn fly_key(key: &str) -> Option<char> {
    let mut letters = key.chars();
    let letter = letters.next()?.to_ascii_lowercase();
    (letters.next().is_none() && "wasdqe".contains(letter)).then_some(letter)
}
