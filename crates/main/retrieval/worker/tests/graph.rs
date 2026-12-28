//! The pure half of the map against what the original answers.
#![expect(
    clippy::unwrap_used,
    reason = "a helper of a test fails it by panicking"
)]

use std::cell::RefCell;

use kangentic_port_fixtures::{Case, load};
use kangentic_retrieval_index::store::{DocumentChunkTotals, IndexStateStatus};
use kangentic_retrieval_worker::graph::coverage::aggregate_coverage;
use kangentic_retrieval_worker::graph::labels::{
    ClusterAssignment, ClusterCountSteps, SUMMARY_FILLER, SUMMARY_LABEL_WEIGHT,
    SecondaryLabelSources, assign_clusters, candidate_terms, label_clusters, region_size_band,
    select_label_terms,
};
use kangentic_retrieval_worker::graph::math::{
    InitialLayout, LayoutOptions, LayoutSteps, MeanPool, NoDimensions, PooledDocuments,
    SeededRandom, add_vector_into, fit_layout_to_percentile_box,
};
use kangentic_retrieval_worker::graph::neighbors::{
    compute_cosine_neighbors, similarity_edges_by_quantile,
};
use kangentic_retrieval_worker::graph::region_names::{
    lay_region_names, name_regions, parse_stored_region_names, region_names_current,
    usable_region_names,
};
use kangentic_retrieval_worker::graph::stepwise::{Stepwise, run_in_slices, run_to_completion};
use kangentic_shared_types::{KnowledgeGraphGranularity, KnowledgeGraphProjection};
use serde_json::{Value, json};

mod common;
use common::Timeline;

fn recorded(fixture: &str) -> Vec<Case> {
    load(env!("CARGO_MANIFEST_DIR"), fixture)
}

/// What a `Float32Array` made of these numbers.
#[expect(clippy::cast_possible_truncation, reason = "what Float32Array does")]
fn floats(values: Vec<f64>) -> Vec<f32> {
    values.into_iter().map(|value| value as f32).collect()
}

fn pool(
    dimensions: usize,
    documents: Vec<(String, Vec<f64>, i64)>,
) -> Result<PooledDocuments, NoDimensions> {
    let mut pool = MeanPool::new(dimensions)?;
    for (key, sum, count) in documents {
        pool.set_document_sum(key, sum, count);
    }
    Ok(pool.finalize())
}

/// The vectors made as long as 1, how many there are and how wide.
fn normalized(vectors: Vec<Vec<f64>>) -> (Vec<f32>, usize, usize) {
    let dimensions = vectors.first().map_or(1, Vec::len);
    let documents = vectors
        .into_iter()
        .enumerate()
        .map(|(row, vector)| (format!("{row:04}"), vector, 1))
        .collect();
    let pooled = pool(dimensions, documents).unwrap();
    (pooled.matrix, pooled.doc_keys.len(), dimensions)
}

#[test]
fn random_numbers() {
    for case in recorded("random-numbers") {
        let mut random = SeededRandom::new(case.argument(0));
        case.assert_returns(&(0..40).map(|_| random.share()).collect::<Vec<_>>());
    }
}

#[test]
fn a_vector_joins_a_sum() {
    for case in recorded("add-vector") {
        let mut sum: Vec<f64> = case.argument(0);
        let vector = case.argument::<Vec<String>>(1);
        let vector = floats(vector.iter().map(|value| value.parse().unwrap()).collect());
        let added = add_vector_into(&mut sum, &vector);
        case.assert_returns(&(added, sum));
    }
}

#[test]
fn mean_pool() {
    for case in recorded("mean-pool") {
        let pooled = pool(case.argument(0), case.argument(1)).map(|pooled| {
            json!({ "docKeys": pooled.doc_keys, "matrix": pooled.matrix.iter().map(|value| f64::from(*value)).collect::<Vec<_>>(), "chunkCounts": pooled.chunk_counts })
        });
        case.assert_result(&pooled);
    }
}

fn as_f64(values: &[f32]) -> Vec<f64> {
    values.iter().copied().map(f64::from).collect()
}

