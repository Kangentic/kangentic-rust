//! The regions of the map and their names (`cluster-labels.ts`).

use std::sync::LazyLock;

use indexmap::{IndexMap, IndexSet};
use kangentic_shared_domain::js;
use kangentic_shared_types::{KnowledgeGraphCluster, KnowledgeGraphGranularity};
use regex::Regex;

use super::math::{SeededRandom, narrow};
use super::neighbors::strongest_first;
use super::stepwise::Stepwise;

/// Goes up when the same map would get other names, so that stored ones are made again.
pub const LABELLER_VERSION: i64 = 3;

const FUNCTION_WORDS: &[&str] = &[
    "a", "an", "the", "and", "or", "but", "if", "then", "else", "for", "of", "to", "in", "on",
    "at", "by", "with", "from", "as", "is", "are", "was", "were", "be", "been", "it", "its",
    "this", "that", "these", "those", "we", "i", "you", "they", "not", "no", "do", "does", "did",
    "can", "will", "should", "would", "when", "while", "into", "out", "up", "down", "over",
    "under", "via", "per", "only", "just", "still", "now", "also", "more", "most", "some", "any",
    "each", "every", "than", "after", "before", "again", "back", "around", "through", "without",
    "within", "across", "about", "between", "during", "against", "because", "where", "their",
    "them", "our", "your", "his", "her", "what", "which", "who", "whose", "how", "why", "whether",
    "there", "here", "until", "once", "upon", "being", "toward", "towards",
];
const GENERIC_TERMS: &[&str] = &[
    "fix",
    "fixes",
    "fixed",
    "add",
    "adds",
    "added",
    "update",
    "updates",
    "updated",
    "make",
    "made",
    "use",
    "uses",
    "used",
    "new",
    "change",
    "changes",
    "changed",
    "remove",
    "removed",
    "support",
    "task",
    "dev",
    "seed",
    "untitled",
    "conversation",
    "conversations",
    "work",
    "get",
    "gets",
    "set",
    "sets",
    "show",
    "shows",
    "move",
    "moves",
    "keep",
    "keeps",
    "read",
    "reads",
    "stop",
    "stops",
    "let",
    "lets",
    "give",
    "gives",
    "run",
    "runs",
];
/// Words nearly every summary has.
pub const SUMMARY_FILLER: &[&str] = &[
    "adding",
    "added",
    "adds",
    "covering",
    "covers",
    "tests",
    "test",
    "testing",
    "two",
    "three",
    "bugs",
    "bug",
    "shipped",
    "ships",
    "ship",
    "landed",
    "merged",
    "app",
    "code",
    "files",
    "file",
    "ended",
    "end",
    "ending",
    "set",
    "out",
    "instead",
    "making",
    "using",
    "replacing",
    "replaced",
    "moving",
    "fixing",
    "several",
    "existing",
    "new",
    "now",
    "also",
    "plus",
    "along",
    "kangentic",
    "task",
    "tasks",
    "feature",
    "features",
    "first",
    "second",
    "one",
    "both",
    "all",
    "multiple",
    "various",
    "across",
    "renderer",
    "main",
    "process",
    "further",
    "beyond",
    "nothing",
    "known",
    "description",
    "released",
];
/// What a word of a summary counts, where one of a title counts 1.
pub const SUMMARY_LABEL_WEIGHT: f64 = 0.75;

const MIN_TERM_LENGTH: usize = 3;
const MIN_TERM_DOCUMENTS: f64 = 2.0;
const TERMS_PER_LABEL: usize = 3;
const MAX_LABEL_CHARS: usize = 34;
const PHRASE_WEIGHT: f64 = 1.6;
const KMEANS_ITERATIONS: usize = 24;
const MIN_REGIONS: usize = 3;
const MAX_REGIONS: usize = 40;
const REGION_SEED: u32 = 0x051e_c7e5;

/// How many conversations a region should have.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RegionSizeBand {
    pub min: usize,
    pub max: usize,
}

/// `REGION_SIZE_BANDS`
#[must_use]
pub const fn region_size_band(granularity: KnowledgeGraphGranularity) -> RegionSizeBand {
    match granularity {
        KnowledgeGraphGranularity::Coarse => RegionSizeBand { min: 18, max: 45 },
        KnowledgeGraphGranularity::Balanced => RegionSizeBand { min: 10, max: 26 },
        KnowledgeGraphGranularity::Fine => RegionSizeBand { min: 6, max: 15 },
    }
}

