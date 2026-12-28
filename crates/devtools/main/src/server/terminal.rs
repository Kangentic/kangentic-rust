//! Each terminal as the window, the app and the agent see it.

use std::cmp::Ordering;
use std::fmt::Write as _;
use std::sync::Arc;

use indexmap::IndexMap;
use kangentic_pty_output::buffer::grid::Grid;
use kangentic_pty_output::buffer::headless_frame::{GridSize, HeadlessFrame};
use kangentic_shared_domain::js;
use kangentic_shared_types::Number;
use serde::Serialize;
use serde_json::{Map, Value, json};

use super::app::{SessionDimensions, SessionPipelineStats};
use super::ask::{Answer, Ask, member};
use super::inspector::Inspector;
use super::page::{evaluate, quoted};
use crate::blocking;
use crate::reply::Reply;
use crate::terminal::composed_width::{ComposedWidth, composed_matches_pty, measure_composed_cols};
use crate::terminal::trace::TerminalTraceEvent;

/// How much of the end of the output comes along, in UTF-16 units.
const RAW_TAIL_UNITS: u32 = 48 * 1024;
const RAW_TAIL_MAX_UNITS: u32 = 256 * 1024;

const READ_GRIDS: &str = "(() => {
      const readGrids = window.__kangenticTerminalGrids;
      const readTrace = window.__kangenticTerminalTrace;
      if (typeof readGrids !== 'function') return null;
      try {
        return {
          grids: readGrids(),
          trace: typeof readTrace === 'function' ? readTrace() : [],
        };
      } catch (error) { return { error: String(error) }; }
    })()";

/// The rows a frame draws on a new screen of so many columns and rows. It may block.
///
/// [`frame_rows`] is one, given the app's own grid.
pub type FrameRows = Arc<dyn Fn(&str, usize, usize) -> Vec<String> + Send + Sync>;

/// `renderFrameToRows(frame, cols, rows)`
#[must_use]
pub fn frame_rows<G: Grid>(
    new_grid: impl FnOnce(GridSize) -> G,
    frame: &str,
    columns: usize,
    rows: usize,
) -> Vec<String> {
    /// What the original's emulator keeps when nobody says.
    const HISTORY: usize = 1000;
    let mut screen = HeadlessFrame::new(new_grid, columns, rows, HISTORY);
    screen.write(frame);
    let rows = screen.screen_rows().into_iter();
    rows.map(|row| js::trim_end(&row).to_owned()).collect()
}

/// What the agent's own output says about its width.
#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
struct ComposedFields {
    composed_cols: Option<Number>,
    composed_cols_sample_count: u64,
    composed_matches_pty: Option<bool>,
}

impl ComposedFields {
    fn new(measured: Option<&ComposedWidth>, pty_cols: Option<u32>) -> Self {
        let Some(measured) = measured else {
            return Self::default();
        };
        let composed_cols = measured.composed_cols.map(Number::get);
        Self {
            composed_cols: measured.composed_cols,
            composed_cols_sample_count: measured.sample_count,
            composed_matches_pty: composed_matches_pty(composed_cols, pty_cols.map(f64::from)),
        }
    }
}

/// A terminal a window shows, beside what the app knows of it.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct JoinedFields<'main> {
    pty: Option<&'main SessionDimensions>,
    pty_matches_grid: Option<bool>,
    cols_drift: Option<Number>,
    #[serde(flatten)]
    composed: ComposedFields,
}

