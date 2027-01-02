//! `event-bridge.js`: turns one call of an agent's hook into lines of the session's `events.jsonl`.
//!
//! It knows no agent. Which fields to read, and what they mean, comes from the directives in the hook's
//! command, which `directive_builders` of `agent-common` writes.

use regress::Regex;

use kangentic_pty_lifecycle::readers::wsl_hook_inbox::HookEvent;
use kangentic_shared_domain::js;

use super::background::{command_opts_out, is_shell_id, match_background_call};
use super::json::{
    Json, Members, Units, first, list_includes, plain_text, same, shown, units, value_at_path,
};
use super::spec;

/// The longest value the bridge takes out of a payload. It fits a Bash command, whose content is read again
/// for `git push` and the flag that says a command holds no task.
pub const FIELD_CAP: usize = 2000;

/// How much of a payload goes into `hookContext`.
const CONTEXT_CAP: usize = 2048;

/// How much of a tool's answer is searched for links, how many are kept, and how long one can be.
const URL_SCAN_CAP: usize = 64 * 1024;
const URL_LIMIT: usize = 10;
const URL_CAP: usize = 2048;
/// The title a publish gives its link: a name for a row in a list.
const URL_TITLE_CAP: usize = 200;

/// The kinds a permission wait may report (`PermissionWaitKind`).
const WAIT_KINDS: [&str; 2] = ["question", "approval"];

fn capped(value: &Json) -> Json {
    first(&value.to_text(), FIELD_CAP).into()
}

/// A value that is neither `null` nor missing.
fn given(value: Option<&Json>) -> Option<&Json> {
    value.filter(|value| **value != Json::Null)
}

/// A value JavaScript counts as true, such as a name that was set.
fn truthy(value: Option<&Json>) -> Option<&Json> {
    value.filter(|value| value.is_truthy())
}

fn is_true(value: Option<&Json>) -> bool {
    value == Some(&Json::Bool(true))
}

fn is_wait_kind(value: Option<&Json>) -> bool {
    let text = value.and_then(Json::as_text);
    text.is_some_and(|text| WAIT_KINDS.iter().any(|kind| text == units(kind)))
}

/// The first of `fields` that has a value in `container`.
fn first_given(container: Option<&Json>, fields: Option<&Json>) -> Option<Json> {
    let container = container.filter(|container| container.is_object())?;
    let fields = fields?.as_list()?;
    fields
        .iter()
        .find_map(|field| given(container.at(Some(field))))
        .map(capped)
}

/// Splits `<kind>:<base64 of JSON>`. The payload is `None` when it cannot be read.
fn decode_directive(directive: &str) -> (&str, Option<Json>) {
    match directive.split_once(':') {
        Some((kind, encoded)) if !kind.is_empty() => (kind, spec::decode(encoded).ok()),
        _ => (directive, None),
    }
}

/// A link without the punctuation after it: a sentence's full stop, or a closing bracket the link did not open.
fn trim_url_tail(candidate: &[u16]) -> &[u16] {
    let count = |bracket: u8| {
        candidate
            .iter()
            .filter(|unit| **unit == u16::from(bracket))
            .count()
    };
    let mut pairs = [(b'(', b')'), (b'[', b']'), (b'{', b'}')]
        .map(|(opener, closer)| (closer, count(closer).saturating_sub(count(opener))));
    let mut kept = candidate;
    while let Some((last, rest)) = kept.split_last() {
        let last = u8::try_from(*last).unwrap_or_default();
        let is_extra = if b".,;:!?".contains(&last) {
            true
        } else {
            let unopened = pairs
                .iter_mut()
                .find(|(closer, extra)| *closer == last && *extra > 0);
            unopened.map(|(_, extra)| *extra -= 1).is_some()
        };
        if !is_extra {
            break;
        }
        kept = rest;
    }
    kept
}

/// What `/https?:\/\/[^\s<>"'`\\]+/` stops at.
fn ends_url(unit: u16) -> bool {
    char::from_u32(u32::from(unit))
        .is_some_and(|character| js::is_space(character) || "<>\"'`\\".contains(character))
}

