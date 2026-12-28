//! Reads a CPU profile in the `.cpuprofile` form of Chromium's developer tools.
//!
//! The original gets one from V8. Rust has no profiler of its own, so [`CpuProfiles`] is where one plugs in,
//! and the app can run without.

use std::collections::HashMap;

use indexmap::IndexMap;
use kangentic_shared_domain::js;
use kangentic_shared_types::Number;
use serde::{Deserialize, Serialize};

use crate::rounded_tenth;

const TOP_FRAMES: usize = 8;
const STACK_DEPTH: usize = 12;
const IDLE: &str = "(idle)";
const ROOT: &str = "(root)";

/// Why no profile could be taken.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct ProfileError(pub String);

/// Something that can sample what the app runs. Several profiles run at once.
pub trait CpuProfiles: Send + Sync {
    /// `v8.startCpuProfile()`
    fn start(&self) -> Result<Box<dyn RunningProfile>, ProfileError>;
}

pub trait RunningProfile: Send {
    /// Ends the profile and answers with its text.
    fn stop(self: Box<Self>) -> Result<String, ProfileError>;
}

/// The part of a profile that is read.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CpuProfile {
    nodes: Vec<ProfileNode>,
    samples: Option<Vec<u64>>,
    /// In microseconds.
    time_deltas: Option<Vec<f64>>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProfileNode {
    id: u64,
    call_frame: CallFrame,
    children: Option<Vec<u64>>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CallFrame {
    function_name: String,
    url: String,
    line_number: i64,
}

impl CallFrame {
    fn is(&self, name: &str) -> bool {
        self.function_name == name
    }

    fn is_profiler_start(&self) -> bool {
        self.is("startCpuProfile") && self.url == "node:v8"
    }

    fn name(&self) -> &str {
        match self.function_name.as_str() {
            "" => "(anonymous)",
            name => name,
        }
    }

    /// The last two parts of the file and the line.
    fn location(&self) -> String {
        if self.url.is_empty() {
            return String::new();
        }
        let url = self.url.replace('\\', "/");
        let start = url
            .rmatch_indices('/')
            .nth(1)
            .map_or(0, |(slash, _)| slash + 1);
        format!("{}:{}", &url[start..], self.line_number + 1)
    }
}

/// How long one function itself ran.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StallFrame {
    pub function_name: String,
    pub location: String,
    pub self_ms: Number,
}

/// What a profile says about one stall.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileSummary {
    /// `None` when the profile marks no idle time.
    pub longest_busy_run_ms: Option<Number>,
    pub top_frames: Vec<StallFrame>,
    pub heaviest_stack: Vec<String>,
}

/// What a profile says about all the time it covers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BusyProfileSummary {
    pub sampled_ms: Number,
    pub busy_ms: Number,
    pub top_frames: Vec<StallFrame>,
}

/// The own time of each function, by name and place, with the first node it was seen in.
#[derive(Default)]
struct SelfTimes(IndexMap<(String, String), (f64, u64)>);

impl SelfTimes {
    fn add(&mut self, node: &ProfileNode, delta_ms: f64) {
        let key = (
            node.call_frame.name().to_owned(),
            node.call_frame.location(),
        );
        self.0.entry(key).or_insert((0.0, node.id)).0 += delta_ms;
    }

    /// The longest first, and the node of the first.
    fn ranked(self, most: usize) -> (Vec<StallFrame>, Option<u64>) {
        let mut entries: Vec<_> = self.0.into_iter().collect();
        entries.sort_by(|(_, left), (_, right)| right.0.total_cmp(&left.0));
        let heaviest = entries.first().map(|(_, (_, node))| *node);
        let frame = |((function_name, location), (self_ms, _))| StallFrame {
            function_name,
            location,
            self_ms: rounded_tenth(self_ms),
        };
        (
            entries.into_iter().take(most).map(frame).collect(),
            heaviest,
        )
    }
}

impl CpuProfile {
    fn nodes_by_id(&self) -> HashMap<u64, &ProfileNode> {
        self.nodes.iter().map(|node| (node.id, node)).collect()
    }

