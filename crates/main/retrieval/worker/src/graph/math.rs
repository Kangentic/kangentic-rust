//! From the vectors of the conversations to places on the map (`projection-math.ts`).
//!
//! A place is `f32`, as in the original's typed arrays, and everything between two of them is calculated in `f64`.
//! Rounding at any other point would give another map.

use std::collections::{HashMap, HashSet};

use kangentic_shared_domain::js;

use super::neighbors::NeighborList;
use super::stepwise::Stepwise;

/// The map has three axes.
pub const LAYOUT_COMPONENTS: usize = 3;

/// Adds a vector to a sum. False, and nothing is added, when its width is another or a number of it is not finite.
pub fn add_vector_into(sum: &mut [f64], vector: &[f32]) -> bool {
    if vector.len() != sum.len() || !vector.iter().all(|value| value.is_finite()) {
        return false;
    }
    for (total, value) in sum.iter_mut().zip(vector) {
        *total += f64::from(*value);
    }
    true
}

/// The vectors have no width.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("projection-math: dimensions must be a positive integer, got 0")]
pub struct NoDimensions;

/// The sums of the vectors of each document.
#[derive(Debug, Clone)]
pub struct MeanPool {
    dimensions: usize,
    sums: HashMap<String, (Vec<f64>, i64)>,
}

/// One vector of length 1 for each document, in the order of their keys.
#[derive(Debug, Clone, PartialEq)]
pub struct PooledDocuments {
    pub doc_keys: Vec<String>,
    /// One row after another.
    pub matrix: Vec<f32>,
    pub chunk_counts: Vec<i64>,
}

impl MeanPool {
    /// # Errors
    /// When `dimensions` is 0.
    pub fn new(dimensions: usize) -> Result<Self, NoDimensions> {
        if dimensions == 0 {
            return Err(NoDimensions);
        }
        Ok(Self {
            dimensions,
            sums: HashMap::new(),
        })
    }

    /// Notes the sum of `count` vectors. A sum of another width, or of nothing, is left out.
    pub fn set_document_sum(&mut self, doc_key: String, sum: Vec<f64>, count: i64) {
        if sum.len() == self.dimensions && count > 0 {
            self.sums.insert(doc_key, (sum, count));
        }
    }

    /// The mean of each document, made as long as 1. One without a direction is all zeros.
    #[must_use]
    pub fn finalize(self) -> PooledDocuments {
        let mut documents: Vec<_> = self.sums.into_iter().collect();
        documents.sort_by(|left, right| js::compare_units(&left.0, &right.0));
        let mut pooled = PooledDocuments {
            doc_keys: Vec::with_capacity(documents.len()),
            matrix: Vec::with_capacity(documents.len() * self.dimensions),
            chunk_counts: Vec::with_capacity(documents.len()),
        };
        for (doc_key, (sum, count)) in documents {
            #[expect(clippy::cast_precision_loss, reason = "a count of pieces")]
            let means: Vec<f64> = sum.iter().map(|total| total / count as f64).collect();
            let norm = means
                .iter()
                .fold(0.0, |total, mean| total + mean * mean)
                .sqrt();
            let has_direction = norm > 0.0 && norm.is_finite();
            pooled.matrix.extend(means.iter().map(|mean| {
                if has_direction {
                    narrow(f64::from(narrow(*mean)) / norm)
                } else {
                    0.0
                }
            }));
            pooled.doc_keys.push(doc_key);
            pooled.chunk_counts.push(count);
        }
        pooled
    }
}

/// What a `Float32Array` keeps of a number.
#[expect(
    clippy::cast_possible_truncation,
    reason = "the original rounds here too"
)]
pub(super) const fn narrow(value: f64) -> f32 {
    value as f32
}

/// `Math.floor(count * share)`, for a share from 0 to 1.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    reason = "a share of a count is a count"
)]
fn share_of(count: usize, share: f64) -> usize {
    (count as f64 * share) as usize
}

/// Random numbers that are the same for the same seed.
#[derive(Debug, Clone)]
pub struct SeededRandom(u32);

