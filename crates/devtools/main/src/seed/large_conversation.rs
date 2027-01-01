//! A conversation of thousands of turns, in the file Claude would have written, for the viewer to scroll.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use kangentic_agent_claude::claude::transcript::transcript_parser::locate_claude_transcript_file;
use kangentic_db_repositories::{SessionRepository, SwimlaneRepository, TaskRepository};
use kangentic_shared_domain::js;
use kangentic_shared_types::{DevSeedLargeConversationResult, Number};
use serde_json::{Value, json};

use super::{
    Conversation, CurrentProject, EndedSession, SeedError, Seeds, create_task, pick, refused,
};
use super::{todo_lane, whole};
use crate::app_data::AppData;
use crate::{blocking, iso_string, lock};

const TITLE: &str = "[DEV SEED] Large conversation stress test";
const DESCRIPTION: &str = "Throwaway task backing a synthetic multi-thousand-turn Claude transcript, for exercising the Conversation viewer's scrolling/search/performance on a huge file. Created by the Test Harness \"Seed Large Conversation\" button.";
const MODEL: &str = "claude-opus-4-8";
const SECONDS_PER_TURN: i64 = 5;

const TOPICS: [&str; 12] = [
    "the retry backoff logic",
    "the session lifecycle state machine",
    "the terminal scrollback buffer",
    "the swimlane drag handler",
    "the embedding backlog drain loop",
    "the worktree cleanup path",
    "the IPC channel for task moves",
    "the transcript parser",
    "the activity engine heuristics",
    "the PTY resize debouncing",
    "the board config round-trip",
    "the settings panel tabs",
];
const ACTIONS: [&str; 8] = [
    "Can you look into",
    "Please investigate",
    "I noticed an issue with",
    "Take a pass at fixing",
    "Can you refactor",
    "Let us add a test for",
    "Please review",
    "I want to understand",
];
const OPENERS: [&str; 8] = [
    "I looked into this and found",
    "Here is what I found:",
    "After tracing through the code,",
    "This turned out to be caused by",
    "I made a small change to fix this:",
    "The root cause was",
    "I have updated the implementation so that",
    "Digging into the logs,",
];
const DETAILS: [&str; 8] = [
    "a stale closure over the session id",
    "a race between the resize handler and the reconnect path",
    "an off-by-one in the pagination cursor",
    "a missing null guard on the swimlane lookup",
    "the debounce window firing before the last write flushed",
    "a mismatched event name between the hook and the bridge",
    "the cache not invalidating after the project switch",
    "an unhandled rejection swallowed by the retry wrapper",
];
const COMMANDS: [&str; 4] = [
    "npm run typecheck",
    "git status",
    "npx vitest run tests/unit/session-lifecycle.test.ts",
    "git diff --stat",
];
const FILES: [&str; 3] = [
    "src/main/pty/session-manager.ts",
    "src/renderer/stores/session-store.ts",
    "src/main/transition-engine/engine.ts",
];

/// The conversation the button goes on with, until another project is on screen.
pub(super) struct CurrentSeed {
    project_id: String,
    task_id: String,
    session_id: String,
    file_path: String,
    turns: AtomicU32,
}

/// What each turn of a run has in common.
struct Run {
    index: u32,
    start_ms: i64,
}

impl Run {
    fn uuid(&self, seq: usize, suffix: &str) -> String {
        format!("dev-seed-{}-{seq}-{suffix}", self.index)
    }

    /// A line of the file, `at` seconds after the run began.
    fn line(&self, kind: &str, uuid: String, at: i64, rest: Value) -> String {
        let mut line = json!({ "type": kind });
        if let (Some(line), Value::Object(mut rest)) = (line.as_object_mut(), rest) {
            if let Some(subtype) = rest.shift_remove("subtype") {
                line.insert("subtype".to_owned(), subtype);
            }
            line.insert("uuid".to_owned(), uuid.into());
            line.insert(
                "timestamp".to_owned(),
                iso_string(self.start_ms + at * 1000).into(),
            );
            line.extend(rest);
        }
        js::stringify(&line)
    }

    fn assistant(
        &self,
        uuid: String,
        at: i64,
        id: &str,
        block: &Value,
        usage: Option<Value>,
    ) -> String {
        let mut message =
            json!({ "id": id, "model": MODEL, "role": "assistant", "content": [block] });
        if let (Some(message), Some(usage)) = (message.as_object_mut(), usage) {
            message.insert("usage".to_owned(), usage);
        }
        self.line("assistant", uuid, at, json!({ "message": message }))
    }

