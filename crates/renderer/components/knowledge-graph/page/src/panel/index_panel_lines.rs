//! What the graph's Index panel says, a line for each source: `index-panel-lines.ts`.
//!
//! It reads as the Settings Index card without its switches, from the same functions. The figures are the graph's own,
//! of the projects on the map, and have no rate, so a source that is still read shows no time left.

use kangentic_i18n::{Locale, Message, format_number, msg, t};
use kangentic_shared_content::retrieval::index_summary::{
    NO_SOURCE, source_status_of, summary_status_of,
};
use kangentic_shared_types::{
    KnowledgeGraphBuildProgress, KnowledgeGraphBuildProgressStage, KnowledgeGraphCodeStatus,
    KnowledgeGraphCodeStatusState, KnowledgeGraphCoverageSummary, KnowledgeGraphIndexCorpus,
    KnowledgeGraphIndexCorpusSummary, KnowledgeGraphIndexCounts, KnowledgeGraphIndexSummary,
    Number,
};
use kangentic_ui_hooks::format::format_bytes::format_bytes;
use kangentic_ui_settings_panel::setting_props;
use kangentic_ui_settings_panel::settings::settings_card::{CardSource, CardSourceTone};
use kangentic_ui_settings_tabs::knowledge_graph_tab::index_sources::{
    SourceLineState, SourceRequirements, always_on_line, code_info, code_line, not_yet_indexed,
    summaries_info, summaries_line,
};

pub struct IndexSourceLinesInput<'input> {
    pub index: &'input KnowledgeGraphIndexSummary,
    pub semantic_available: bool,
    pub summaries_on: bool,
    pub code_on: bool,
    /// What the summaries and the code still wait for.
    pub requirements: &'input SourceRequirements,
}

/// Conversations, Tasks, Commits, Task summaries and Source code.
#[must_use]
pub fn index_source_lines(input: &IndexSourceLinesInput<'_>) -> Vec<CardSource> {
    let counts = KnowledgeGraphIndexCounts {
        corpora: input.index.corpora.clone(),
        summaries: input.index.summaries.clone(),
    };
    // A corpus the figures leave out holds nothing.
    let always_on = |corpus, progress_label| {
        let status = source_status_of(&counts, corpus, input.semantic_available, None);
        always_on_line(Some(&status.unwrap_or(NO_SOURCE)), progress_label)
    };
    let summaries = summary_status_of(&counts.summaries, None);
    let named =
        |label: String, info: Option<String>, state: SourceLineState, test_id: &str| CardSource {
            label,
            info,
            test_id: Some(test_id.to_owned()),
            ..state.into()
        };
    vec![
        named(
            t!("Conversations"),
            None,
            always_on(
                KnowledgeGraphIndexCorpus::Conversation,
                t!("Conversations embedded"),
            ),
            "knowledge-graph-index-source-conversations",
        ),
        named(
            t!("Tasks"),
            None,
            always_on(KnowledgeGraphIndexCorpus::Task, t!("Tasks embedded")),
            "knowledge-graph-index-source-tasks",
        ),
        named(
            t!("Commits"),
            None,
            always_on(KnowledgeGraphIndexCorpus::Commit, t!("Commits indexed")),
            "knowledge-graph-index-source-commits",
        ),
        named(
            setting_props!("knowledgeGraph.taskSummaries").label,
            Some(summaries_info().show()),
            summaries_line(
                input.summaries_on,
                Some(&summaries),
                input.requirements.summaries.as_deref(),
            ),
            "knowledge-graph-index-source-summaries",
        ),
        named(
            setting_props!("knowledgeGraph.sourceCode").label,
            Some(code_info().show()),
            code_source(&counts, input.code_on, input.requirements.code.as_deref()),
            "knowledge-graph-index-source-code",
        ),
    ]
}