impl SeededRandom {
    #[must_use]
    pub const fn new(seed: u32) -> Self {
        Self(if seed == 0 { 0x9e37_79b9 } else { seed })
    }

    /// The next one, from 0 up to 1.
    pub fn share(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        f64::from(self.0) / 4_294_967_296.0
    }

    /// One of the rows.
    pub fn row(&mut self, row_count: usize) -> usize {
        share_of(row_count, self.share())
    }
}

/// Moves the map into the box from 0 to 1. The furthest 2% at each end of an axis end up on its edge, so that a few
/// strays do not press all others together. Every axis is scaled alike.
#[must_use]
pub fn fit_layout_to_percentile_box(points: &[f32], components: usize) -> Vec<f32> {
    const LOW: f64 = 0.02;
    const HIGH: f64 = 0.98;
    let row_count = points.len() / components;
    if row_count == 0 {
        return Vec::new();
    }
    let mut extent = 0.0_f64;
    let lower_bounds: Vec<f64> = (0..components)
        .map(|axis| {
            let mut values: Vec<f32> = points
                .iter()
                .skip(axis)
                .step_by(components)
                .copied()
                .collect();
            values.sort_by(f32::total_cmp);
            let low = f64::from(values[share_of(row_count, LOW)]);
            let high = f64::from(values[share_of(row_count, HIGH).min(row_count - 1)]);
            extent = extent.max(high - low);
            low
        })
        .collect();
    if extent <= 0.0 {
        return vec![0.5; points.len()];
    }
    let fit = |(index, value): (usize, &f32)| {
        narrow(((f64::from(*value) - lower_bounds[index % components]) / extent).clamp(0.0, 1.0))
    };
    points.iter().enumerate().map(fit).collect()
}

/// The places a layout starts from.
#[derive(Debug, Clone, Copy)]
pub struct InitialLayout<'points> {
    pub points: &'points [f32],
    pub components: usize,
}

#[derive(Debug, Clone, Copy)]
pub struct LayoutOptions<'points> {
    pub epochs: u32,
    pub negative_samples: u32,
    pub seed: u32,
    pub components: usize,
    pub initial: Option<InitialLayout<'points>>,
}

impl Default for LayoutOptions<'_> {
    fn default() -> Self {
        Self {
            epochs: 200,
            negative_samples: 5,
            seed: 0x5eed_1234,
            components: 2,
            initial: None,
        }
    }
}

const CURVE_A: f64 = 1.577;
const CURVE_B: f64 = 0.895;
const GRADIENT_CLAMP: f64 = 4.0;
const SEEDED_AXIS_JITTER: f64 = 0.1;

struct WeightedEdge {
    source: usize,
    target: usize,
    weight: f64,
}

/// Lays out the rows so that neighbors end up close: they pull each other, and rows picked at random push away. One
/// step is one round over all the edges.
pub struct LayoutSteps {
    positions: Vec<f32>,
    edges: Vec<WeightedEdge>,
    random: SeededRandom,
    row_count: usize,
    components: usize,
    negative_samples: u32,
    epoch: u32,
    epochs: u32,
}

impl LayoutSteps {
    #[must_use]
    pub fn new(lists: &[NeighborList], row_count: usize, options: LayoutOptions<'_>) -> Self {
        let mut random = SeededRandom::new(options.seed);
        let alone = row_count < 2;
        let positions = if alone {
            vec![0.5; row_count * options.components]
        } else {
            first_positions(row_count, &options, &mut random)
        };
        Self {
            positions,
            edges: weighted_edges(lists),
            random,
            row_count,
            components: options.components,
            negative_samples: options.negative_samples,
            epoch: 0,
            // Nothing moves a row that is alone.
            epochs: if alone { 0 } else { options.epochs },
        }
    }

    /// The squared distance of two places. `delta` gets the difference on each axis.
    fn difference(&self, left: usize, right: usize, delta: &mut [f64]) -> f64 {
        let mut squared = 0.0;
        for (axis, difference) in delta.iter_mut().enumerate() {
            *difference =
                f64::from(self.positions[left + axis]) - f64::from(self.positions[right + axis]);
            squared += *difference * *difference;
        }
        squared
    }