/// The links in a text, each once, in order.
fn urls_in(text: &[u16], limit: usize) -> Vec<Units> {
    let schemes = [units("https://"), units("http://")];
    let mut urls: Vec<Units> = Vec::new();
    let mut at = 0;
    while at < text.len() && urls.len() < limit {
        let rest = &text[at..];
        let scheme = schemes.iter().find(|scheme| rest.starts_with(scheme));
        let length = scheme.map_or(0, |scheme| {
            let tail = &rest[scheme.len()..];
            let tail = tail
                .iter()
                .position(|unit| ends_url(*unit))
                .unwrap_or(tail.len());
            if tail == 0 { 0 } else { scheme.len() + tail }
        });
        if length > 0 {
            let url = trim_url_tail(&rest[..length]);
            if url.len() <= URL_CAP && !urls.iter().any(|known| known == url) {
                urls.push(url.to_vec());
            }
        }
        at += length.max(1);
    }
    urls
}

/// `text.trim()`
fn trimmed(text: &[u16]) -> &[u16] {
    let is_space = |unit: &u16| char::from_u32(u32::from(*unit)).is_some_and(js::is_space);
    let start = text
        .iter()
        .position(|unit| !is_space(unit))
        .unwrap_or(text.len());
    let end = text
        .iter()
        .rposition(|unit| !is_space(unit))
        .map_or(start, |last| last + 1);
    &text[start..end]
}

/// `new RegExp(pattern)`. `None` is a pattern JavaScript refuses.
fn compile(pattern: &[u16]) -> Option<Regex> {
    let units = pattern.iter().map(|unit| u32::from(*unit));
    Regex::from_unicode(units, regress::Flags::default()).ok()
}

/// One call while its directives run, in the order they are listed.
struct Transform<'call> {
    /// What the CLI gave the hook, unless it is something JavaScript counts as false.
    context: Option<&'call Json>,
    now: f64,
    log_error: &'call dyn Fn(&str),
    event: Members,
    /// A gate kept the hook's own event out. What is reported beside it still goes in.
    suppressed: bool,
    /// The call is not the session's own, so nothing of it goes in.
    dropped: bool,
    /// Written before the hook's own event.
    appended: Vec<Members>,
    /// Written after it: a wait must follow its tool's start, which clears any pending wait.
    trailing: Vec<Members>,
}

impl<'call> Transform<'call> {
    fn beside(&self, kind: &str) -> Members {
        let mut event = Members::new();
        event.set("ts", self.now);
        event.set("type", kind);
        event
    }

