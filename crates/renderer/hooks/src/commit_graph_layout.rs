//! Where each commit stands in a drawing of the history: `lib/commit-graph-layout.ts`.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

/// A commit, the newest first in a list.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct CommitGraphInputCommit {
    pub hash: String,
    pub parents: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CommitGraphNode {
    pub hash: String,
    pub row: usize,
    pub lane: usize,
}

/// A line from a commit to one of its parents.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommitGraphEdge {
    pub from_hash: String,
    pub to_hash: String,
    pub from_lane: usize,
    pub to_lane: usize,
    pub from_row: usize,
    pub to_row: usize,
    /// The parent is not in the list, so the line runs off the end.
    pub dangling_parent: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommitGraphLayout {
    pub nodes: Vec<CommitGraphNode>,
    pub edges: Vec<CommitGraphEdge>,
    pub lane_count: usize,
}

/// The lanes, and the commit each one waits for.
#[derive(Default)]
struct Lanes<'a>(Vec<Option<&'a str>>);

impl<'a> Lanes<'a> {
    fn waiting_for(&self, hash: &str) -> Option<usize> {
        self.0.iter().position(|waits_for| *waits_for == Some(hash))
    }

    /// Takes the first lane that is free, or a new one.
    fn reserve(&mut self, hash: &'a str) -> usize {
        let free = self
            .0
            .iter()
            .position(Option::is_none)
            .unwrap_or(self.0.len());
        if free == self.0.len() {
            self.0.push(None);
        }
        self.0[free] = Some(hash);
        free
    }
}

#[must_use]
pub fn layout_commit_graph(commits: &[CommitGraphInputCommit]) -> CommitGraphLayout {
    let mut nodes = Vec::with_capacity(commits.len());
    let mut lanes = Lanes::default();
    for (row, commit) in commits.iter().enumerate() {
        let lane = lanes
            .waiting_for(&commit.hash)
            .unwrap_or_else(|| lanes.reserve(&commit.hash));
        for (index, waits_for) in lanes.0.iter_mut().enumerate() {
            if index != lane && *waits_for == Some(&*commit.hash) {
                *waits_for = None;
            }
        }
        nodes.push(CommitGraphNode {
            hash: commit.hash.clone(),
            row,
            lane,
        });
        let (first, others) = match commit.parents.split_first() {
            Some((first, others)) => (Some(first.as_str()), others),
            None => (None, &[][..]),
        };
        lanes.0[lane] = first;
        for parent in others {
            if lanes.waiting_for(parent).is_none() {
                lanes.reserve(parent);
            }
        }
    }

    // A hash that is in the list twice stands for its last row, as in a JavaScript `Map`.
    let by_hash: HashMap<&str, &CommitGraphNode> = nodes
        .iter()
        .map(|node| (node.hash.as_str(), node))
        .collect();
    let mut edges = Vec::new();
    for (node, commit) in nodes.iter().zip(commits) {
        for parent in &commit.parents {
            let parent_node = by_hash.get(parent.as_str());
            edges.push(CommitGraphEdge {
                from_hash: node.hash.clone(),
                to_hash: parent.clone(),
                from_lane: node.lane,
                to_lane: parent_node.map_or(node.lane, |parent| parent.lane),
                from_row: node.row,
                to_row: parent_node.map_or(nodes.len(), |parent| parent.row),
                dangling_parent: parent_node.is_none(),
            });
        }
    }
    let lane_count = nodes.iter().map(|node| node.lane + 1).max().unwrap_or(0);
    CommitGraphLayout {
        nodes,
        edges,
        lane_count,
    }
}