    fn shift(&mut self, index: usize, step: f64) {
        self.positions[index] = narrow(f64::from(self.positions[index]) + step);
    }

    fn run_epoch(&mut self) {
        let learning_rate = 1.0 - f64::from(self.epoch) / f64::from(self.epochs);
        let mut delta = vec![0.0; self.components];
        for index in 0..self.edges.len() {
            let WeightedEdge {
                source,
                target,
                weight,
            } = self.edges[index];
            if self.random.share() > weight {
                continue;
            }
            let source_offset = source * self.components;
            let target_offset = target * self.components;
            let squared = self.difference(source_offset, target_offset, &mut delta);
            if squared > 0.0 {
                // `Math.pow` is the platform's own in V8, and so it is here.
                let gradient = (-2.0 * CURVE_A * CURVE_B * squared.powf(CURVE_B - 1.0))
                    / (1.0 + CURVE_A * squared.powf(CURVE_B));
                for (axis, difference) in delta.iter().enumerate() {
                    let step = clamp_gradient(gradient * difference) * learning_rate;
                    self.shift(source_offset + axis, step);
                    self.shift(target_offset + axis, -step);
                }
            }
            for _ in 0..self.negative_samples {
                let other = self.random.row(self.row_count);
                if other == source {
                    continue;
                }
                let squared = self.difference(source_offset, other * self.components, &mut delta);
                let gradient = if squared > 0.0 {
                    (2.0 * CURVE_B) / ((0.001 + squared) * (1.0 + CURVE_A * squared.powf(CURVE_B)))
                } else {
                    GRADIENT_CLAMP
                };
                for (axis, difference) in delta.iter().enumerate() {
                    let step = clamp_gradient(gradient * difference) * learning_rate;
                    self.shift(source_offset + axis, step);
                }
            }
        }
    }
}

impl Stepwise for LayoutSteps {
    type Answer = Vec<f32>;

    fn step(&mut self) -> Option<Vec<f32>> {
        if self.epoch == self.epochs {
            return Some(std::mem::take(&mut self.positions));
        }
        self.run_epoch();
        self.epoch += 1;
        None
    }
}

const fn clamp_gradient(value: f64) -> f64 {
    value.clamp(-GRADIENT_CLAMP, GRADIENT_CLAMP)
}

fn first_positions(
    row_count: usize,
    options: &LayoutOptions<'_>,
    random: &mut SeededRandom,
) -> Vec<f32> {
    let components = options.components;
    let initial = options.initial.filter(|initial| {
        initial.components > 0 && initial.points.len() >= row_count * initial.components
    });
    let Some(initial) = initial else {
        return (0..row_count * components)
            .map(|_| narrow((random.share() - 0.5) * 10.0))
            .collect();
    };
    let mut positions = Vec::with_capacity(row_count * components);
    for row in 0..row_count {
        for axis in 0..components {
            positions.push(if axis < initial.components {
                initial.points[row * initial.components + axis]
            } else {
                narrow((random.share() - 0.5) * SEEDED_AXIS_JITTER)
            });
        }
    }
    positions
}

/// Each pair once. Its weight is how close it is among the neighbors of the row that names it first.
fn weighted_edges(lists: &[NeighborList]) -> Vec<WeightedEdge> {
    let mut seen = HashSet::new();
    let mut edges = Vec::new();
    for list in lists {
        let (Some(strongest), Some(weakest)) = (list.neighbors.first(), list.neighbors.last())
        else {
            continue;
        };
        let range = (strongest.similarity - weakest.similarity).max(1e-6);
        for neighbor in &list.neighbors {
            let source = list.row.min(neighbor.row);
            let target = list.row.max(neighbor.row);
            if seen.insert((source, target)) {
                edges.push(WeightedEdge {
                    source,
                    target,
                    weight: ((neighbor.similarity - weakest.similarity) / range).max(0.05),
                });
            }
        }
    }
    edges
}