    fn field(&self, key: Option<&Json>) -> Option<&'call Json> {
        self.context?.at(key)
    }

    fn tool_name(&self) -> Option<&'call Json> {
        self.context?.named("tool_name")
    }

    /// `event[name] = value`, where a missing value is `undefined`.
    fn assign(&mut self, name: &str, value: Option<&Json>) {
        match value {
            Some(value) => self.event.set(name, value.clone()),
            None => self.event.unset(name),
        }
    }

    fn set_once(&mut self, name: &str, value: Option<Json>) {
        if let Some(value) = value
            && self.event.named(name).is_none()
        {
            self.event.set(name, value);
        }
    }

    fn detail(&self) -> Option<&[u16]> {
        self.event.named("detail")?.as_text()
    }

    /// The payload itself, or the member of it that `nested` names.
    fn container(&self, nested: Option<&Json>) -> Option<&'call Json> {
        match truthy(nested) {
            Some(nested) => self.field(Some(nested)),
            None => self.context,
        }
    }

    /// Whether the event's detail matches the directive's pattern.
    fn detail_matches(&self, kind: &str, payload: &Json) -> bool {
        let (Some(detail), Some(pattern)) = (
            self.detail(),
            payload.named("pattern").and_then(Json::as_text),
        ) else {
            return false;
        };
        if let Some(regex) = compile(pattern) {
            return regex.find_from_ucs2(detail, 0).next().is_some();
        }
        (self.log_error)(&format!("invalid {kind} pattern: {}", plain_text(pattern)));
        false
    }

    fn apply(&mut self, kind: &str, payload: &Json) {
        let named = |name: &str| payload.named(name);
        match kind {
            "extractTool" => {
                if let Some(tool) = given(self.field(truthy(named("field")))) {
                    self.event.set("tool", capped(tool));
                }
            }
            "extractToolPath" => {
                if let Some(tool) = given(value_at_path(self.context, named("path"))) {
                    self.event.set("tool", capped(tool));
                }
            }
            "extractToolId" => {
                let id = first_given(self.container(named("nested")), named("fields"));
                self.set_once("toolId", id);
            }
            "extractSubagentId" => {
                let id = first_given(self.context, named("fields"));
                self.set_once("subagentId", id);
            }
            "extractHolderTimeout" => self.extract_holder_timeout(payload),
            "extractShellOutputPath" => self.extract_shell_output_path(payload),
            "extractPlanMode" => self.extract_plan_mode(payload),
            "extractDetail" | "extractDetailWhenTool" => {
                let is_for_tool =
                    truthy(named("whenTool")).is_none_or(|tool| same(self.tool_name(), Some(tool)));
                if is_for_tool {
                    let detail = first_given(self.container(named("nested")), named("fields"));
                    self.set_once("detail", detail);
                }
            }
            "extractDetailPath" => {
                let detail = first_given(
                    value_at_path(self.context, named("parents")),
                    named("fields"),
                );
                self.set_once("detail", detail);
            }
            "captureHookContext" => self.capture_context(),
            "captureHookContextFields" => self.capture_context_fields(named("fields")),
            "setDetail" => {
                if let Some(value) = given(named("value")) {
                    self.event.set("detail", capped(value));
                }
            }
            "setTypeWhen" => self.set_type_when(payload),
            "markSubagentLaunch" => {
                let tool = self.tool_name().filter(|tool| tool.as_text().is_some());
                if list_includes(named("tools"), tool) {
                    self.event.set("launchesSubagent", true);
                }
            }
            "markCommandDetail" => self.mark_command_detail(payload),
            "setToolWhen" => self.set_tool_when(payload),
            "setTypeWhenDetailContains" => {
                let lowered = |text: &str| text.to_lowercase();
                let contains = lowered(&shown(named("contains")));
                if let Some(to) = truthy(named("to"))
                    && self
                        .detail()
                        .is_some_and(|detail| lowered(&plain_text(detail)).contains(&contains))
                {
                    self.event.set("type", to.clone());
                }
            }
            "setTypeWhenDetailMatches" => {
                if let Some(to) = truthy(named("to"))
                    && self.detail_matches(kind, payload)
                {
                    self.event.set("type", to.clone());
                }
            }
            "extractDetailPattern" => self.extract_detail_pattern(payload),
            "emitOnlyWhenDetailMatches" => {
                if !self.detail_matches(kind, payload) {
                    self.suppressed = true;
                }
            }
            "appendBackgroundLaunch" => {
                self.append_background_call("background_shell_start", payload)
            }
            "appendBackgroundStop" => self.append_background_call("background_shell_end", payload),
            "appendBackgroundHold" => self.append_background_hold(payload),
            "dropWhenFieldsDiffer" => {
                let text_of = |name: &str| {
                    let key = named(name).filter(|key| key.as_text().is_some());
                    self.field(key).and_then(Json::as_text)
                };
                if let (Some(value), Some(other)) = (text_of("field"), text_of("otherField"))
                    && value != other
                {
                    self.dropped = true;
                }
            }
            "setWaitKind" => {
                if is_wait_kind(named("kind")) {
                    self.assign("waitKind", named("kind"));
                } else {
                    (self.log_error)(&format!(
                        "invalid setWaitKind kind: {}",
                        shown(named("kind"))
                    ));
                }
            }
            "setWaitKindWhen" => {
                if !is_wait_kind(named("to")) {
                    (self.log_error)(&format!(
                        "invalid setWaitKindWhen kind: {}",
                        shown(named("to"))
                    ));
                    return;
                }
                let value = given(value_at_path(self.context, named("path")))
                    .filter(|value| !value.is_object());
                if value.is_some_and(|value| {
                    named("equals").and_then(Json::as_text) == Some(&value.to_text())
                }) {
                    self.assign("waitKind", named("to"));
                }
            }
            "appendPermissionWaitForTool" => self.append_permission_wait(payload),
            "extractToolUrls" => self.extract_tool_urls(payload),
            // The program prints the reply. It adds nothing to the event.
            "replyJson" => {}
            _ => (self.log_error)(&format!("unknown directive kind: {kind}")),
        }
    }

    /// How long a background command lets itself run. One that runs until it is stopped reports nothing.
    fn extract_holder_timeout(&mut self, payload: &Json) {
        let named = |name: &str| payload.named(name);
        if self.context.is_none() || !same(self.tool_name(), named("whenTool")) {
            return;
        }
        let Some(field) = truthy(named("field")) else {
            return;
        };
        let Some(container) = self
            .container(named("nested"))
            .filter(|container| container.is_object())
        else {
            return;
        };
        if is_true(container.at(truthy(named("unlessField")))) {
            return;
        }
        let limit = container.at(Some(field)).map_or(f64::NAN, Json::to_number);
        if limit.is_finite() && limit > 0.0 {
            self.event.set("expiresAfterMs", limit);
        }
    }

    /// Where a background command writes its output. A path that is too long is left out, because a cut one names
    /// another file.
    fn extract_shell_output_path(&mut self, payload: &Json) {
        let container = self.container(payload.named("nested"));
        let path = container
            .filter(|container| container.is_object())
            .and_then(|container| container.at(payload.named("field"))?.as_text())
            .filter(|path| !path.is_empty() && path.len() <= FIELD_CAP);
        if let Some(path) = path {
            self.event.set("shellOutputPath", path.to_vec());
        }
    }

    /// Whether the agent is in plan mode. `unlessField` marks a payload that is not the session's own.
    fn extract_plan_mode(&mut self, payload: &Json) {
        let plan_values = payload.named("planValues");
        if plan_values.and_then(Json::as_list).is_none()
            || given(self.field(truthy(payload.named("unlessField")))).is_some()
        {
            return;
        }
        let mode = self.field(truthy(payload.named("field")));
        if let Some(mode) = mode.filter(|mode| mode.as_text().is_some()) {
            let is_plan = list_includes(plan_values, Some(mode));
            self.event.set("planMode", is_plan);
        }
    }

    fn capture_context(&mut self) {
        if let Some(context) = self.context.filter(|context| context.key_count() > 0) {
            let context = units(&context.stringify());
            self.event.set("hookContext", first(&context, CONTEXT_CAP));
        }
    }

    /// Only the named texts, never the rest of the payload, which can hold a prompt or an email address.
    fn capture_context_fields(&mut self, fields: Option<&Json>) {
        let fields = fields.and_then(Json::as_list).unwrap_or_default();
        let mut picked = Members::new();
        for field in fields.iter().filter_map(Json::as_text) {
            if let Some(text) = self
                .context
                .and_then(|context| context.get(field)?.as_text())
            {
                picked.insert(field.to_vec(), first(text, FIELD_CAP).into());
            }
        }
        if !picked.is_empty() {
            self.event
                .set("hookContext", Json::from(picked).stringify().as_str());
        }
    }

    fn set_type_when(&mut self, payload: &Json) {
        let named = |name: &str| payload.named(name);
        if truthy(named("whenTool")).is_some_and(|tool| !same(self.tool_name(), Some(tool))) {
            return;
        }
        let (container, field) = match truthy(named("nested")) {
            Some(nested) => {
                let part = |index: usize| nested.as_list().and_then(|parts| parts.get(index));
                (self.field(part(0)), part(1))
            }
            None => (self.context, named("field")),
        };
        let Some(container) = container.filter(|container| container.is_object()) else {
            return;
        };
        let value = container
            .at(field)
            .map_or_else(|| units("undefined"), Json::to_text);
        if named("equals").and_then(Json::as_text) == Some(&value) {
            self.assign("type", named("to"));
        }
    }

    /// A command of one word (`make`) looks like a shell's id, so what reads the event cannot tell the two apart.
    fn mark_command_detail(&mut self, payload: &Json) {
        let named = |name: &str| payload.named(name);
        let is_start = self.event.named("type").and_then(Json::as_text)
            == Some(&units("background_shell_start"));
        let Some(nested) = named("nested").and_then(Json::as_list).filter(|_| is_start) else {
            return;
        };
        if self.context.is_none() || !same(self.tool_name(), named("whenTool")) {
            return;
        }
        let command = self
            .field(nested.first())
            .filter(|container| container.is_object())
            .and_then(|container| container.at(nested.get(1))?.as_text());
        let is_command =
            command.is_some_and(|command| self.detail() == Some(first(command, FIELD_CAP)));
        if is_command {
            self.event.set("detailIsCommand", true);
        }
    }

    /// Renames one outcome of a tool, told apart by how a text in its answer starts.
    fn set_tool_when(&mut self, payload: &Json) {
        let named = |name: &str| payload.named(name);
        let Some([parent, field, ..]) = named("nested").and_then(Json::as_list) else {
            return;
        };
        let tool = match named("toolField").and_then(Json::as_text) {
            Some(field) => self.context.and_then(|context| context.get(field)),
            None => self.tool_name(),
        };
        if self.context.is_none() || !same(tool, named("whenTool")) {
            return;
        }
        let value = self
            .field(Some(parent))
            .filter(|container| container.is_object())
            .and_then(|container| container.at(Some(field))?.as_text());
        let start = named("startsWith").and_then(Json::as_text);
        if let (Some(value), Some(start)) = (value, start)
            && value.starts_with(start)
        {
            self.assign("tool", named("to"));
        }
    }

    fn extract_detail_pattern(&mut self, payload: &Json) {
        if self.event.named("detail").is_some() {
            return;
        }
        let field = payload
            .named("field")
            .filter(|field| field.as_text().is_some());
        let pattern = payload.named("pattern").and_then(Json::as_text);
        let (Some(value), Some(pattern)) = (self.field(field).and_then(Json::as_text), pattern)
        else {
            return;
        };
        let Some(regex) = compile(pattern) else {
            let pattern = plain_text(pattern);
            (self.log_error)(&format!("invalid extractDetailPattern pattern: {pattern}"));
            return;
        };
        let found = regex.find_from_ucs2(value, 0).next();
        if let Some(group) = found.and_then(|found| found.group(1)) {
            self.event.set("detail", first(&value[group], FIELD_CAP));
        }
    }

    /// A background command that started or stopped, beside the tool's own event. It carries no `toolId`: the
    /// tool's event closes the pending tool, and a second one would count it twice.
    fn append_background_call(&mut self, kind: &str, payload: &Json) {
        let Some(call) = match_background_call(self.context, payload) else {
            return;
        };
        let mut event = self.beside(kind);
        event.set("tool", first(&call.tool, FIELD_CAP));
        event.set("detail", call.id);
        if kind == "background_shell_start" && command_opts_out(self.context, payload) {
            event.set("noActivityHold", true);
        }
        self.appended.push(event);
    }

    /// "Is everything done" as one boolean at the turn's end: false opens the one hold, and true closes it.
    fn append_background_hold(&mut self, payload: &Json) {
        let hold = payload.named("holdId").and_then(Json::as_text);
        let Some(hold) = hold.filter(|hold| is_shell_id(hold)) else {
            let payload = payload.stringify();
            (self.log_error)(&format!("invalid appendBackgroundHold payload: {payload}"));
            return;
        };
        let Some(Json::Bool(settled)) = value_at_path(self.context, payload.named("path")) else {
            return;
        };
        let mut event = self.beside(if *settled {
            "background_shell_end"
        } else {
            "background_shell_start"
        });
        event.set("detail", hold);
        if let Some(Json::Number(limit)) = payload.named("expiresAfterMs")
            && !settled
            && limit.is_finite()
            && *limit > 0.0
        {
            event.set("expiresAfterMs", *limit);
        }
        self.appended.push(event);
    }

    /// One program writes the tool's start and the wait, in order. A CLI that runs its hooks side by side could
    /// otherwise land the wait first.
    fn append_permission_wait(&mut self, payload: &Json) {
        let tool = payload
            .named("tool")
            .filter(|tool| tool.as_text().is_some());
        let (Some(tool), true) = (tool, is_wait_kind(payload.named("waitKind"))) else {
            let payload = payload.stringify();
            (self.log_error)(&format!(
                "invalid appendPermissionWaitForTool payload: {payload}"
            ));
            return;
        };
        if !same(
            value_at_path(self.context, payload.named("toolPath")),
            Some(tool),
        ) {
            return;
        }
        let mut event = self.beside("idle");
        event.set("detail", "permission");
        event.set("tool", capped(tool));
        if let Some(kind) = payload.named("waitKind") {
            event.set("waitKind", kind.clone());
        }
        self.trailing.push(event);
    }

    /// The links a publishing tool answered with. A publish with no link says so (`urlsMissing`), so whoever
    /// waits on it can tell an answer it could not read from a publish that never ran.
    fn extract_tool_urls(&mut self, payload: &Json) {
        let named = |name: &str| payload.named(name);
        let tool_field = named("toolField").filter(|field| field.as_text().is_some());
        if !list_includes(named("tools"), self.field(tool_field)) {
            return;
        }
        if named("actionPath").and_then(Json::as_list).is_some() {
            let is_publish = match given(value_at_path(self.context, named("actionPath"))) {
                Some(action) => list_includes(named("actions"), Some(action)),
                None => is_true(named("allowNoAction")),
            };
            if !is_publish {
                return;
            }
        }
        let text =
            given(value_at_path(self.context, named("responsePath"))).map(
                |response| match response {
                    Json::Text(text) => text.clone(),
                    other => units(&other.stringify()),
                },
            );
        // An answer names what it published first, and can go on to name other things.
        let limit = match named("limit") {
            Some(Json::Number(limit)) if *limit > 0.0 && limit.fract() == 0.0 => {
                URL_LIMIT.min(*limit as usize)
            }
            _ => URL_LIMIT,
        };
        let urls = text
            .map(|text| urls_in(first(&text, URL_SCAN_CAP), limit))
            .unwrap_or_default();
        if urls.is_empty() {
            self.event.set("urlsMissing", true);
            return;
        }
        self.event.set(
            "urls",
            Json::List(urls.into_iter().map(Json::Text).collect()),
        );
        let title = value_at_path(self.context, named("titlePath")).and_then(Json::as_text);
        if let Some(title) = title.map(trimmed).filter(|title| !title.is_empty()) {
            self.event.set("urlsTitle", first(title, URL_TITLE_CAP));
        }
    }
}

