//! Fingers on the page, and the glide after a flick.
//!
//! A finger only scrolls. A tap does nothing, not even give the terminal the keyboard, as in xterm: it stops
//! the browser from making a click of it.
//!
//! Follows `browser/scrollable/touch.ts` of xterm.js.
//! Copyright (c) Microsoft Corporation, The xterm.js authors. MIT License.

/// What a glide loses, in pixels per millisecond for each millisecond.
const FRICTION: f64 = 0.005;
/// A finger that went less far than this did not flick.
const NEAR: f64 = 30.0;
/// The speed of a flick comes from this many of its last places.
const PLACES: usize = 4;

/// Where a finger is, in CSS pixels.
#[derive(Clone, Copy, Debug)]
pub struct Touch {
    /// `Touch.identifier`.
    pub id: i32,
    pub x: f64,
    pub y: f64,
}

#[derive(Debug)]
struct Finger {
    id: i32,
    is_on_text: bool,
    start: (f64, f64),
    /// Time, x and y, the oldest first.
    places: Vec<(f64, f64, f64)>,
}

#[derive(Clone, Copy, Debug)]
struct Glide {
    time: f64,
    /// In pixels per millisecond.
    speed: f64,
    direction: f64,
}

impl Finger {
    fn glide(&self, time: f64) -> Option<Glide> {
        let (first, last) = (self.places.first()?, self.places.last()?);
        let is_near = (self.start.0 - last.1).abs() < NEAR && (self.start.1 - last.2).abs() < NEAR;
        if is_near || !self.is_on_text {
            return None;
        }
        let distance = last.2 - first.2;
        let speed = distance.abs() / (last.0 - first.0);
        // Two places at the same moment give no speed. The original would glide on without an end.
        speed.is_finite().then_some(Glide {
            time,
            speed,
            direction: if distance > 0.0 { 1.0 } else { -1.0 },
        })
    }
}

/// Every finger on the page, because a second one anywhere stops a glide.
#[derive(Debug, Default)]
pub struct Touches {
    fingers: Vec<Finger>,
    glide: Option<Glide>,
}

impl Touches {
    pub(crate) const fn stop_glide(&mut self) {
        self.glide = None;
    }

    pub(crate) const fn is_gliding(&self) -> bool {
        self.glide.is_some()
    }

    pub(crate) fn start(&mut self, touch: Touch, time: f64, is_on_text: bool) {
        self.fingers.retain(|finger| finger.id != touch.id);
        self.fingers.push(Finger {
            id: touch.id,
            is_on_text,
            start: (touch.x, touch.y),
            places: vec![(time, touch.x, touch.y)],
        });
    }

    /// How far down a finger that began on the text went.
    pub(crate) fn follow(&mut self, touch: Touch, time: f64) -> Option<f64> {
        let finger = self
            .fingers
            .iter_mut()
            .find(|finger| finger.id == touch.id)?;
        let before = finger.places.last()?.2;
        if finger.places.len() == PLACES {
            finger.places.remove(0);
        }
        finger.places.push((time, touch.x, touch.y));
        finger.is_on_text.then_some(touch.y - before)
    }

    /// Fingers that went up together. Returns whether one of them began on the text.
    pub(crate) fn end(&mut self, ids: &[i32], time: f64) -> bool {
        let is_alone = self.fingers.len() == 1;
        let mut was_on_text = false;
        for id in ids {
            if let Some(place) = self.fingers.iter().position(|finger| finger.id == *id) {
                let finger = self.fingers.remove(place);
                was_on_text |= finger.is_on_text;
                if is_alone {
                    self.glide = finger.glide(time);
                }
            }
        }
        was_on_text
    }

    /// How far down the glide goes until now. Its last step goes nowhere, but it is one.
    pub(crate) fn glide(&mut self, time: f64) -> Option<f64> {
        let glide = self.glide.as_mut()?;
        let passed = time - glide.time;
        glide.time = time;
        glide.speed -= FRICTION * passed;
        if glide.speed > 0.0 {
            return Some(glide.direction * glide.speed * passed);
        }
        self.glide = None;
        Some(0.0)
    }
}
