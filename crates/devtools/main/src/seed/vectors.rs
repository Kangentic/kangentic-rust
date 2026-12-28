//! Vectors that look like a real index: groups of conversations around a few subjects, all of them somewhat
//! alike, because real texts are too.

use std::f64::consts::PI;

/// How far a conversation is from the middle of its subject.
pub(crate) const CLUSTER_NOISE: f64 = 0.55;
/// How far a piece is from the middle of its conversation. Below the other, or the subjects blur.
pub(crate) const CHUNK_NOISE: f64 = 0.35;
/// How much of its direction every subject has in common with the others.
const CORPUS_DIRECTION_WEIGHT: f64 = 0.7;
/// How many of the newest chunks a seed leaves for the embedding, so that there is something to watch.
pub(crate) const EMBEDDING_BACKLOG_CHUNKS: usize = 1000;

/// `pendingChunkCounts(chunkCountsNewestFirst, backlog)`: the newest conversation waits first.
pub(crate) fn pending_chunk_counts(newest_first: &[usize], backlog: usize) -> Vec<usize> {
    let mut left = backlog;
    let take = |chunks: &usize| {
        let pending = left.min(*chunks);
        left -= pending;
        pending
    };
    newest_first.iter().map(take).collect()
}

/// `createSeededRandom(seed)`: the same numbers on every run.
pub(crate) struct SeededRandom(u32);

impl SeededRandom {
    pub(crate) fn new(seed: u32) -> Self {
        Self(if seed == 0 { 0x9e37_79b9 } else { seed })
    }

    pub(crate) fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        f64::from(self.0) / 4_294_967_296.0
    }
}

/// The logarithm and the cosine are those V8 has, so that the vectors are the original's to the last bit.
fn gaussian(random: &mut SeededRandom) -> f64 {
    let first = random.next().max(1e-9);
    let second = random.next();
    (-2.0 * libm::log(first)).sqrt() * libm::cos(2.0 * PI * second)
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "a Float32Array rounds what it is given"
)]
fn single(value: f64) -> f32 {
    value as f32
}

/// A count as the number JavaScript has for it.
#[expect(
    clippy::cast_precision_loss,
    reason = "a vector has a few hundred parts"
)]
fn float(count: usize) -> f64 {
    count as f64
}

fn normalized(mut vector: Vec<f32>) -> Vec<f32> {
    let mut squared = 0.0;
    for part in &vector {
        squared += f64::from(*part) * f64::from(*part);
    }
    let length = squared.sqrt();
    let length = if length == 0.0 { 1.0 } else { length };
    for part in &mut vector {
        *part = single(f64::from(*part) / length);
    }
    vector
}

/// `randomUnitVector(dimensions, random)`
pub(crate) fn random_unit_vector(dimensions: usize, random: &mut SeededRandom) -> Vec<f32> {
    normalized((0..dimensions).map(|_| single(gaussian(random))).collect())
}

/// `jitterUnitVector(base, scale, random)`: `scale` is the length of what is added, whatever the dimensions.
pub(crate) fn jitter_unit_vector(base: &[f32], scale: f64, random: &mut SeededRandom) -> Vec<f32> {
    let per_part = scale / float(base.len()).sqrt();
    let jittered = base
        .iter()
        .map(|part| single(f64::from(*part) + gaussian(random) * per_part));
    normalized(jittered.collect())
}

/// `buildClusterCentroids(clusterCount, dimensions, random)`: the middle of each subject.
pub(crate) fn cluster_centroids(
    clusters: usize,
    dimensions: usize,
    random: &mut SeededRandom,
) -> Vec<Vec<f32>> {
    let shared = random_unit_vector(dimensions, random);
    let centroid = |_| {
        let own = random_unit_vector(dimensions, random);
        let parts = shared.iter().zip(own).map(|(shared, own)| {
            let own = f64::from(own) * (1.0 - CORPUS_DIRECTION_WEIGHT);
            single(f64::from(*shared) * CORPUS_DIRECTION_WEIGHT + own)
        });
        normalized(parts.collect())
    };
    (0..clusters).map(centroid).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::load;

    #[test]
    fn makes_the_vectors_of_the_original() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "seed-vectors") {
            let mut random = SeededRandom::new(case.argument(0));
            let dimensions: usize = case.argument(1);
            let numbers = [random.next(), random.next(), random.next()];
            let centroids = cluster_centroids(2, dimensions, &mut random);
            let document = jitter_unit_vector(&centroids[1], CLUSTER_NOISE, &mut random);
            let chunk = jitter_unit_vector(&document, CHUNK_NOISE, &mut random);
            // As the text of the double each one is, which is how a recording holds it.
            let double = |vector: &Vec<f32>| -> Vec<f64> {
                vector.iter().map(|part| (*part).into()).collect()
            };
            let centroids: Vec<_> = centroids.iter().map(double).collect();
            case.assert_returns(&(numbers, centroids, double(&document), double(&chunk)));
        }
    }

    #[test]
    fn leaves_the_newest_chunks_waiting() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "pending-chunk-counts") {
            let counts: Vec<usize> = case.argument(0);
            case.assert_returns(&pending_chunk_counts(&counts, case.argument(1)));
        }
    }
}