/// `transformHookEvent(options)`: the lines one hook call reports, in the order they are written.
///
/// First what is reported beside the hook's own event, then that event unless a gate kept it out, then a
/// permission wait that has to follow it.
#[must_use]
pub fn transform_hook_event(call: &HookEvent<'_>, log_error: &dyn Fn(&str)) -> Vec<String> {
    let context = Json::parse(call.input).ok().filter(Json::is_truthy);
    let mut event = Members::new();
    event.set("ts", call.now_ms);
    event.set("type", call.event_type);
    let mut transform = Transform {
        context: context.as_ref(),
        now: call.now_ms,
        log_error,
        event,
        suppressed: false,
        dropped: false,
        appended: Vec::new(),
        trailing: Vec::new(),
    };
    for directive in &call.directives {
        let (kind, payload) = decode_directive(directive);
        match payload.filter(Json::is_object) {
            Some(payload) => transform.apply(kind, &payload),
            None => log_error(&format!("malformed directive: {directive}")),
        }
    }
    if transform.dropped {
        return Vec::new();
    }
    // Adapters read the agent's own session id out of the start's whole payload.
    if call.event_type == "session_start" && !transform.suppressed {
        transform.capture_context();
    }
    let own = (!transform.suppressed).then_some(transform.event);
    transform
        .appended
        .into_iter()
        .chain(own)
        .chain(transform.trailing)
        .map(|event| Json::Object(event).stringify())
        .collect()
}

/// `hookReplyFrom(directives)`: what a `replyJson` directive asks the hook to print.
#[must_use]
pub fn hook_reply_from(directives: &[&str]) -> Option<String> {
    let is_reply = |directive: &&&str| decode_directive(directive).0 == "replyJson";
    let (_, payload) = decode_directive(directives.iter().find(is_reply)?);
    let payload = payload?;
    let reply = payload.named("reply").filter(|reply| reply.is_object())?;
    Some(reply.stringify())
}
