//! Writes the summaries of one project that are missing or old (`summary-pass.ts`).

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use futures_util::future::join_all;
use kangentic_config::outside::Later;
use kangentic_database::Stamps;
use kangentic_retrieval_index::app::Caught;
use kangentic_retrieval_index::retrieval_service::SummaryWriter;
use kangentic_shared_domain::js;
use serde::Serialize;
use serde_json::Value;

use super::pass_store::{ReadSummaryCandidates, SaveSummaries, SummaryPassStore};
use super::prompt::{
    SUMMARY_BATCH_SIZE, SummaryReplyGaps, build_summary_prompt, describe_reply_gaps,
    parse_summary_reply,
};
use super::sources::SummaryCandidate;
use super::store::SummaryRow;
use crate::lock;

/// Says whether to go on.
pub type ShouldContinue = Arc<dyn Fn() -> bool + Send + Sync>;

/// What a pass is to do.
pub struct SummaryPass {
    pub project_id: String,
    pub writer: SummaryWriter,
    /// The batches it asks for, all at once.
    pub max_batches: usize,
    pub should_continue: ShouldContinue,
    /// Tasks an earlier pass got no summary for.
    pub skip: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SummaryPassResult {
    pub written: usize,
    /// The tasks that still have no summary, or an old one.
    pub remaining: usize,
    /// The tasks the agent was asked for and wrote nothing about.
    pub unanswered: Vec<String>,
    /// Something failed, so the next pass waits.
    pub failed: bool,
    /// A call failed and no batch was answered. The agent is the same for every project, so all of them wait.
    pub call_failed: bool,
}

/// Runs a pass. The scheduler takes it as a function, because its tests have one of their own.
pub type RunSummaryPass = Arc<dyn Fn(SummaryPass) -> Later<SummaryPassResult> + Send + Sync>;

/// [`run_summary_pass`] over this store, for the scheduler.
pub fn summary_passes(
    store: Arc<dyn SummaryPassStore>,
    stamps: Arc<dyn Stamps + Send + Sync>,
) -> RunSummaryPass {
    Arc::new(move |pass| {
        let (store, stamps) = (Arc::clone(&store), Arc::clone(&stamps));
        Box::pin(async move { run_summary_pass(&pass, &*store, &*stamps).await })
    })
}

/// The log line about a reply that did not cover its batch. It names the tasks it left out, and quotes the lines
/// without a label, which stay in this computer's log.
fn reply_gaps_line(
    project_id: &str,
    batch: &[SummaryCandidate],
    gaps: &SummaryReplyGaps,
    then: Option<&str>,
) -> String {
    let named = |positions: &[usize]| {
        let name = |position: &usize| {
            let task_id = batch
                .get(*position)
                .map_or("?", |candidate| candidate.input.task_id.as_str());
            format!("D{}={task_id}", position + 1)
        };
        positions.iter().map(name).collect::<Vec<_>>().join(", ")
    };
    let mut parts = vec![
        format!("tasks={}", batch.len()),
        format!("lines={}", gaps.lines),
    ];
    for (what, positions) in [
        ("left out", &gaps.missing),
        ("wrote twice", &gaps.written_twice),
        ("blank", &gaps.blank),
    ] {
        if !positions.is_empty() {
            parts.push(format!("{what} {}", named(positions)));
        }
    }
    if !gaps.unlabelled.is_empty() {
        let quoted = gaps.unlabelled.iter();
        let quoted: Vec<String> = quoted
            .map(|line| js::stringify(&Value::from(line.as_str())))
            .collect();
        parts.push(format!("unlabelled: {}", quoted.join(" | ")));
    }
    parts.extend(then.map(str::to_owned));
    format!(
        "[retrieval] summary reply project={project_id} {}",
        parts.join("; ")
    )
}

/// A batch, and what the agent answered. None when the call failed.
struct Asked<'pass> {
    batch: &'pass [SummaryCandidate],
    reply: Option<String>,
}

impl Asked<'_> {
    /// Whether the reply has a summary for any of its tasks.
    fn is_labelled(&self) -> bool {
        self.reply
            .as_ref()
            .is_some_and(|reply| !parse_summary_reply(reply, self.batch.len()).is_empty())
    }
}

async fn ask<'pass>(writer: &SummaryWriter, batch: &'pass [SummaryCandidate]) -> Asked<'pass> {
    let prompt = build_summary_prompt(batch.iter().map(|candidate| &candidate.input));
    let reply = (writer.write)(prompt).await;
    let failed =
        |error: &Caught| tracing::warn!("[retrieval] a summary batch failed: {}", error.message);
    Asked {
        batch,
        reply: reply.inspect_err(failed).ok(),
    }
}