    /// Each sample, with the milliseconds since the one before.
    fn samples(&self) -> Vec<(u64, f64)> {
        let deltas = self.time_deltas.as_deref().unwrap_or_default();
        let delta = |index: usize| deltas.get(index).map_or(0.0, |delta| delta / 1000.0);
        let samples = self.samples.iter().flatten().enumerate();
        samples.map(|(index, node)| (*node, delta(index))).collect()
    }

    /// `summarizeProfile(profile, tailMs)`: the longest time without a pause, in the last `tail_ms`.
    #[must_use]
    pub fn summarize(&self, tail_ms: Option<f64>) -> ProfileSummary {
        let nodes = self.nodes_by_id();
        let mut samples = self.samples();
        if let Some(tail_ms) = tail_ms {
            let (mut first, mut covered_ms) = (samples.len(), 0.0);
            while first > 0 && covered_ms < tail_ms {
                first -= 1;
                covered_ms += samples[first].1;
            }
            samples.drain(..first);
        }
        let is_idle = |node: &u64| nodes.get(node).is_some_and(|node| node.call_frame.is(IDLE));

        let mut run = samples.as_slice();
        let mut longest_busy_run_ms = None;
        if samples.iter().any(|(node, _)| is_idle(node)) {
            let mut best_ms = 0.0;
            for busy in samples.split(|(node, _)| is_idle(node)) {
                let busy_ms = busy.iter().fold(0.0, |sum, (_, delta_ms)| sum + delta_ms);
                if busy_ms > best_ms {
                    (best_ms, run) = (busy_ms, busy);
                }
            }
            longest_busy_run_ms = Some(rounded_tenth(best_ms));
        }

        let mut times = SelfTimes::default();
        for (node, delta_ms) in run {
            let Some(node) = nodes.get(node) else {
                continue;
            };
            let frame = &node.call_frame;
            if !frame.is(IDLE) && !frame.is(ROOT) && !frame.is_profiler_start() {
                times.add(node, *delta_ms);
            }
        }
        let (top_frames, heaviest) = times.ranked(TOP_FRAMES);
        ProfileSummary {
            longest_busy_run_ms,
            top_frames,
            heaviest_stack: self.stack(heaviest, &nodes),
        }
    }

    /// The functions that led to a node, the outermost first.
    fn stack(&self, node: Option<u64>, nodes: &HashMap<u64, &ProfileNode>) -> Vec<String> {
        let children = |node: &ProfileNode| node.children.clone().unwrap_or_default();
        let parents: HashMap<u64, u64> = (self.nodes.iter())
            .flat_map(|node| children(node).into_iter().map(|child| (child, node.id)))
            .collect();
        let mut stack = Vec::new();
        let mut next = node;
        while let Some(id) = next
            && stack.len() < STACK_DEPTH
        {
            let Some(node) = nodes.get(&id).filter(|node| !node.call_frame.is(ROOT)) else {
                break;
            };
            let line = format!("{} {}", node.call_frame.name(), node.call_frame.location());
            stack.push(js::trim(&line).to_owned());
            next = parents.get(&id).copied();
        }
        stack.reverse();
        stack
    }

    /// `summarizeBusyProfile(profile, topCount)`: everything that was not idle, added up.
    #[must_use]
    pub fn summarize_busy(&self, top_count: usize) -> BusyProfileSummary {
        let nodes = self.nodes_by_id();
        let (mut sampled_ms, mut busy_ms) = (0.0, 0.0);
        let mut times = SelfTimes::default();
        for (node, delta_ms) in self.samples() {
            sampled_ms += delta_ms;
            let Some(node) = nodes.get(&node) else {
                continue;
            };
            if node.call_frame.is(IDLE) || node.call_frame.is(ROOT) {
                continue;
            }
            busy_ms += delta_ms;
            times.add(node, delta_ms);
        }
        BusyProfileSummary {
            sampled_ms: rounded_tenth(sampled_ms),
            busy_ms: rounded_tenth(busy_ms),
            top_frames: times.ranked(top_count).0,
        }
    }
}