#[test]
fn places_on_the_map() {
    for case in recorded("map") {
        let (matrix, row_count, dimensions) = normalized(case.argument(0));
        let given: Value = case.argument(1);
        let number = |name: &str| {
            given[name]
                .as_u64()
                .and_then(|value| u32::try_from(value).ok())
        };
        let start = given.get("initial").map(|initial| {
            let points = floats(serde_json::from_value(initial["points"].clone()).unwrap());
            (
                points,
                usize::try_from(initial["components"].as_u64().unwrap()).unwrap(),
            )
        });
        let defaults = LayoutOptions::default();
        let components = number("components").map_or(defaults.components, |value| value as usize);
        let options = LayoutOptions {
            epochs: number("epochs").unwrap_or(defaults.epochs),
            negative_samples: number("negativeSamples").unwrap_or(defaults.negative_samples),
            seed: number("seed").unwrap_or(defaults.seed),
            components,
            initial: start.as_ref().map(|(points, components)| InitialLayout {
                points,
                components: *components,
            }),
        };
        let neighbors = compute_cosine_neighbors(&matrix, row_count, dimensions, 10, 0..row_count);
        let layout = run_to_completion(LayoutSteps::new(&neighbors, row_count, options));
        let fitted = fit_layout_to_percentile_box(&layout, components);
        case.assert_returns(
            &json!({ "neighbors": neighbors, "layout": as_f64(&layout), "fitted": as_f64(&fitted) }),
        );
    }
}

#[test]
fn a_layout_is_fitted_into_a_box() {
    for case in recorded("fit-layout") {
        let points = floats(case.argument(0));
        case.assert_returns(&as_f64(&fit_layout_to_percentile_box(
            &points,
            case.argument(1),
        )));
    }
}

#[test]
fn neighbors() {
    for case in recorded("neighbors") {
        let (matrix, row_count, dimensions) = normalized(case.argument(0));
        let rows = case.argument(2)..case.argument(3);
        case.assert_returns(&compute_cosine_neighbors(
            &matrix,
            row_count,
            dimensions,
            case.argument(1),
            rows,
        ));
    }
}

#[test]
fn similarity_edges() {
    for case in recorded("similarity-edges") {
        let (matrix, row_count, dimensions) = normalized(case.argument(0));
        let lists = compute_cosine_neighbors(
            &matrix,
            row_count,
            dimensions,
            case.argument(1),
            0..row_count,
        );
        case.assert_returns(&similarity_edges_by_quantile(&lists, case.argument(2)));
    }
}

const GRANULARITIES: [KnowledgeGraphGranularity; 3] = [
    KnowledgeGraphGranularity::Coarse,
    KnowledgeGraphGranularity::Balanced,
    KnowledgeGraphGranularity::Fine,
];

#[test]
fn regions() {
    for case in recorded("regions") {
        let points = floats(case.argument(0));
        let components = case.argument(1);
        let regions = GRANULARITIES.map(|granularity| {
            let steps = ClusterCountSteps::new(&points, components, region_size_band(granularity));
            let count = run_to_completion(steps);
            (
                count,
                assign_clusters(&points, count, components).cluster_of,
            )
        });
        case.assert_returns(&regions);
    }
}

#[test]
fn terms_of_a_text() {
    for case in recorded("candidate-terms") {
        case.assert_returns(&candidate_terms(&case.argument::<String>(0)));
    }
}

#[test]
fn terms_of_a_label() {
    for case in recorded("label-terms") {
        let terms: Vec<String> = case.argument(0);
        let terms: Vec<&str> = terms.iter().map(String::as_str).collect();
        case.assert_returns(&select_label_terms(&terms));
    }
}