/// Which region each row is in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClusterAssignment {
    pub cluster_of: Vec<usize>,
    pub cluster_count: usize,
}

/// Finds how many regions suit the map: the most with the fewest regions outside the band. One step tries one count.
pub struct ClusterCountSteps<'points> {
    points: &'points [f32],
    components: usize,
    band: RegionSizeBand,
    candidate: usize,
    ceiling: usize,
    best: usize,
    fewest_violations: usize,
}

impl<'points> ClusterCountSteps<'points> {
    #[must_use]
    pub fn new(points: &'points [f32], components: usize, band: RegionSizeBand) -> Self {
        let row_count = points.len() / components;
        let (floor, ceiling) = if row_count < 6 {
            let count = row_count.clamp(1, 2);
            (count, count)
        } else {
            let floor = row_count.div_ceil(band.max).clamp(MIN_REGIONS, MAX_REGIONS);
            (floor, (row_count / band.min).min(MAX_REGIONS).max(floor))
        };
        Self {
            points,
            components,
            band,
            // With one count to choose from there is nothing to try.
            candidate: if floor == ceiling { ceiling + 1 } else { floor },
            ceiling,
            best: floor,
            fewest_violations: usize::MAX,
        }
    }
}

impl Stepwise for ClusterCountSteps<'_> {
    type Answer = usize;

    fn step(&mut self) -> Option<usize> {
        if self.candidate > self.ceiling {
            return Some(self.best);
        }
        let assignment = assign_clusters(self.points, self.candidate, self.components);
        let mut sizes = vec![0; assignment.cluster_count];
        for cluster in &assignment.cluster_of {
            sizes[*cluster] += 1;
        }
        let violations = sizes
            .iter()
            .filter(|size| !(self.band.min..=self.band.max).contains(size))
            .count();
        if violations <= self.fewest_violations {
            self.fewest_violations = violations;
            self.best = self.candidate;
        }
        self.candidate += 1;
        None
    }
}

fn squared_distance(point: &[f32], centroid: &[f32]) -> f64 {
    point
        .iter()
        .zip(centroid)
        .fold(0.0, |total, (left, right)| {
            let difference = f64::from(*left) - f64::from(*right);
            total + difference * difference
        })
}

/// Cuts the map into `cluster_count` regions around their centers. The first centers are as far from each other as
/// they can be.
#[must_use]
pub fn assign_clusters(
    points: &[f32],
    cluster_count: usize,
    components: usize,
) -> ClusterAssignment {
    let row_count = points.len() / components;
    let mut cluster_of = vec![0; row_count];
    if row_count == 0 || cluster_count <= 1 {
        return ClusterAssignment {
            cluster_of,
            cluster_count: row_count.min(1),
        };
    }
    let point = |row: usize| &points[row * components..(row + 1) * components];
    let mut centroids: Vec<f32> = point(SeededRandom::new(REGION_SEED).row(row_count)).to_vec();
    // How far each row is from the closest center so far.
    let mut nearest = vec![f64::INFINITY; row_count];
    for _ in 1..cluster_count {
        let newest = &centroids[centroids.len() - components..];
        let mut best_row = 0;
        let mut best_distance = -1.0;
        for (row, distance) in nearest.iter_mut().enumerate() {
            *distance = distance.min(squared_distance(point(row), newest));
            if *distance > best_distance {
                best_distance = *distance;
                best_row = row;
            }
        }
        centroids.extend_from_slice(point(best_row));
    }

    for iteration in 0..KMEANS_ITERATIONS {
        let mut moved = false;
        for (row, cluster) in cluster_of.iter_mut().enumerate() {
            let mut best = 0;
            let mut best_distance = f64::INFINITY;
            for (candidate, centroid) in centroids.chunks_exact(components).enumerate() {
                let distance = squared_distance(point(row), centroid);
                if distance < best_distance {
                    best_distance = distance;
                    best = candidate;
                }
            }
            moved |= *cluster != best;
            *cluster = best;
        }
        let (sums, counts) = sums_by_cluster(points, &cluster_of, cluster_count, components);
        for (index, centroid) in centroids.iter_mut().enumerate() {
            let count = counts[index / components];
            if count > 0 {
                *centroid = narrow(sums[index] / f64::from(count));
            }
        }
        if !moved && iteration > 0 {
            break;
        }
    }
    ClusterAssignment {
        cluster_of,
        cluster_count,
    }
}