/// Asks for these tasks one by one, `limit` at once, as long as the pass goes on. What it got to, in order.
async fn ask_alone<'pass>(
    pass: &SummaryPass,
    tasks: &[&'pass [SummaryCandidate]],
    limit: usize,
) -> Vec<Asked<'pass>> {
    let answers = Mutex::new(Vec::new());
    let next = AtomicUsize::new(0);
    let lane = || async {
        while next.load(Ordering::Relaxed) < tasks.len() && (pass.should_continue)() {
            let position = next.fetch_add(1, Ordering::Relaxed);
            let Some(task) = tasks.get(position) else {
                break;
            };
            let answer = ask(&pass.writer, task).await;
            lock(&answers).push((position, answer));
        }
    };
    join_all((0..limit.clamp(1, tasks.len().max(1))).map(|_| lane())).await;
    let mut answers = answers
        .into_inner()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    answers.sort_by_key(|(position, _)| *position);
    answers.into_iter().map(|(_, answer)| answer).collect()
}

/// Writes up to `max_batches` batches of summaries, for the latest work first. What fails is logged and in the
/// result.
///
/// The batches run at once, because the time of a call is the agent writing. When a reply has no label at all
/// and another one had, each task of its batch is asked for alone: one task the agent will not write about then
/// does not cost the others theirs. When no reply had one, the agent is what fails, and is not asked again.
pub async fn run_summary_pass(
    pass: &SummaryPass,
    store: &dyn SummaryPassStore,
    stamps: &(dyn Stamps + Send + Sync),
) -> SummaryPassResult {
    let mut result = SummaryPassResult::default();
    let request = ReadSummaryCandidates {
        project_id: pass.project_id.clone(),
        skip: pass.skip.clone(),
    };
    let stale = match store.candidates(request).await {
        Ok(stale) => stale,
        Err(error) => {
            tracing::warn!("[retrieval] summary pass could not read the board: {error}");
            result.failed = true;
            return result;
        }
    };
    if !(pass.should_continue)() {
        result.remaining = stale.len();
        return result;
    }

    let batches = stale.chunks(SUMMARY_BATCH_SIZE).take(pass.max_batches);
    let asked = join_all(batches.map(|batch| ask(&pass.writer, batch))).await;
    let labelled: Vec<bool> = asked.iter().map(Asked::is_labelled).collect();
    let writer_answered = labelled.contains(&true);
    let a_call_failed = asked.iter().any(|asked| asked.reply.is_none());
    let mut replies = Vec::new();
    let mut alone = Vec::new();
    for (asked, labelled) in asked.into_iter().zip(labelled) {
        match &asked.reply {
            Some(reply) if writer_answered && asked.batch.len() > 1 && !labelled => {
                if let Some(gaps) = describe_reply_gaps(reply, asked.batch.len()) {
                    let then = Some("asking each task alone");
                    tracing::info!(
                        "{}",
                        reply_gaps_line(&pass.project_id, asked.batch, &gaps, then)
                    );
                }
                alone.extend(asked.batch.chunks(1));
            }
            _ => replies.push(asked),
        }
    }
    // A task that is not asked for because the pass stopped was not passed over.
    replies.extend(ask_alone(pass, &alone, pass.max_batches).await);

    let mut attempted = 0;
    let mut rows = Vec::new();
    for Asked { batch, reply } in replies {
        let Some(reply) = reply else {
            result.failed = true;
            continue;
        };
        attempted += batch.len();
        let mut summaries = parse_summary_reply(&reply, batch.len());
        if let Some(gaps) = describe_reply_gaps(&reply, batch.len()) {
            tracing::info!("{}", reply_gaps_line(&pass.project_id, batch, &gaps, None));
        }
        for (position, candidate) in batch.iter().enumerate() {
            let task_id = candidate.input.task_id.clone();
            let Some(summary) = summaries.swap_remove(&position) else {
                result.unanswered.push(task_id);
                continue;
            };
            rows.push(SummaryRow {
                task_id,
                summary,
                input_hash: candidate.hash.clone(),
                agent: pass.writer.agent.clone(),
                model: pass.writer.model.clone(),
                effort: pass.writer.effort.clone(),
                created_at: stamps.now(),
            });
        }
    }
    if !rows.is_empty() {
        let project_id = pass.project_id.clone();
        match store.save(SaveSummaries { project_id, rows }).await {
            Ok(written) => result.written = written,
            Err(error) => {
                tracing::warn!("[retrieval] summaries failed to save: {error}");
                result.failed = true;
            }
        }
    }
    // One call that fails beside one that was answered says the agent works, so only this project waits.
    result.call_failed = !writer_answered && a_call_failed;
    result.remaining = stale.len() - attempted;
    result
}