/// A session no window shows.
#[derive(Serialize)]
struct UnmountedSession<'main> {
    #[serde(flatten)]
    dimensions: &'main SessionDimensions,
    #[serde(flatten)]
    composed: ComposedFields,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TerminalState<'main> {
    ts: String,
    terminals: Vec<Map<String, Value>>,
    unmounted_sessions: Vec<UnmountedSession<'main>>,
    pipeline: Vec<SessionPipelineStats>,
    trace: Vec<Value>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct MainGrid {
    rows: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
    /// In UTF-16 units, whatever its name says.
    serialized_frame_bytes: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
/// Both in UTF-16 units, whatever their names say.
struct RawOutput {
    total_bytes: usize,
    tail_bytes: usize,
    tail: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TerminalForensics {
    ts: String,
    session_id: String,
    pty: Option<SessionDimensions>,
    renderer_grids: Vec<Value>,
    main_grid: MainGrid,
    raw: RawOutput,
    trace: Vec<TerminalTraceEvent>,
}

/// A list the page answered with, or an empty one.
fn list(answer: &mut Value, name: &str) -> Vec<Value> {
    match answer.get_mut(name).map(Value::take) {
        Some(Value::Array(items)) => items,
        _ => Vec::new(),
    }
}

/// `escapeControlBytes(raw)`
fn escape_control_bytes(raw: &str) -> String {
    let mut escaped = String::with_capacity(raw.len());
    for character in raw.chars() {
        match character {
            '\n' => escaped.push_str("\\n"),
            '\r' => escaped.push_str("\\r"),
            '\t' => escaped.push_str("\\t"),
            '\0'..='\x1f' | '\x7f' => {
                let _ = write!(escaped, "\\x{:02x}", u32::from(character));
            }
            _ => escaped.push(character),
        }
    }
    escaped
}

impl Inspector {
    /// `GET /terminal-state`
    pub(super) async fn terminal_state(&self) -> Answer {
        let sessions = self.sessions("Session manager is not available.")?;
        let window = self.window()?;
        let main = sessions.terminal_dimensions().await?;
        let mut composed = IndexMap::new();
        for row in main.iter().filter(|row| row.in_alt_screen) {
            let raw = sessions.raw_scrollback(&row.session_id).await?;
            let pty_cols = row.pty_cols.map(f64::from);
            let measured = blocking(move || measure_composed_cols(&raw, pty_cols)).await;
            composed.insert(row.session_id.as_str(), measured);
        }
        let mut shown = evaluate(&window.page, READ_GRIDS).await?;
        let grids = list(&mut shown, "grids");
        let mut trace = list(&mut shown, "trace");

        let mut terminals = Vec::new();
        for grid in &grids {
            let session_id = member(grid, "sessionId")?.and_then(Value::as_str);
            let grid_cols = grid.get("cols").and_then(Value::as_f64);
            let row = main
                .iter()
                .find(|row| Some(row.session_id.as_str()) == session_id);
            let pty_cols = row.and_then(|row| row.pty_cols);
            let both = pty_cols.map(f64::from).zip(grid_cols);
            let measured = session_id.and_then(|session_id| composed.get(session_id));
            let joined = json!(JoinedFields {
                pty: row,
                pty_matches_grid: both.map(|(pty, grid)| pty == grid),
                cols_drift: both.map(|(pty, grid)| Number::new(pty - grid)),
                composed: ComposedFields::new(measured, pty_cols),
            });
            let mut terminal = grid.as_object().cloned().unwrap_or_default();
            if let Value::Object(joined) = joined {
                terminal.extend(joined);
            }
            terminals.push(terminal);
        }
        let is_shown = |row: &&SessionDimensions| {
            let mut shown = grids.iter().map(|grid| grid["sessionId"].as_str());
            shown.any(|session_id| session_id == Some(&row.session_id))
        };
        let unmounted_sessions = main.iter().filter(|row| !is_shown(row));
        let unmounted_sessions = unmounted_sessions.map(|row| UnmountedSession {
            dimensions: row,
            composed: ComposedFields::new(composed.get(row.session_id.as_str()), row.pty_cols),
        });
        let ts = self.now();
        let pipeline = sessions.pipeline_stats().await?;
        let own_trace = self.app.terminal_trace(None);
        trace.splice(0..0, own_trace.iter().map(|entry| json!(entry)));
        let at = |entry: &Value| entry["ts"].as_f64().unwrap_or(0.0);
        trace.sort_by(|first, second| {
            at(first)
                .partial_cmp(&at(second))
                .unwrap_or(Ordering::Equal)
        });
        Ok(Reply::ok(&TerminalState {
            ts,
            terminals,
            unmounted_sessions: unmounted_sessions.collect(),
            pipeline,
            trace,
        }))
    }

    /// `GET /terminal-forensics?sessionId=&rawTailBytes=`
    pub(super) async fn terminal_forensics(&self, ask: &Ask) -> Answer {
        let sessions = self.sessions("Session manager is not available.")?;
        let window = self.window()?;
        let Some(session_id) = ask.text("sessionId") else {
            let detail = "sessionId is required.";
            return Err(Reply::error(400, "missing-session-id", detail));
        };
        let tail_units = ask.limit("rawTailBytes", RAW_TAIL_UNITS, RAW_TAIL_MAX_UNITS);
        let dimensions = sessions.terminal_dimensions().await?.into_iter();
        let pty = dimensions
            .into_iter()
            .find(|row| row.session_id == session_id);
        let main_grid = match sessions.serialized_frame(&session_id).await {
            Ok(frame) => {
                let cols = pty.as_ref().and_then(|pty| pty.pty_cols).unwrap_or(80);
                let rows = pty.as_ref().and_then(|pty| pty.pty_rows).unwrap_or(24);
                let draw = Arc::clone(&self.parts.frame_rows);
                blocking(move || MainGrid {
                    rows: draw(&frame, cols.max(1) as usize, rows.max(1) as usize),
                    error: None,
                    serialized_frame_bytes: js::length(&frame),
                })
                .await
            }
            Err(error) => MainGrid {
                rows: Vec::new(),
                error: Some(format!("Error: {error}")),
                serialized_frame_bytes: 0,
            },
        };
        let expression = format!(
            "(() => {{
      const readRows = window.__kangenticTerminalGridRows;
      if (typeof readRows !== 'function') return null;
      try {{ return {{ dumps: readRows({}) }}; }}
      catch (error) {{ return {{ error: String(error) }}; }}
    }})()",
            quoted(&session_id)
        );
        let mut shown = evaluate(&window.page, &expression).await?;
        let raw = sessions.raw_scrollback(&session_id).await?;
        let tail = js::last_units(&raw, tail_units as usize);
        Ok(Reply::ok(&TerminalForensics {
            ts: self.now(),
            pty,
            renderer_grids: list(&mut shown, "dumps"),
            main_grid,
            raw: RawOutput {
                total_bytes: js::length(&raw),
                tail_bytes: js::length(tail),
                tail: escape_control_bytes(tail),
            },
            trace: self.app.terminal_trace(Some(&session_id)),
            session_id,
        }))
    }
}