fn sums_by_cluster(
    points: &[f32],
    cluster_of: &[usize],
    cluster_count: usize,
    components: usize,
) -> (Vec<f64>, Vec<u32>) {
    let mut sums = vec![0.0; cluster_count * components];
    let mut counts = vec![0; cluster_count];
    for (point, cluster) in points.chunks_exact(components).zip(cluster_of) {
        for (axis, value) in point.iter().enumerate() {
            sums[cluster * components + axis] += f64::from(*value);
        }
        counts[*cluster] += 1;
    }
    (sums, counts)
}

/// A pattern of this file. It is fixed, so it always compiles.
#[expect(
    clippy::expect_used,
    reason = "the patterns are fixed, and the tests use each of them"
)]
fn pattern(text: &str) -> Regex {
    Regex::new(text).expect("a pattern")
}

/// The words of a text, in runs that no punctuation, number or short word interrupts.
fn word_segments(text: &str) -> Vec<Vec<String>> {
    static PRODUCT_NAMES: LazyLock<Regex> = LazyLock::new(|| {
        pattern(r"(?-u:\b)(GitHub|OpenCode|TypeScript|JavaScript|WebGL|WebGPU|DirectML)(?-u:\b)")
    });
    static WORD_IN_WORD: LazyLock<Regex> = LazyLock::new(|| pattern("([a-z0-9])([A-Z])"));
    let named =
        PRODUCT_NAMES.replace_all(text, |found: &regex::Captures<'_>| found[0].to_lowercase());
    let spaced = WORD_IN_WORD.replace_all(&named, "$1 $2").to_lowercase();
    let is_term_character = |character: char| matches!(character, 'a'..='z' | '0'..='9');

    let mut segments = Vec::new();
    let mut current = Vec::new();
    let mut end_segment = |current: &mut Vec<String>| {
        if !current.is_empty() {
            segments.push(std::mem::take(current));
        }
    };
    for piece in spaced.split(js::is_space) {
        for part in piece.split(|character| !is_term_character(character)) {
            if part.len() >= MIN_TERM_LENGTH && !part.bytes().all(|byte| byte.is_ascii_digit()) {
                current.push(part.to_owned());
            } else if !part.is_empty() {
                end_segment(&mut current);
            }
        }
        if piece.ends_with(|character| !is_term_character(character)) {
            end_segment(&mut current);
        }
    }
    end_segment(&mut current);
    segments
}

/// The words of a text that could name a region, and its pairs of words.
#[must_use]
pub fn candidate_terms(text: &str) -> Vec<String> {
    let is_function_word = |word: &String| FUNCTION_WORDS.contains(&word.as_str());
    let is_generic = |word: &String| GENERIC_TERMS.contains(&word.as_str());
    let mut terms = Vec::new();
    for segment in word_segments(text) {
        terms.extend(
            segment
                .iter()
                .filter(|word| !is_function_word(word) && !is_generic(word))
                .cloned(),
        );
        for pair in segment.windows(2) {
            if !pair.iter().any(is_function_word) && !pair.iter().all(is_generic) {
                terms.push(pair.join(" "));
            }
        }
    }
    terms
}

/// Up to three terms that fit into a label, the best first. No word is in it twice.
#[must_use]
pub fn select_label_terms<'terms>(best_first: &[&'terms str]) -> Vec<&'terms str> {
    let mut chosen: Vec<&str> = Vec::new();
    let mut claimed: Vec<&str> = Vec::new();
    let mut length = 0;
    for term in best_first {
        if chosen.len() >= TERMS_PER_LABEL {
            break;
        }
        if term.split(' ').any(|part| claimed.contains(&part)) {
            continue;
        }
        let added = term.len() + if chosen.is_empty() { 0 } else { 3 };
        if !chosen.is_empty() && length + added > MAX_LABEL_CHARS {
            break;
        }
        claimed.extend(term.split(' '));
        chosen.push(term);
        length += added;
    }
    chosen
}

