//! What one turn looks like. The rest of `ConversationView.tsx`.

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_domain::agent::humanize_model_id;
use kangentic_shared_domain::conversation::{
    DiffLineType, FileEdit, compute_line_diff, diff_stats, parse_file_edit_tool,
    plan_approval_message, presented_plan, render_assistant_blocks_markdown,
};
use kangentic_shared_domain::js;
use kangentic_shared_domain::terminal::strip_ansi_escapes;
use kangentic_shared_types::{
    OrUnknown, TaskReportColumn, TranscriptBlock, TranscriptEntry, TranscriptSystemSubtype,
};
use kangentic_ui_common::header_action_button::{HeaderActionButton, HeaderActionSize, SizedIcon};
use kangentic_ui_common::isolated_badge::IsolatedIcon;
use kangentic_ui_common::list_keys::unique_keys;
use kangentic_ui_common::markdown_renderer::MarkdownRenderer;
use kangentic_ui_common::page::Timeout;
use kangentic_ui_common::swimlane_icons::{ColumnGlyph, ColumnIcon};
use kangentic_ui_hooks::datetime::LocalTime;
use kangentic_ui_hooks::reactive::use_memo_with;
use kangentic_ui_kit::icon::{
    BOT, CHECK, CHEVRON_DOWN, CHEVRON_RIGHT, COPY, FILE_TEXT, TERMINAL, USER, WRENCH,
};
use kangentic_ui_kit::{Icon, IconData};
use serde_json::Value;

use crate::conversation::display_rows::{Row, orphan_key, result_of, thinking_key};
use crate::conversation::entry::EntryParts;
use crate::page::copy_text;

/// More of a result than this shows only when the user asks. In UTF-16 units, as every length here.
const RESULT_CLAMP_CHARS: usize = 4000;
const SUMMARY_CHARS: usize = 120;
const COPIED_MS: i32 = 1500;

/// The keys of what is open. [`ConversationRow`] reads it, so a row that opens draws every row in view again, as in
/// the original.
type ExpandedKeys = Signal<HashSet<String>>;

