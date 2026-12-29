//! Which pixels of two pictures differ to the eye: the `pixelmatch` package, 8.0, as the Diff mode calls it. That is
//! with a threshold of 0.1, a mask as the result, and smoothed edges left out of it.
//!
//! ISC License. Copyright (c) 2025, Mapbox. Permission to use, copy, modify, and/or distribute this software for any
//! purpose with or without fee is hereby granted, provided that the above copyright notice and this permission notice
//! appear in all copies. The software is provided "as is" and the author disclaims all warranties with regard to this
//! software.

/// Red, green, blue and how solid it is.
pub type Pixel = [u8; 4];

/// The largest distance that still counts as equal. Black and white are 1 apart.
const THRESHOLD: f64 = 0.1;

const CUBE_ROOTS: usize = 4096;
/// Below this the curve is too steep to read between two entries.
const CUBE_ROOTS_EXACT: usize = 8;

const CACHE_BITS: u32 = 12;
/// The fraction of the golden ratio, which spreads numbers that are close to each other.
const SPREAD: u32 = 0x9e37_79b1;

const TOE_K1: f64 = 0.206;
const TOE_K2: f64 = 0.03;
const TOE_K3: f64 = (1.0 + TOE_K1) / (1.0 + TOE_K2);

/// Two pictures of one size.
#[derive(Clone, Copy)]
pub struct Pair<'data> {
    pub first: &'data [Pixel],
    pub second: &'data [Pixel],
    pub width: usize,
    pub height: usize,
}

/// A color as the eye takes it: the cube roots of what its three cones get, and how light it is.
#[derive(Debug, Clone, Copy, Default)]
struct Seen {
    long: f64,
    medium: f64,
    short: f64,
    lightness: f64,
}

/// The tables a comparison reads, and the colors it has worked out.
pub struct PixelMatch {
    linear: Vec<f64>,
    cube_roots: Vec<f64>,
    /// By a hash of the color. The number is the color.
    seen: Vec<(u32, Seen)>,
}

impl Default for PixelMatch {
    fn default() -> Self {
        let mut linear: Vec<f64> = (0..=255_u8)
            .map(|value| {
                let value = f64::from(value) / 255.0;
                if value <= 0.04045 {
                    value / 12.92
                } else {
                    ((value + 0.055) / 1.055).powf(2.4)
                }
            })
            .collect();
        linear.push(linear[255]);
        #[expect(clippy::cast_precision_loss, reason = "a small whole number")]
        let root = |index: usize| (index as f64 / CUBE_ROOTS as f64).cbrt();
        Self {
            linear,
            cube_roots: (0..=CUBE_ROOTS + 1).map(root).collect(),
            seen: vec![(0, Seen::default()); 1 << CACHE_BITS],
        }
    }
}

/// Reads a table between two entries.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "a place in a table, which is small and not below zero"
)]
fn between(table: &[f64], place: f64) -> f64 {
    let index = place as usize;
    table[index] + (table[index + 1] - table[index]) * (place - index as f64)
}

impl PixelMatch {
    /// Tells `found` the place of each pixel in this row that differs. Only what `is_compared` can.
    pub fn row(
        &mut self,
        pair: Pair,
        row: usize,
        is_compared: impl Fn(usize) -> bool,
        mut found: impl FnMut(usize),
    ) {
        for column in 0..pair.width {
            let place = row * pair.width + column;
            let (first, second) = (pair.first[place], pair.second[place]);
            if first == second || !is_compared(column) || !self.differs(first, second, place) {
                continue;
            }
            let flipped = Pair {
                first: pair.second,
                second: pair.first,
                ..pair
            };
            if !is_smoothed(pair, column, row) && !is_smoothed(flipped, column, row) {
                found(place);
            }
        }
    }

    /// `colorDelta`. Only whether it is over the threshold, as nothing here asks which of the two is darker.
    fn differs(&mut self, first: Pixel, second: Pixel, place: usize) -> bool {
        let (first, second) = if first[3] == 255 && second[3] == 255 {
            (self.solid(first), self.solid(second))
        } else {
            let ground = ground_at(place);
            (
                self.on_ground(first, ground),
                self.on_ground(second, ground),
            )
        };
        let rest = THRESHOLD - (first.lightness - second.lightness).abs();
        if rest < 0.0 {
            return true;
        }
        let long = first.long - second.long;
        let medium = first.medium - second.medium;
        let short = first.short - second.short;
        let green_red = 1.977_998_495_1 * long - 2.428_592_205_0 * medium + 0.450_593_709_9 * short;
        let blue_yellow =
            0.025_904_037_1 * long + 0.782_771_766_2 * medium - 0.808_675_766_0 * short;
        green_red * green_red + blue_yellow * blue_yellow > rest * rest
    }

    fn solid(&mut self, [red, green, blue, _]: Pixel) -> Seen {
        let color = u32::from_be_bytes([0, red, green, blue]);
        let slot = (color.wrapping_mul(SPREAD) >> (32 - CACHE_BITS)) as usize;
        let (kept, seen) = self.seen[slot];
        // An empty slot is black, and what it holds is how black is seen.
        if kept == color {
            return seen;
        }
        let seen = self.see([red, green, blue].map(|value| self.linear[usize::from(value)]));
        self.seen[slot] = (color, seen);
        seen
    }