    fn turn(&self, lines: &mut Vec<String>, seq: usize, at: i64) {
        let one_of = |pool: &[&'static str], seed: usize| pick(pool, seed).unwrap_or_default();
        if seq > 0 && seq.is_multiple_of(200) {
            let rest = json!({
                "subtype": "compact_boundary",
                "content": "Conversation compacted",
                "compactMetadata": { "trigger": "auto", "preTokens": 150_000 + seq },
            });
            lines.push(self.line("system", self.uuid(seq, "compact"), at, rest));
            return;
        }
        let prompt = format!(
            "{} {} (turn {seq}).",
            one_of(&ACTIONS, seq),
            one_of(&TOPICS, seq + 1)
        );
        let message = json!({ "message": { "role": "user", "content": prompt } });
        lines.push(self.line("user", self.uuid(seq, "user"), at, message));

        if seq > 0 && seq.is_multiple_of(40) {
            let id = format!("msg-{}", self.uuid(seq, "thinking"));
            let thinking = format!("Weighing a few approaches to {}.", one_of(&TOPICS, seq));
            let block = json!({ "type": "thinking", "thinking": thinking });
            lines.push(self.assistant(self.uuid(seq, "thinking-block"), at + 1, &id, &block, None));
            let text = format!("{} {}.", one_of(&OPENERS, seq), one_of(&DETAILS, seq + 2));
            let block = json!({ "type": "text", "text": text });
            let usage = usage(1800 + seq, 260 + seq, 4200);
            lines.push(self.assistant(
                self.uuid(seq, "thinking-text"),
                at + 2,
                &id,
                &block,
                Some(usage),
            ));
            return;
        }
        if seq.is_multiple_of(3) {
            let tool_id = format!("toolu-{}", self.uuid(seq, "tool"));
            let file = one_of(&FILES, seq);
            let (name, input, result) = if seq.is_multiple_of(2) {
                let input = json!({ "command": one_of(&COMMANDS, seq) });
                ("Bash", input, "Command exited with code 0.".to_owned())
            } else {
                let input = json!({
                    "file_path": file, "old_string": "const previous = false;", "new_string": "const previous = true;",
                });
                ("Edit", input, format!("Applied 1 edit to {file}."))
            };
            let block = json!({ "type": "tool_use", "id": tool_id, "name": name, "input": input });
            let id = format!("msg-{}", self.uuid(seq, "tool"));
            let usage = usage(1200 + seq, 90 + seq, 3100);
            lines.push(self.assistant(
                self.uuid(seq, "assistant-tool"),
                at + 1,
                &id,
                &block,
                Some(usage),
            ));
            let block = json!({ "type": "tool_result", "tool_use_id": tool_id, "content": result, "is_error": false });
            let message = json!({ "message": { "role": "user", "content": [block] } });
            lines.push(self.line("user", self.uuid(seq, "tool-result"), at + 2, message));
            return;
        }
        let text = format!("{} {}.", one_of(&OPENERS, seq + 1), one_of(&DETAILS, seq));
        let block = json!({ "type": "text", "text": text });
        let id = format!("msg-{}", self.uuid(seq, "text"));
        let usage = usage(900 + seq, 140 + seq, 2000);
        lines.push(self.assistant(
            self.uuid(seq, "assistant-text"),
            at + 1,
            &id,
            &block,
            Some(usage),
        ));
    }
}

fn usage(input: usize, output: usize, read: usize) -> Value {
    json!({
        "input_tokens": input, "output_tokens": output,
        "cache_creation_input_tokens": 0, "cache_read_input_tokens": read,
    })
}

/// `generateSyntheticClaudeJsonlLines(turnCount, runIndex, startSeq)`
fn conversation_lines(turns: u32, run_index: u32, start_seq: u32, now_ms: i64) -> Vec<String> {
    let run = Run {
        index: run_index,
        start_ms: now_ms - i64::from(turns) * SECONDS_PER_TURN * 1000,
    };
    let mut lines = Vec::new();
    for offset in 0..turns {
        let seq = usize::try_from(start_seq + offset).unwrap_or(usize::MAX);
        run.turn(&mut lines, seq, i64::from(offset) * SECONDS_PER_TURN);
    }
    lines
}

impl Seeds {
    /// `seedLargeConversation(context, turnCount)`: adds turns to the seeded conversation, which it makes first.
    ///
    /// # Errors
    /// When no project is open, it has no To Do column, or the database or the disk fails.
    pub async fn large_conversation(
        &self,
        turn_count: Number,
    ) -> Result<DevSeedLargeConversationResult, SeedError> {
        let project = (self.parts.app.current_project())
            .ok_or_else(|| refused("Open a project first to seed a large conversation"))?;
        let parts = self.parts.clones.parts();
        let (app, platform, home) = (
            parts.app.clone(),
            parts.git.platform,
            self.parts.home.clone(),
        );
        let (now_ms, conversation) = (parts.clock.now_ms(), Arc::clone(&self.conversation));
        let (files, turns) = (Arc::clone(&self.parts.transcripts), whole(turn_count));
        let turns = u32::try_from(turns).unwrap_or(u32::MAX);
        let seed = blocking(move || {
            let (seed, lines) = {
                let mut conversation = lock(&conversation);
                let locate = |id: &str, cwd: &str| {
                    locate_claude_transcript_file(id, cwd, None, &home, platform)
                };
                let seed = current_seed(
                    &mut conversation,
                    &app,
                    &project,
                    &iso_string(now_ms),
                    locate,
                )?;
                // Added to only once the lines are written, so two clicks that overlap write the same turn
                // numbers. The original does.
                let start = seed.turns.load(Ordering::Relaxed);
                (
                    seed,
                    conversation_lines(turns, conversation.runs, start, now_ms),
                )
            };
            files.create_directories(&platform.dirname(&seed.file_path))?;
            let existing = files.read_text(&seed.file_path).unwrap_or_default();
            let line_end = if existing.is_empty() || existing.ends_with('\n') {
                ""
            } else {
                "\n"
            };
            files.append(
                &seed.file_path,
                &format!("{line_end}{}\n", lines.join("\n")),
            )?;
            Ok::<_, SeedError>(seed)
        })
        .await?;
        let total = seed.turns.fetch_add(turns, Ordering::Relaxed) + turns;
        Ok(DevSeedLargeConversationResult {
            session_id: seed.session_id.clone(),
            task_id: seed.task_id.clone(),
            turns_added: turn_count,
            total_turns: total.into(),
            file_path: seed.file_path.clone(),
        })
    }
}

fn current_seed(
    conversation: &mut Conversation,
    app: &AppData,
    project: &CurrentProject,
    now: &str,
    locate: impl Fn(&str, &str) -> String,
) -> Result<Arc<CurrentSeed>, SeedError> {
    let current = conversation.current.as_ref();
    if let Some(seed) = current.filter(|seed| seed.project_id == project.id) {
        return Ok(Arc::clone(seed));
    }
    let database = app.databases.project(&project.id)?;
    conversation.runs += 1;
    let lane = todo_lane(
        &SwimlaneRepository::new(&database, &*app.stamps),
        "No To Do column to seed a large conversation task into",
    )?;
    let tasks = TaskRepository::new(&database, &*app.stamps);
    let task = create_task(&tasks, TITLE, DESCRIPTION, &lane, None)?;
    let (session_id, agent_session_id) = (app.stamps.new_id(), app.stamps.new_id());
    let session = EndedSession {
        id: session_id.clone(),
        task_id: &task.id,
        session_type: "claude_agent",
        agent_session_id: Some(&agent_session_id),
        cwd: &project.path,
        now,
    };
    SessionRepository::new(&database, &*app.stamps).insert(session.input())?;
    let seed = Arc::new(CurrentSeed {
        project_id: project.id.clone(),
        task_id: task.id,
        session_id,
        file_path: locate(&agent_session_id, &project.path),
        turns: AtomicU32::default(),
    });
    conversation.current = Some(Arc::clone(&seed));
    Ok(seed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_the_lines_of_the_original() {
        for case in
            kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "seed-conversation-lines")
        {
            let (turns, run, start) = (case.argument(0), case.argument(1), case.argument(2));
            // 2026-11-05T12:34:56.789Z, which the recording holds the clock at.
            case.assert_returns(&conversation_lines(turns, run, start, 1_793_882_096_789));
        }
    }
}