/// Other texts to name the regions by, such as the summaries of the tasks.
#[derive(Debug, Clone, Copy)]
pub struct SecondaryLabelSources<'texts> {
    /// One for each row.
    pub texts: &'texts [&'texts str],
    pub weight: f64,
    pub stop_words: &'static [&'static str],
}

/// Names each region by the terms its conversations have and the others have not. The largest region comes first.
#[must_use]
pub fn label_clusters(
    assignment: &ClusterAssignment,
    label_sources: &[&str],
    points: &[f32],
    components: usize,
    secondary: Option<SecondaryLabelSources<'_>>,
) -> Vec<KnowledgeGraphCluster> {
    let ClusterAssignment {
        cluster_of,
        cluster_count,
    } = assignment;
    let row_count = cluster_of.len();
    if row_count == 0 || *cluster_count == 0 {
        return Vec::new();
    }
    let (sums, sizes) = sums_by_cluster(points, cluster_of, *cluster_count, components);
    let mut corpus_counts: IndexMap<String, u32> = IndexMap::new();
    let mut cluster_counts: Vec<IndexMap<String, f64>> = vec![IndexMap::new(); *cluster_count];
    for (row, cluster) in cluster_of.iter().enumerate() {
        let mut count = |term: &str, weight: f64| {
            *corpus_counts.entry(term.to_owned()).or_default() += 1;
            *cluster_counts[*cluster].entry(term.to_owned()).or_default() += weight;
        };
        let primary = terms_of(label_sources.get(row).copied().unwrap_or_default());
        for term in &primary {
            count(term, 1.0);
        }
        if let Some(secondary) = secondary {
            for term in terms_of(secondary.texts.get(row).copied().unwrap_or_default()) {
                let is_filler = term
                    .split(' ')
                    .any(|part| secondary.stop_words.contains(&part));
                if !primary.contains(&term) && !is_filler {
                    count(&term, secondary.weight);
                }
            }
        }
    }

    // A word that is everywhere names nothing.
    let ceiling = (row_count / 2).max(2);
    let is_everywhere = |term: &str| {
        let count = corpus_counts.get(term).copied().unwrap_or_default();
        usize::try_from(count).is_ok_and(|count| count > ceiling)
    };
    let is_telling = |term: &str| !is_everywhere(term) && !term.split(' ').any(is_everywhere);
    let score = |term: &str, count: f64| {
        let documents = corpus_counts.get(term).copied().unwrap_or(1).max(1);
        #[expect(clippy::cast_precision_loss, reason = "a count of conversations")]
        let inverse = crate::js_math::log(1.0 + row_count as f64 / f64::from(documents));
        count
            * inverse
            * if term.contains(' ') {
                PHRASE_WEIGHT
            } else {
                1.0
            }
    };

    let mut summaries: Vec<KnowledgeGraphCluster> = Vec::new();
    for (cluster, counts) in cluster_counts.iter().enumerate() {
        if sizes[cluster] == 0 {
            continue;
        }
        let telling = || counts.iter().filter(|(term, _)| is_telling(term));
        let mut scored: Vec<(&str, f64)> = telling()
            .filter(|(_, count)| **count >= MIN_TERM_DOCUMENTS)
            .map(|(term, count)| (term.as_str(), score(term, *count)))
            .collect();
        if scored.is_empty() {
            scored = telling()
                .map(|(term, count)| (term.as_str(), *count))
                .collect();
        }
        scored.sort_by(|left, right| strongest_first(left.1, right.1));
        let terms: Vec<&str> = scored.iter().map(|(term, _)| *term).collect();
        let label = select_label_terms(&terms).join(" / ");
        let center = |axis: usize| {
            if axis < components {
                sums[cluster * components + axis] / f64::from(sizes[cluster])
            } else {
                0.0
            }
        };
        summaries.push(KnowledgeGraphCluster {
            id: cluster.into(),
            label: if label.is_empty() {
                "unlabelled".to_owned()
            } else {
                label
            },
            x: center(0).into(),
            y: center(1).into(),
            z: center(2).into(),
            size: sizes[cluster].into(),
        });
    }
    summaries.sort_by(|left, right| strongest_first(left.size.get(), right.size.get()));
    summaries
}

fn terms_of(text: &str) -> IndexSet<String> {
    candidate_terms(text).into_iter().collect()
}