    fn on_ground(&self, [red, green, blue, solid]: Pixel, ground: [f64; 3]) -> Seen {
        let solid = f64::from(solid);
        let blend =
            |value: u8, ground: f64| (f64::from(value) * solid + ground * (255.0 - solid)) / 255.0;
        let blended = [
            blend(red, ground[0]),
            blend(green, ground[1]),
            blend(blue, ground[2]),
        ];
        self.see(blended.map(|value| between(&self.linear, value)))
    }

    fn see(&self, [red, green, blue]: [f64; 3]) -> Seen {
        let long = 0.412_221_470_8 * red + 0.536_332_536_3 * green + 0.051_445_992_9 * blue;
        let medium = 0.211_903_498_2 * red + 0.680_699_545_1 * green + 0.107_396_956_6 * blue;
        let short = 0.088_302_461_9 * red + 0.281_718_837_6 * green + 0.629_978_700_5 * blue;
        let [long, medium, short] = [long, medium, short].map(|value| self.cube_root(value));
        let light = 0.210_454_255_3 * long + 0.793_617_785_0 * medium - 0.004_072_046_8 * short;
        let toe = TOE_K3 * light - TOE_K1;
        Seen {
            long,
            medium,
            short,
            lightness: 0.5 * (toe + (toe * toe + 4.0 * TOE_K2 * TOE_K3 * light).sqrt()),
        }
    }

    #[expect(clippy::cast_precision_loss, reason = "small whole numbers")]
    fn cube_root(&self, value: f64) -> f64 {
        let place = value * CUBE_ROOTS as f64;
        if place < CUBE_ROOTS_EXACT as f64 {
            value.cbrt()
        } else {
            between(&self.cube_roots, place)
        }
    }
}

/// What a see-through pixel is laid on: one of eight colors, by its place.
#[expect(
    clippy::cast_possible_truncation,
    reason = "the original counts pixels in 32 bits"
)]
fn ground_at(place: usize) -> [f64; 3] {
    let hash = (place as u32).wrapping_mul(SPREAD);
    [31, 30, 29].map(|bit| 48.0 + 159.0 * f64::from((hash >> bit) & 1))
}

/// The places around one, a column after the other, and whether it lies at an edge of the picture.
fn around(pair: Pair, column: usize, row: usize) -> (impl Iterator<Item = (usize, usize)>, bool) {
    let left = column.saturating_sub(1);
    let top = row.saturating_sub(1);
    let right = (column + 1).min(pair.width - 1);
    let bottom = (row + 1).min(pair.height - 1);
    let places = (left..=right).flat_map(move |x| (top..=bottom).map(move |y| (x, y)));
    let is_at_edge = column == left || column == right || row == top || row == bottom;
    (
        places.filter(move |place| *place != (column, row)),
        is_at_edge,
    )
}

/// `antialiased`: whether a pixel of the first picture looks like a smoothed edge. After "Anti-aliased Pixel and
/// Intensity Slope Detector" by V. Vysniauskas, 2009.
fn is_smoothed(pair: Pair, column: usize, row: usize) -> bool {
    let center = pair.first[row * pair.width + column];
    let (places, is_at_edge) = around(pair, column, row);
    let mut equal = u8::from(is_at_edge);
    let (mut darkest, mut brightest) = ((0.0, (0, 0)), (0.0, (0, 0)));
    for (x, y) in places {
        let delta = brightness_delta(center, pair.first[y * pair.width + x]);
        if delta == 0.0 {
            equal += 1;
            if equal > 2 {
                return false;
            }
        } else if delta < darkest.0 {
            darkest = (delta, (x, y));
        } else if delta > brightest.0 {
            brightest = (delta, (x, y));
        }
    }
    if darkest.0 == 0.0 || brightest.0 == 0.0 {
        return false;
    }
    [darkest.1, brightest.1].into_iter().any(|(x, y)| {
        has_many_siblings(pair, pair.first, x, y) && has_many_siblings(pair, pair.second, x, y)
    })
}

/// Whether more than two pixels around this one have its color. An edge counts as one.
fn has_many_siblings(pair: Pair, picture: &[Pixel], column: usize, row: usize) -> bool {
    let color = picture[row * pair.width + column];
    let (places, is_at_edge) = around(pair, column, row);
    let same = places
        .filter(|(x, y)| picture[y * pair.width + x] == color)
        .count();
    same + usize::from(is_at_edge) > 2
}

/// How much brighter the first is. A see-through one is laid on white.
fn brightness_delta(first: Pixel, second: Pixel) -> f64 {
    if first == second {
        return 0.0;
    }
    let (first, second) = (first.map(f64::from), second.map(f64::from));
    let solid = first[3] - second[3];
    let is_solid = first[3] == 255.0 && second[3] == 255.0;
    let [red, green, blue] = [0, 1, 2].map(|part| {
        if is_solid {
            first[part] - second[part]
        } else {
            (first[part] * first[3] - second[part] * second[3] - 255.0 * solid) / 255.0
        }
    });
    let delta = red * 0.298_895_31 + green * 0.586_622_47 + blue * 0.114_482_23;
    if delta == 0.0 && !is_solid {
        solid / 2.0
    } else {
        delta
    }
}