/// The figures cannot tell a branch that is still read from one with nothing committed, so with nothing in it the code
/// is not indexed yet.
fn code_source(
    counts: &KnowledgeGraphIndexCounts,
    is_on: bool,
    requirement: Option<&str>,
) -> SourceLineState {
    if let Some(requirement) = requirement.filter(|text| !text.is_empty()) {
        return SourceLineState {
            requirement: Some(requirement.to_owned()),
            ..SourceLineState::default()
        };
    }
    let is_code =
        |entry: &&KnowledgeGraphIndexCorpusSummary| entry.corpus == KnowledgeGraphIndexCorpus::Code;
    match counts.corpora.iter().find(is_code) {
        Some(entry) if entry.documents != 0.0 => {
            let is_embedding = entry.embedded_chunks < entry.chunks;
            let status = KnowledgeGraphCodeStatus {
                state: if is_embedding {
                    KnowledgeGraphCodeStatusState::Indexing
                } else {
                    KnowledgeGraphCodeStatusState::Ready
                },
                files: entry.documents,
                passages: entry.chunks,
                embedded: entry.embedded_chunks,
                minutes_left: None,
            };
            code_line(Some(&status), None)
        }
        _ if is_on => not_yet_indexed(),
        _ => SourceLineState {
            value: Some(t!("Off")),
            tone: CardSourceTone::Muted,
            ..SourceLineState::default()
        },
    }
}

/// What only a map has: its links, and what the index holds besides the sources.
#[must_use]
pub fn index_map_lines(
    edge_count: usize,
    coverage: &KnowledgeGraphCoverageSummary,
    storage_bytes: Number,
) -> Vec<CardSource> {
    let written = |count: Number| format_number(Locale::En, count.get());
    let line = |label: String, test_id: &str| CardSource {
        label,
        test_id: Some(test_id.to_owned()),
        ..CardSource::default()
    };
    let mut lines = vec![CardSource {
        info: Some(t!(
            "Links are computed in full embedding dimensionality and are exact. Position is an approximate reduction, so nearby is a hint, not a guarantee."
        )),
        value: Some(written(Number::from(edge_count as f64))),
        ..line(t!("Links"), "knowledge-graph-index-fact-map")
    }];
    let gone = coverage.source_missing_but_searchable.documents;
    if gone > 0.0 {
        lines.push(CardSource {
            info: Some(t!(
                "The agent's transcript file is gone, but the indexed text and its embeddings are still here and still searchable."
            )),
            value: Some(written(gone)),
            ..line(t!("Transcript gone"), "knowledge-graph-index-fact-transcript-gone")
        });
    }
    let waiting = coverage.not_yet_indexed.documents;
    if waiting > 0.0 {
        lines.push(CardSource {
            info: Some(t!(
                "The background sweep has not reached these conversations yet."
            )),
            value: Some(written(waiting)),
            ..line(
                t!("Not yet indexed"),
                "knowledge-graph-index-fact-not-yet-indexed",
            )
        });
    }
    let failed = coverage.failed.documents;
    if failed > 0.0 {
        lines.push(CardSource {
            tone: CardSourceTone::Caution,
            problem: Some(written(failed)),
            ..line(t!("Failed to index"), "knowledge-graph-index-fact-failed")
        });
    }
    if storage_bytes > 0.0 {
        lines.push(CardSource {
            value: Some(format_bytes(storage_bytes.get())),
            ..line(t!("Size on disk"), "knowledge-graph-index-fact-size")
        });
    }
    lines
}

const fn stage_label(stage: KnowledgeGraphBuildProgressStage) -> Message {
    match stage {
        KnowledgeGraphBuildProgressStage::Reading => msg!("Reading conversations"),
        KnowledgeGraphBuildProgressStage::Placing => msg!("Placing conversations"),
        KnowledgeGraphBuildProgressStage::Naming => msg!("Naming regions"),
    }
}

/// How far the first build is.
#[derive(Debug, Clone, PartialEq)]
pub struct BuildProgressRow {
    pub label: String,
    pub value: String,
    /// Of 100, and never all of it.
    pub percent: Number,
}

/// Before its first figure it has just begun.
#[must_use]
pub fn build_progress_row(progress: Option<&KnowledgeGraphBuildProgress>) -> BuildProgressRow {
    let stage = progress.map_or(KnowledgeGraphBuildProgressStage::Reading, |progress| {
        progress.stage
    });
    let percent = progress.map_or(0.0, |progress| progress.percent.get());
    let percent = Number::from(percent.clamp(0.0, 99.0));
    BuildProgressRow {
        label: stage_label(stage).show(),
        value: format!("{percent}%"),
        percent,
    }
}