#[component]
pub fn ConversationRow(
    row: Row,
    #[props(default)] agent_name: String,
    expanded_keys: ExpandedKeys,
    ontoggleexpanded: Callback<String>,
    /// The column whose visit begins at this row.
    divider_column: Option<TaskReportColumn>,
    #[props(default)] divider_isolated: bool,
) -> Element {
    let entry: &TranscriptEntry = &row.entry;
    match entry {
        TranscriptEntry::User { text, .. } => rsx! {
            UserRow { text: text.clone(), ts: entry.ts() }
        },
        TranscriptEntry::System { subtype, text, .. } => match divider_column {
            Some(column) => rsx! {
                RouteDividerRow { column, text: text.clone(), isolated: divider_isolated }
            },
            None => rsx! {
                SystemRow { subtype: subtype.clone(), text: text.clone() }
            },
        },
        TranscriptEntry::ToolResult { .. } => rsx! {
            OrphanToolResultRow { row, expanded_keys, ontoggleexpanded }
        },
        TranscriptEntry::Assistant {
            agent_name: own, ..
        } => {
            let agent_name = own.clone().unwrap_or(agent_name);
            rsx! {
                AssistantRow { row, agent_name, expanded_keys, ontoggleexpanded }
            }
        }
        // The original has no row for a kind it does not know, and shows nothing at all then.
        TranscriptEntry::Unknown(_) => VNode::empty(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum BadgeTone {
    Accent,
    #[default]
    Neutral,
}

/// Who a turn is from.
#[component]
fn RoleBadge(
    icon: IconData,
    label: String,
    #[props(default)] tone: BadgeTone,
    model: Option<String>,
) -> Element {
    let model = model.filter(|model| !model.is_empty());
    let friendly_model = model.map(|model| humanize_model_id(&model).unwrap_or(model));
    rsx! {
        span {
            class: match tone {
                BadgeTone::Accent => {
                    "inline-flex items-center gap-1 rounded-full border px-2 py-0.5 text-[11px] font-semibold border-accent/30 bg-accent/15 text-accent"
                }
                BadgeTone::Neutral => {
                    "inline-flex items-center gap-1 rounded-full border px-2 py-0.5 text-[11px] font-semibold border-edge/60 bg-surface-hover/60 text-fg-muted"
                }
            },
            Icon { icon, size: 12.0 }
            {label}
        }
        if let Some(model) = friendly_model {
            span { class: "text-[11px] text-fg-muted", {model} }
        }
    }
}

/// The line over a turn. Its children are who it is from.
#[component]
fn MessageHeader(ts: f64, copy_text: String, children: Element) -> Element {
    rsx! {
        div { class: "mb-2 flex items-center gap-2",
            {children}
            if ts > 0.0 {
                span { class: "text-[11px] text-fg-disabled whitespace-nowrap", {LocalTime::now().format_time(ts)} }
            }
            div { class: "flex-1" }
            if !copy_text.is_empty() {
                CopyIconButton { text: copy_text }
            }
        }
    }
}

#[component]
fn CopyIconButton(text: String) -> Element {
    let mut copied = use_signal(|| false);
    let timer = use_hook(|| Rc::new(RefCell::new(None::<Timeout>)));
    use_drop({
        let timer = Rc::clone(&timer);
        move || drop(timer.take())
    });
    let handle_copy = move |_| {
        let (written, timer) = (copy_text(&text), Rc::clone(&timer));
        spawn(async move {
            if written.await {
                copied.set(true);
                let back = Timeout::new(COPIED_MS, move || copied.set(false));
                drop(timer.replace(back));
            }
        });
    };
    let icon = if copied() {
        SizedIcon::drawn(|size| {
            rsx! {
                Icon { icon: CHECK, size, class: "text-green-400" }
            }
        })
    } else {
        COPY.into()
    };
    rsx! {
        HeaderActionButton {
            icon,
            onclick: handle_copy,
            size: HeaderActionSize::Small,
            tip: t!("Copy message"),
            test_id: "conversation-message-copy",
            class: "!border-edge/60 opacity-0 group-hover/message:opacity-100 focus-visible:opacity-100",
        }
    }
}

#[component]
fn UserRow(text: String, ts: f64) -> Element {
    let clean = strip_ansi_escapes(&text);
    rsx! {
        div { "data-testid": "conversation-row-user",
            MessageHeader { ts, copy_text: clean.clone(),
                RoleBadge { icon: USER, label: t!("You"), tone: BadgeTone::Accent }
            }
            div { class: "text-sm text-fg",
                MarkdownRenderer { content: clean }
            }
        }
    }
}

/// When Aider said its chat started: `/^Aider chat started at (.+)$/`.
fn aider_start_time(text: &str) -> Option<&str> {
    let time = text.strip_prefix("Aider chat started at ")?;
    let is_one_line = !time.contains(['\n', '\r', '\u{2028}', '\u{2029}']);
    (is_one_line && !time.is_empty()).then_some(time)
}

/// The words of a line between turns, in the user's language where they are the app's own.
fn system_label(subtype: &OrUnknown<TranscriptSystemSubtype>, text: &str) -> String {
    let clean = strip_ansi_escapes(text);
    let clean = js::trim(&clean);
    match subtype {
        OrUnknown::Known(TranscriptSystemSubtype::Compaction) => t!("Conversation compacted"),
        OrUnknown::Known(TranscriptSystemSubtype::Command) => {
            t!("[command] {commandText}", commandText = clean)
        }
        OrUnknown::Known(
            TranscriptSystemSubtype::SessionBoundary | TranscriptSystemSubtype::Truncated,
        ) => match (clean, aider_start_time(clean)) {
            ("New session", _) => t!("New session"),
            ("Resumed session", _) => t!("Resumed session"),
            ("Session resumed", _) => t!("Session resumed"),
            (_, Some(time)) => t!(
                "Aider chat started at {aiderStartTime}",
                aiderStartTime = time
            ),
            _ => clean.to_owned(),
        },
        OrUnknown::Known(TranscriptSystemSubtype::CommandOutput) | OrUnknown::Unknown(_) => {
            t!("Command output")
        }
    }
}

#[component]
fn SystemRow(subtype: OrUnknown<TranscriptSystemSubtype>, text: String) -> Element {
    rsx! {
        div {
            class: "flex items-center gap-3 py-1 text-fg-disabled",
            "data-testid": "conversation-row-system",
            div { class: "flex-1 h-px bg-edge/50" }
            span { class: "text-[11px] uppercase tracking-wider whitespace-nowrap", {system_label(&subtype, &text)} }
            div { class: "flex-1 h-px bg-edge/50" }
        }
    }
}

#[component]
fn RouteDividerRow(column: TaskReportColumn, text: String, isolated: bool) -> Element {
    let glyph = ColumnIcon {
        icon: column.icon,
        role: column.role,
    };
    rsx! {
        div {
            class: "flex items-center gap-3 py-1 text-fg-faint",
            "data-testid": "conversation-row-route-divider",
            div { class: "flex-1 h-px bg-edge/70" }
            span { class: "inline-flex items-center gap-2 text-[11px] uppercase tracking-wider whitespace-nowrap",
                ColumnGlyph { column: glyph, size: 12.0, color: column.color }
                {text}
                if isolated {
                    IsolatedIcon { size: 11.0, explained: true, inherit_tone: true }
                }
            }
            div { class: "flex-1 h-px bg-edge/70" }
        }
    }
}

fn blocks_of(row: &Row) -> &[TranscriptBlock] {
    let entry: &TranscriptEntry = &row.entry;
    match entry {
        TranscriptEntry::Assistant { blocks, .. } => blocks,
        _ => &[],
    }
}

/// A tool call. A block of a kind this version does not know shows as one, with what it has of its parts.
struct ToolCall<'a> {
    id: &'a str,
    name: &'a str,
    input: Option<&'a Value>,
}

fn tool_call(row: &Row, index: usize) -> ToolCall<'_> {
    match blocks_of(row).get(index) {
        Some(TranscriptBlock::ToolUse {
            id, name, input, ..
        }) => ToolCall {
            id,
            name,
            input: Some(input),
        },
        Some(TranscriptBlock::Unknown(value)) => {
            let text = |name: &str| value.get(name).and_then(Value::as_str).unwrap_or_default();
            ToolCall {
                id: text("id"),
                name: text("name"),
                input: value.get("input"),
            }
        }
        _ => ToolCall {
            id: "",
            name: "",
            input: None,
        },
    }
}

#[component]
fn AssistantRow(
    row: Row,
    agent_name: String,
    expanded_keys: ExpandedKeys,
    ontoggleexpanded: Callback<String>,
) -> Element {
    let copy_text = use_memo_with(row.clone(), |row| {
        render_assistant_blocks_markdown(blocks_of(row), &row.results.by_use_id())
    });
    let entry: &TranscriptEntry = &row.entry;
    let model = match entry {
        TranscriptEntry::Assistant { model, .. } => model.clone(),
        _ => None,
    };
    let is_open = |key: &str| expanded_keys.read().contains(key);
    let label = if agent_name.is_empty() {
        t!("Agent")
    } else {
        agent_name
    };
    // A text has the key of its place and a call that of its id, as in the original. An id can come twice in a turn.
    let count = blocks_of(&row).len();
    let call_keys = unique_keys((0..count).map(|index| tool_call(&row, index).id));
    let blocks = blocks_of(&row).iter().zip(call_keys).enumerate();
    let blocks = blocks.map(|(index, (block, call_key))| {
        match block {
            TranscriptBlock::Text { text } => {
                return rsx! {
                    div { key: "text-{index}", class: "text-sm text-fg-secondary",
                        MarkdownRenderer { content: strip_ansi_escapes(text) }
                    }
                };
            }
            TranscriptBlock::Thinking { text } => {
                let key = thinking_key(&row.uuid, index);
                return rsx! {
                    ThinkingBlock {
                        key: "think-{index}",
                        text: text.clone(),
                        expanded: is_open(&key),
                        ontoggle: move |()| ontoggleexpanded.call(key.clone()),
                    }
                };
            }
            TranscriptBlock::ToolUse { .. } | TranscriptBlock::Unknown(_) => {}
        }
        let call = tool_call(&row, index);
        let result = row.results.get(call.id);
        let has_plan = call
            .input
            .is_some_and(|input| presented_plan(input, result.as_ref()).is_some());
        if has_plan {
            let collapse_key = format!("{}:collapsed", call.id);
            return rsx! {
                PlanCard {
                    key: "plan-{call_key}",
                    row: row.clone(),
                    index,
                    expanded: !is_open(&collapse_key),
                    ontoggle: move |()| ontoggleexpanded.call(collapse_key.clone()),
                }
            };
        }
        let id = call.id.to_owned();
        rsx! {
            ToolCallCard {
                key: "tool-{call_key}",
                row: row.clone(),
                index,
                expanded: is_open(&id),
                ontoggle: move |()| ontoggleexpanded.call(id.clone()),
            }
        }
    });
    rsx! {
        div { "data-testid": "conversation-row-assistant",
            MessageHeader { ts: entry.ts(), copy_text,
                RoleBadge { icon: BOT, label, model }
            }
            div { class: "space-y-2", {blocks} }
        }
    }
}

/// The arrow of something that opens.
#[component]
fn Chevron(expanded: bool, #[props(default)] class: String) -> Element {
    rsx! {
        Icon { icon: if expanded { CHEVRON_DOWN } else { CHEVRON_RIGHT }, size: 13.0, class }
    }
}

const CHEVRON_CLASS: &str = "flex-shrink-0 text-fg-muted";

#[component]
fn ThinkingBlock(text: String, expanded: bool, ontoggle: Callback<()>) -> Element {
    rsx! {
        div {
            class: "rounded bg-surface-hover/30 px-2 py-1",
            "data-testid": "conversation-thinking",
            button {
                r#type: "button",
                onclick: move |_| ontoggle.call(()),
                "aria-expanded": expanded.to_string(),
                class: "flex items-center gap-1 text-xs text-fg-disabled hover:text-fg-muted transition-colors",
                "data-testid": "conversation-thinking-toggle",
                Chevron { expanded }
                {t!("Thinking")}
            }
            if expanded {
                div { class: "mt-1 text-xs text-fg-muted whitespace-pre-wrap font-mono",
                    {js::trim(&strip_ansi_escapes(&text)).to_owned()}
                }
            }
        }
    }
}

/// A plan the agent presented: the block at `index` of the turn.
#[component]
fn PlanCard(row: Row, index: usize, expanded: bool, ontoggle: Callback<()>) -> Element {
    let call = tool_call(&row, index);
    let result = row.results.get(call.id);
    let plan = call
        .input
        .and_then(|input| presented_plan(input, result.as_ref()));
    let approval = result.as_ref().and_then(|result| result.approval);
    let approval = approval.filter(|approval| !approval.as_str().is_empty());
    let ts = result.as_ref().and_then(|result| result.ts);
    rsx! {
        div {
            class: "rounded border border-edge/60 bg-surface-hover/30",
            "data-testid": "conversation-plan-card",
            button {
                r#type: "button",
                onclick: move |_| ontoggle.call(()),
                "aria-expanded": expanded.to_string(),
                class: "flex w-full items-center gap-2 px-2 py-1.5 text-left text-xs",
                "data-testid": "conversation-plan-toggle",
                Chevron { expanded, class: CHEVRON_CLASS }
                Icon { icon: FILE_TEXT, size: 13.0, class: "flex-shrink-0 text-fg-muted" }
                span { class: "text-[13px] font-semibold text-fg", {t!("Plan")} }
                if let Some(approval) = approval {
                    span {
                        class: "rounded-full bg-surface-raised px-1.5 py-0.5 text-[11px] font-medium text-fg-secondary",
                        "data-testid": "conversation-plan-approval",
                        {plan_approval_message(approval).show()}
                    }
                }
                if let Some(ts) = ts {
                    span { class: "ml-auto flex-shrink-0 text-fg-muted", {LocalTime::now().format_time(ts)} }
                }
            }
            if expanded {
                div {
                    class: "pb-2.5 pl-[30px] pr-3.5 text-sm text-fg-secondary",
                    "data-testid": "conversation-plan-body",
                    MarkdownRenderer { content: strip_ansi_escapes(plan.unwrap_or_default()) }
                }
            }
        }
    }
}

/// A tool call: the block at `index` of the turn.
#[component]
fn ToolCallCard(row: Row, index: usize, expanded: bool, ontoggle: Callback<()>) -> Element {
    let mut shows_full_result = use_signal(|| false);
    let (file_edit, stats) = use_memo_with((row.clone(), index), |(row, index)| {
        let file_edit = tool_call(row, *index)
            .input
            .and_then(parse_file_edit_tool)
            .map(Rc::new);
        let stats = file_edit.as_ref().map(|edit| diff_stats(&edit.hunks));
        (file_edit, stats)
    });
    let call = tool_call(&row, index);
    let summary = match &file_edit {
        Some(edit) => basename(edit.file_path.as_deref()),
        None => call.input.map_or_else(String::new, summarize_input),
    };
    let result = row.results.get(call.id);
    let is_error = result.as_ref().is_some_and(|result| result.is_error);
    let has_result = result.is_some() && (file_edit.is_none() || is_error);
    let content = result.map_or_else(String::new, |result| strip_ansi_escapes(result.content));
    let length = js::length(&content);
    let is_clamped = length > RESULT_CLAMP_CHARS;
    let shown = if is_clamped && !shows_full_result() {
        first_units(&content, RESULT_CLAMP_CHARS)
    } else {
        content
    };
    rsx! {
        div {
            class: card_class(is_error),
            "data-testid": "conversation-tool-card",
            button {
                r#type: "button",
                onclick: move |_| ontoggle.call(()),
                "aria-expanded": expanded.to_string(),
                class: "flex w-full items-center gap-2 px-2 py-1.5 text-left",
                "data-testid": "conversation-tool-toggle",
                Chevron { expanded, class: CHEVRON_CLASS }
                Icon { icon: WRENCH, size: 12.0, class: "flex-shrink-0 text-fg-muted" }
                span { class: "font-mono font-medium text-fg-secondary flex-shrink-0", {call.name.to_owned()} }
                span { class: "text-fg-disabled truncate min-w-0", {summary} }
                if stats.is_some() || is_error {
                    span { class: "ml-auto flex flex-shrink-0 items-center gap-2 text-[11px] font-mono",
                        if let Some(stats) = stats.filter(|stats| stats.added > 0) {
                            span { class: "text-green-400", "+" "{stats.added}" }
                        }
                        if let Some(stats) = stats.filter(|stats| stats.removed > 0) {
                            span { class: "text-red-400", "-" "{stats.removed}" }
                        }
                        if is_error {
                            span { class: "text-red-400", {t!("error")} }
                        }
                    }
                }
            }
            if expanded {
                div { class: "px-2 pb-2 space-y-2",
                    if let Some(file_edit) = file_edit {
                        DiffView { file_edit }
                    } else {
                        div {
                            div { class: "text-[11px] uppercase tracking-wider text-fg-disabled mb-0.5", {t!("Input")} }
                            pre { class: "text-xs text-fg-muted whitespace-pre-wrap break-words bg-surface-inset/40 rounded p-2 overflow-x-auto",
                                {call.input.map(js::stringify_pretty)}
                            }
                        }
                    }
                    if has_result {
                        div {
                            div {
                                class: if is_error {
                                    "text-[11px] uppercase tracking-wider mb-0.5 text-red-400"
                                } else {
                                    "text-[11px] uppercase tracking-wider mb-0.5 text-fg-disabled"
                                },
                                {if is_error { t!("Error") } else { t!("Result") }}
                            }
                            pre {
                                class: if is_error {
                                    "text-xs whitespace-pre-wrap break-words rounded p-2 overflow-x-auto text-red-300 bg-red-500/5"
                                } else {
                                    "text-xs whitespace-pre-wrap break-words rounded p-2 overflow-x-auto text-fg-muted bg-surface-inset/40"
                                },
                                {shown}
                            }
                            if is_clamped {
                                button {
                                    r#type: "button",
                                    onclick: move |_| shows_full_result.toggle(),
                                    class: "mt-1 text-[11px] text-accent hover:underline",
                                    "data-testid": "conversation-tool-show-all",
                                    {
                                        if shows_full_result() {
                                            t!("Show less")
                                        } else {
                                            t!(
                                                "{resultLength, plural, one {Show all (# char)} other {Show all (# chars)}}",
                                                resultLength = length
                                            )
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

const fn card_class(is_error: bool) -> &'static str {
    if is_error {
        "rounded border text-xs border-red-500/40 bg-red-500/5"
    } else {
        "rounded border text-xs border-edge/60 bg-surface-hover/30"
    }
}

#[component]
fn DiffView(file_edit: Rc<FileEdit>) -> Element {
    let hunks = file_edit.hunks.iter().map(|hunk| {
        let lines = compute_line_diff(&hunk.old_text, &hunk.new_text).into_iter().map(|line| {
            let (class, sign) = match line.kind {
                DiffLineType::Add => ("whitespace-pre px-2 bg-green-500/15 text-green-300", "+ "),
                DiffLineType::Remove => ("whitespace-pre px-2 bg-red-500/15 text-red-300", "- "),
                DiffLineType::Context => ("whitespace-pre px-2 text-fg-muted", "  "),
            };
            let text = if line.text.is_empty() { " " } else { line.text };
            rsx! {
                div { class,
                    span { class: "select-none opacity-50", {sign} }
                    {text.to_owned()}
                }
            }
        });
        rsx! {
            div { class: "overflow-x-auto rounded bg-surface-inset/40 py-1 font-mono text-xs leading-relaxed", {lines} }
        }
    });
    rsx! {
        div { class: "space-y-2", "data-testid": "conversation-diff", {hunks} }
    }
}

/// The result of a call that no turn shows.
#[component]
fn OrphanToolResultRow(
    row: Row,
    expanded_keys: ExpandedKeys,
    ontoggleexpanded: Callback<String>,
) -> Element {
    let key = orphan_key(&row.uuid);
    let expanded = expanded_keys.read().contains(&key);
    let result = result_of(&row.entry);
    let is_error = result.as_ref().is_some_and(|result| result.is_error);
    let content = result.map_or_else(String::new, |result| strip_ansi_escapes(result.content));
    rsx! {
        div { "data-testid": "conversation-row-tool-result",
            MessageHeader { ts: row.entry.ts(), copy_text: content.clone(),
                RoleBadge { icon: TERMINAL, label: t!("Tool result") }
            }
            div { class: card_class(is_error),
                button {
                    r#type: "button",
                    onclick: move |_| ontoggleexpanded.call(key.clone()),
                    "aria-expanded": expanded.to_string(),
                    class: "flex w-full items-center gap-2 px-2 py-1.5 text-left",
                    Chevron { expanded, class: CHEVRON_CLASS }
                    span { class: "text-fg-disabled truncate min-w-0", {first_units(&content, SUMMARY_CHARS)} }
                }
                if expanded {
                    pre { class: "px-2 pb-2 text-xs text-fg-muted whitespace-pre-wrap break-words overflow-x-auto",
                        {first_units(&content, RESULT_CLAMP_CHARS)}
                    }
                }
            }
        }
    }
}

/// `text.slice(0, units)`. Half an emoji at the cut shows as U+FFFD, as it does in the original's page.
fn first_units(text: &str, units: usize) -> String {
    let kept = js::first_units(text, units);
    let is_cut = js::length(kept) < units && kept.len() < text.len();
    if is_cut {
        format!("{kept}\u{FFFD}")
    } else {
        kept.to_owned()
    }
}

/// The last part of a path.
#[must_use]
pub fn basename(file_path: Option<&str>) -> String {
    let path = file_path.unwrap_or_default();
    let last = path.split(['/', '\\']).rfind(|segment| !segment.is_empty());
    last.unwrap_or(path).to_owned()
}

/// A tool call's input in one line.
#[must_use]
pub fn summarize_input(input: &Value) -> String {
    match input {
        Value::Null => String::new(),
        Value::String(text) => first_units(text, SUMMARY_CHARS),
        input => {
            let json = js::stringify(input);
            if js::length(&json) > SUMMARY_CHARS {
                format!("{}...", first_units(&json, SUMMARY_CHARS))
            } else {
                json
            }
        }
    }
}
