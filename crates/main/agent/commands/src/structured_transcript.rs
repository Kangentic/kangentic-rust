//! A conversation as text an agent can read: `structured-transcript.ts`. The search worker runs it, because reading
//! a long conversation takes a while.

use std::error::Error;
use std::sync::Arc;

use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli_target::{CliPlace, mirror_path_to_host, place_of_record};
use kangentic_remote_link::Later;
use kangentic_shared_domain::conversation::{
    TRANSCRIPT_CHAR_BUDGET_MAX, TRANSCRIPT_DATA_NOTE, TranscriptView, filter_transcript_view,
    render_transcript_budgeted, search_transcript, slice_transcript_around_uuid,
};
use kangentic_shared_domain::js::first_units;
use kangentic_shared_types::{Number, StringEnum, TranscriptEntry, ValueLocation};
use serde_json::{Map, Value, json};

use crate::app::{HistoryAgent, StoredConversation};
use crate::js::rounded;
use crate::response::CommandResponse;
use crate::retrieval::StructuredTranscriptRequest;

/// Why a conversation could not be read.
pub type ReadError = Box<dyn Error + Send + Sync>;

/// `ParsedTranscript`: a conversation as its agent's adapter reads it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ParsedTranscript {
    /// What is too long in an entry is cut (`truncateEntries`).
    pub entries: Arc<Vec<TranscriptEntry>>,
    /// The file it is from. `None` when there is none.
    pub source_path: Option<String>,
}

/// Where the app has a conversation from whose own file is gone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SavedFrom {
    /// The app's copy of the file.
    Archive,
    /// The text in the search index.
    Index,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SavedConversation {
    pub entries: Arc<Vec<TranscriptEntry>>,
    pub from: SavedFrom,
}

/// The worker's side of the conversations.
pub trait ConversationReader: Send + Sync {
    /// `agentRegistry.getBySessionType`
    fn agent(&self, session_type: &str) -> Option<HistoryAgent>;

    /// `parseTranscript` of the agent. Asked only of one that reads transcripts.
    fn parse(
        &self,
        session_type: &str,
        conversation: StoredConversation,
    ) -> Later<Result<ParsedTranscript, ReadError>>;

    /// `readSavedConversation`: what the app kept of it.
    fn saved(&self, agent_session_id: &str) -> Later<Result<Option<SavedConversation>, ReadError>>;
}

/// The same as `/^## Assistant(?: \([^)]*\))?\n+/` taken away.
fn without_assistant_heading(markdown: &str) -> &str {
    let Some(rest) = markdown.strip_prefix("## Assistant") else {
        return markdown;
    };
    let named = rest
        .strip_prefix(" (")
        .and_then(|name| name.split_once(')'));
    let after = named.map_or(rest, |(_, after)| after);
    let body = after.trim_start_matches('\n');
    if body.len() == after.len() {
        markdown
    } else {
        body
    }
}

pub(crate) fn not_supported(label: &str) -> CommandResponse {
    CommandResponse::message(format!(
        "Structured transcripts are not supported for {label}. Re-run with format=\"raw\" to get the terminal scrollback instead."
    ))
}