#[test]
fn labels() {
    for case in recorded("labels") {
        let assignment = ClusterAssignment {
            cluster_of: case.argument(0),
            cluster_count: case.argument(1),
        };
        let titles: Vec<String> = case.argument(2);
        let titles: Vec<&str> = titles.iter().map(String::as_str).collect();
        let points = floats(case.argument(3));
        let summaries: Option<Vec<String>> = case.argument(5);
        let summaries: Option<Vec<&str>> = summaries
            .as_ref()
            .map(|texts| texts.iter().map(String::as_str).collect());
        let secondary = summaries.as_deref().map(|texts| SecondaryLabelSources {
            texts,
            weight: SUMMARY_LABEL_WEIGHT,
            stop_words: SUMMARY_FILLER,
        });
        case.assert_returns(&label_clusters(
            &assignment,
            &titles,
            &points,
            case.argument(4),
            secondary,
        ));
    }
}

/// Compared as text, because the names are kept as text and the order of their numbers shows in it.
#[test]
fn names_of_regions() {
    for case in recorded("name-regions") {
        let projection: KnowledgeGraphProjection = case.argument(0);
        let summaries: Option<indexmap::IndexMap<String, String>> = case.argument(2);
        let names = name_regions(&projection, case.argument(1), summaries.as_ref());
        case.assert_returns(&serde_json::to_string(&names).unwrap());
    }
}

#[test]
fn stored_names() {
    for case in recorded("stored-names") {
        let raw: Option<String> = case.argument(0);
        let mut projection: KnowledgeGraphProjection = case.argument(1);
        let summaries: String = case.argument(2);
        let stored = parse_stored_region_names(raw.as_deref());
        let usable =
            usable_region_names(stored.as_ref(), &projection.signature, &summaries).is_some();
        let current = region_names_current(stored.as_ref(), &projection.signature, &summaries);
        lay_region_names(&mut projection, stored.as_ref(), &summaries);
        case.assert_returns(&(stored.is_some(), usable, current, projection.clusterings));
    }
}

#[test]
fn coverage() {
    for case in recorded("coverage") {
        let states: Vec<Value> = case.argument(0);
        let states: Vec<IndexStateStatus> = states
            .into_iter()
            .map(|state| serde_json::from_value(state).unwrap())
            .collect();
        let text = |row: &Value, name: &str| row[name].as_str().unwrap().to_owned();
        let totals: Vec<DocumentChunkTotals> = case
            .argument::<Vec<Value>>(1)
            .iter()
            .map(|row| DocumentChunkTotals {
                corpus: text(row, "corpus"),
                doc_id: text(row, "docId"),
                chunk_count: row["chunkCount"].as_i64().unwrap(),
                embedded_count: row["embeddedCount"].as_i64().unwrap(),
            })
            .collect();
        case.assert_returns(&aggregate_coverage(
            &states,
            &totals,
            &case.argument::<Vec<String>>(2),
        ));
    }
}

/// Counts down, and lets five milliseconds pass with each step.
struct CountDown<'clock> {
    left: u32,
    clock: &'clock Timeline,
}

impl Stepwise for CountDown<'_> {
    type Answer = &'static str;

    fn step(&mut self) -> Option<&'static str> {
        if self.left == 0 {
            return Some("done");
        }
        self.left -= 1;
        self.clock.advance(5.0);
        None
    }
}

/// The cases of the original's `knowledge-graph-stepwise.test.ts`.
#[tokio::test]
async fn work_in_slices() {
    let clock = Timeline::default();
    let steps = |left| CountDown {
        left,
        clock: &clock,
    };
    let pauses = RefCell::new(Vec::new());
    let pause = async |worked| pauses.borrow_mut().push(worked);

    assert_eq!(
        run_in_slices(steps(7), 12.0, &clock, pause, || false).await,
        Some("done")
    );
    // Three steps of five milliseconds pass the limit of twelve.
    assert_eq!(pauses.take(), [15.0, 15.0]);

    // Stopped after the first slice, and not started at all.
    assert_eq!(
        run_in_slices(steps(7), 12.0, &clock, pause, || !pauses
            .borrow()
            .is_empty())
        .await,
        None
    );
    assert_eq!(pauses.take(), [15.0]);
    assert_eq!(
        run_in_slices(steps(7), 12.0, &clock, pause, || true).await,
        None
    );
    assert!(pauses.take().is_empty());
}
