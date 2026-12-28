//! The names of the regions, made with the summaries of the tasks and kept beside the map (`region-names.ts`).

use std::collections::BTreeMap;

use indexmap::IndexMap;
use kangentic_shared_types::{KnowledgeGraphGranularity, KnowledgeGraphProjection, Number};
use serde::Serialize;
use serde_json::{Value, json};

use super::labels::{
    ClusterAssignment, LABELLER_VERSION, SUMMARY_FILLER, SUMMARY_LABEL_WEIGHT,
    SecondaryLabelSources, label_clusters,
};
use super::math::{LAYOUT_COMPONENTS, narrow};

/// Where the names are kept in the table of the index's own notes.
pub const REGION_NAMES_KEY: &str = "graph_region_names";
/// What stands in for the state of the summaries when the names do without them.
pub const SUMMARIES_OFF: &str = "off";

/// The names of one map, by the number of the region.
pub type RegionNames = BTreeMap<i64, String>;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredRegionNames {
    /// The map they were made for.
    pub signature: String,
    pub labeller_version: Number,
    /// What the summaries were then, or [`SUMMARIES_OFF`].
    pub summaries: String,
    pub names: IndexMap<KnowledgeGraphGranularity, RegionNames>,
}

fn whole(number: Number) -> usize {
    number
        .as_i64()
        .and_then(|value| usize::try_from(value).ok())
        .unwrap_or_default()
}

/// Names the regions of one granularity anew: by the titles, and by the summaries of the tasks when there are any.
#[must_use]
pub fn name_regions(
    projection: &KnowledgeGraphProjection,
    granularity: KnowledgeGraphGranularity,
    summary_by_task: Option<&IndexMap<String, String>>,
) -> RegionNames {
    let Some(clustering) = projection
        .clusterings
        .iter()
        .find(|entry| entry.granularity == granularity)
    else {
        return RegionNames::new();
    };
    let nodes = &projection.nodes;
    let points: Vec<f32> = nodes
        .iter()
        .flat_map(|node| [node.x, node.y, node.z].map(|value| narrow(value.get())))
        .collect();
    let cluster_of: Vec<usize> = nodes
        .iter()
        .map(|node| node.clusters.get(&granularity).copied().map_or(0, whole))
        .collect();
    let region_ids = clustering.regions.iter().map(|region| whole(region.id));
    let cluster_count = region_ids
        .chain(cluster_of.iter().copied())
        .max()
        .map_or(0, |highest| highest + 1);
    let titles: Vec<&str> = nodes
        .iter()
        .map(|node| node.title.as_deref().unwrap_or_default())
        .collect();
    let texts: Option<Vec<&str>> = summary_by_task.map(|summaries| {
        let summary_of = |task_id: &String| summaries.get(task_id).map(String::as_str);
        nodes
            .iter()
            .map(|node| {
                node.task_id
                    .as_ref()
                    .and_then(summary_of)
                    .unwrap_or_default()
            })
            .collect()
    });
    let secondary = texts.as_deref().map(|texts| SecondaryLabelSources {
        texts,
        weight: SUMMARY_LABEL_WEIGHT,
        stop_words: SUMMARY_FILLER,
    });
    let assignment = ClusterAssignment {
        cluster_of,
        cluster_count,
    };
    label_clusters(&assignment, &titles, &points, LAYOUT_COMPONENTS, secondary)
        .into_iter()
        .filter_map(|region| Some((region.id.as_i64()?, region.label)))
        .collect()
}

/// The names, when they may be shown on this map. They may be a few summaries behind.
#[must_use]
pub fn usable_region_names<'stored>(
    stored: Option<&'stored StoredRegionNames>,
    signature: &str,
    summaries: &str,
) -> Option<&'stored StoredRegionNames> {
    stored.filter(|stored| {
        stored.signature == signature
            && stored.labeller_version == Number::from(LABELLER_VERSION)
            && (stored.summaries == SUMMARIES_OFF) == (summaries == SUMMARIES_OFF)
    })
}

/// Whether the names are those this map and these summaries give.
#[must_use]
pub fn region_names_current(
    stored: Option<&StoredRegionNames>,
    signature: &str,
    summaries: &str,
) -> bool {
    usable_region_names(stored, signature, summaries)
        .is_some_and(|stored| stored.summaries == summaries)
}

/// Lays the names over the map's own, when they may be shown on it.
pub fn lay_region_names(
    projection: &mut KnowledgeGraphProjection,
    stored: Option<&StoredRegionNames>,
    summaries: &str,
) {
    let Some(stored) = usable_region_names(stored, &projection.signature, summaries) else {
        return;
    };
    for clustering in &mut projection.clusterings {
        let Some(names) = stored.names.get(&clustering.granularity) else {
            continue;
        };
        for region in &mut clustering.regions {
            if let Some(name) = region.id.as_i64().and_then(|id| names.get(&id)) {
                region.label.clone_from(name);
            }
        }
    }
}

/// Reads the names back. None when there are none, or it cannot be told what they were made for. A part of them that is
/// something else is left out, as the original looks only at what it lays over the map.
#[must_use]
pub fn parse_stored_region_names(raw: Option<&str>) -> Option<StoredRegionNames> {
    let parsed: Value = serde_json::from_str(raw?).ok()?;
    let text = |name: &str| parsed.get(name)?.as_str().map(str::to_owned);
    let names_of = |names: &Value| -> Option<RegionNames> {
        let names = names.as_object()?.iter();
        let named =
            names.filter_map(|(id, name)| Some((id.parse().ok()?, name.as_str()?.to_owned())));
        Some(named.collect())
    };
    let names = match parsed.get("names")? {
        Value::Object(names) => names
            .iter()
            .filter_map(|(granularity, names)| {
                let granularity = serde_json::from_value(json!(granularity)).ok()?;
                Some((granularity, names_of(names)?))
            })
            .collect(),
        // It is an object in JavaScript, which has no names.
        Value::Array(_) => IndexMap::new(),
        _ => return None,
    };
    let version = parsed.get("labellerVersion").and_then(Value::as_f64);
    Some(StoredRegionNames {
        signature: text("signature")?,
        labeller_version: version.map_or(Number::ZERO, Number::new),
        summaries: text("summaries")?,
        names,
    })
}