/// `renderStructuredTranscript`: answers a [`StructuredTranscript`](crate::retrieval::StructuredTranscript).
///
/// # Errors
/// When the conversation is there and cannot be read.
pub async fn render_structured_transcript(
    request: &StructuredTranscriptRequest,
    reader: &dyn ConversationReader,
    platform: Platform,
) -> Result<CommandResponse, ReadError> {
    let StructuredTranscriptRequest {
        record,
        view,
        tail,
        char_budget,
        search,
        around_uuid,
        context_turns,
    } = request;
    let filled = |text: &Option<String>| text.clone().filter(|text| !text.is_empty());
    let (search, around_uuid) = (filled(search), filled(around_uuid));
    let agent = reader.agent(&record.session_type);
    if !agent.as_ref().is_some_and(|agent| agent.reads_transcripts) {
        let label = agent.map_or_else(|| record.session_type.clone(), |agent| agent.display_name);
        return Ok(not_supported(&label));
    }
    let place = place_of_record(record.cli_target.as_deref());
    let conversation = StoredConversation {
        agent_session_id: record.agent_session_id.clone(),
        cwd: record.cwd.clone(),
        place: place.clone(),
        reported_path: record.transcript_path.clone(),
    };
    let ParsedTranscript {
        mut entries,
        source_path,
    } = reader.parse(&record.session_type, conversation).await?;
    let host_source_path = match (&source_path, &place) {
        (Some(path), Some(CliPlace::Ssh(place))) if !path.is_empty() => {
            mirror_path_to_host(path, place, platform)
        }
        _ => None,
    };
    let mut saved_from = None;
    if entries.is_empty()
        && let Some(saved) = reader.saved(&record.agent_session_id).await?
    {
        entries = saved.entries;
        saved_from = Some(saved.from);
    }
    if entries.is_empty() {
        let place = match (&host_source_path, filled(&source_path)) {
            (Some(path), _) => format!(" from {path} on the host"),
            (None, Some(path)) => format!(" at {path}"),
            (None, None) => String::new(),
        };
        return Ok(CommandResponse::message(format!(
            "No structured transcript found{place}. The native session history may not exist yet. Re-run with format=\"raw\" for the terminal scrollback."
        )));
    }
    let viewed = filter_transcript_view(&entries, *view);
    if *view != TranscriptView::Full && viewed.is_empty() {
        let label = if *view == TranscriptView::Result {
            "assistant response"
        } else {
            "assistant responses"
        };
        return Ok(CommandResponse::message(format!(
            "No {label} found in this session (view=\"{}\"). Try view=\"full\" or format=\"raw\".",
            view.as_str()
        )));
    }
    let windowed = match &around_uuid {
        Some(uuid) => slice_transcript_around_uuid(&viewed, uuid, *context_turns),
        None => &*viewed,
    };
    let searched: Vec<&TranscriptEntry> = match &search {
        Some(term) => search_transcript(windowed, term),
        None => windowed.iter().collect(),
    };
    if let Some(term) = search.as_ref().filter(|_| searched.is_empty()) {
        return Ok(CommandResponse::message(format!(
            "No entries match \"{term}\" in this session."
        )));
    }
    let is_result = *view == TranscriptView::Result;
    let budgeted = render_transcript_budgeted(&searched, tail.filter(|_| !is_result), *char_budget);
    let body = if is_result {
        without_assistant_heading(&budgeted.markdown)
    } else {
        &budgeted.markdown
    };
    let mut header = vec![
        format!("Session: {}...", first_units(&record.id, 8)),
        "Format: structured".to_owned(),
        format!("View: {}", view.as_str()),
    ];
    match (saved_from, &host_source_path) {
        (Some(SavedFrom::Archive), _) => {
            header
                .push("Source: Kangentic's saved copy (the agent deleted its own file)".to_owned());
        }
        (Some(SavedFrom::Index), _) => header.push(
            "Source: indexed text only (the agent deleted its own file; tool calls are flattened)"
                .to_owned(),
        ),
        (None, Some(path)) => header.push(format!(
            "Source: a copy of {path} on the host, as far as it has arrived"
        )),
        (None, None) => {}
    }
    header.extend(search.as_ref().map(|term| format!("Search: \"{term}\"")));
    header.push(format!(
        "Entries: {}/{}",
        budgeted.rendered_entries,
        entries.len()
    ));
    let mut header = header.join(" | ");
    let omitted = budgeted.omitted_by_tail + budgeted.omitted_by_budget;
    if budgeted.truncated {
        let mut reasons = Vec::new();
        if budgeted.omitted_by_tail > 0 {
            reasons.push(format!("{} by tail", budgeted.omitted_by_tail));
        }
        if budgeted.omitted_by_budget > 0 {
            reasons.push(format!(
                "{} by {}k size cap",
                budgeted.omitted_by_budget,
                thousands(*char_budget)
            ));
        }
        let reasons = if reasons.is_empty() {
            String::new()
        } else {
            format!(" ({})", reasons.join(", "))
        };
        header.push_str(&format!(
            "\n[Truncated: {omitted} earlier entries omitted{reasons}. Narrow with view=\"responses\"/\"result\", tail=N, or search=\"term\"; raise maxChars (up to {TRANSCRIPT_CHAR_BUDGET_MAX}) for more.]"
        ));
    }
    let is_on_host = host_source_path.is_some();
    let mut data = Map::new();
    let mut set = |name: &str, value: Value| {
        data.insert(name.to_owned(), value);
    };
    set("sessionId", json!(record.id));
    set("format", json!("structured"));
    set("view", json!(view));
    set("entryCount", json!(entries.len()));
    set("renderedEntryCount", json!(budgeted.rendered_entries));
    set("omittedEntryCount", json!(omitted));
    set("truncated", json!(budgeted.truncated));
    set(
        "filePath",
        json!(host_source_path.as_ref().or(source_path.as_ref())),
    );
    let location = if is_on_host {
        ValueLocation::Host
    } else {
        ValueLocation::Local
    };
    set("location", json!(location));
    if is_on_host {
        set("localFilePath", json!(source_path));
        set("copy", json!(true));
    }
    if search.is_some() {
        set("matchCount", json!(searched.len()));
    }
    Ok(CommandResponse::told(
        format!("{TRANSCRIPT_DATA_NOTE}\n{header}\n\n{body}"),
        Value::Object(data),
    ))
}

/// How many thousand characters a budget has, rounded.
pub(crate) fn thousands(chars: usize) -> String {
    rounded(Number::from(chars).get() / 1000.0)
}
