//! Makes the event of each kind of failure, in the form in which the server knows the same one of the Electron versions.

use std::borrow::Cow;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use jiff::Timestamp;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::error_reporting::{
    Capture, CaptureLevel, Captured, SENTRY_STACK_FRAME_LIMIT,
};
use kangentic_analytics::analytics::native_crash::{
    ARTIFACT_VIEWER_CRASH_FINGERPRINT_PREFIX, ARTIFACT_VIEWER_CRASH_MESSAGE,
    BROWSER_GUEST_CRASH_FINGERPRINT_PREFIX, BROWSER_GUEST_CRASH_MESSAGE,
};
use kangentic_analytics::analytics::renderer_classification::{
    ARTIFACT_VIEWER_RENDERER_NAME, BROWSER_GUEST_RENDERER_NAME,
};
use kangentic_analytics::analytics::run_state::Tags;
use kangentic_crash_reports::{Build, Frame, Kept, Kind, Module, Place, ProgramName, Record};
use kangentic_shared_content::error_reporting::handled_error_copy::{
    CaughtError, HandledErrorContexts,
};
use kangentic_shared_domain::js::to_iso_string;
use sentry::protocol::{
    Addr, AppContext, Attachment, AttachmentType, Context, DebugImage, DebugMeta, Event, Exception,
    Frame as SentFrame, Level, Mechanism, Stacktrace, SymbolicDebugImage, WasmDebugImage,
};
use serde_json::Value;

use crate::stack::frames_of_text;
use crate::words;

/// The names the SDK for Electron gives its processes, which `before_send` and the crash notice go by.
const MAIN_PROCESS: &str = "browser";
const PAGE_PROCESS: &str = "renderer";
/// How the SDK for Electron calls a crash that it saw happen. Without it a crash is one of an earlier run.
const SEEN_NOW: &str = "crashed";
const PANIC: &str = "Panic";
const PAGE_FILE: &str = "page.wasm";
const NOBODY_CAUGHT: &str = "An error in the page that nothing caught";

/// Something the core saw and nobody caught.
#[derive(Debug, Clone)]
pub enum Seen {
    GonePage(GonePage),
    PageError(Box<PageError>),
}

/// A page, or a process of the web view, that ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GonePage {
    /// `renderer` for the app's own page, `browser-guest` for a page of a browser pane, `artifact-viewer`, `GPU` or `Utility`.
    pub process: &'static str,
    /// `crashed`, `oom`, `abnormal-exit`, `launch-failed` or `integrity-failure`.
    pub reason: &'static str,
    pub code: Option<i64>,
}

/// An error of the app's own page.
#[derive(Debug, Clone)]
pub struct PageError {
    pub error: CaughtError,
    pub how: PageFailure,
    pub tags: Tags,
    pub contexts: HandledErrorContexts,
    pub fingerprint: Option<Vec<String>>,
}

/// How far an error of the page went.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PageFailure {
    /// The page went on. Its message is one the app wrote itself, such as `Handled render failure: TypeError`.
    Caught,
    /// Nobody caught it, so its message may hold anything and stays here.
    Uncaught,
    /// The code of the page panicked at this place, and the page is dead. The words of the panic stay here.
    Panicked(Place),
}

fn event(level: Level, program: &str, process: &str) -> Event<'static> {
    let mut event = Event {
        level,
        platform: "native".into(),
        ..Event::new()
    };
    tag(&mut event, "program", program);
    tag(&mut event, "event.process", process);
    event
}

fn tag(event: &mut Event<'static>, name: &str, value: &str) {
    event.tags.insert(name.to_owned(), value.to_owned());
}

fn add(
    event: &mut Event<'static>,
    mut tags: Tags,
    mut contexts: HandledErrorContexts,
    fingerprint: Option<Vec<String>>,
) {
    if let Some(errno) = tags.get_mut("errno") {
        *errno = words::only_code(errno).to_owned();
    }
    words::without_printed(&mut contexts);
    event.tags.extend(tags);
    for (name, fields) in contexts {
        let fields = Context::Other(fields.into_iter().collect());
        event.contexts.insert(name, fields);
    }
    if let Some(fingerprint) = fingerprint {
        let words: Vec<_> = fingerprint.into_iter().map(Cow::Owned).collect();
        event.fingerprint = words.into();
    }
}

/// The part of the app a failure was in, by the innermost place that is the app's own.
fn add_part(event: &mut Event<'static>) {
    let error = event.exception.values.last();
    let stack = error.and_then(|error| error.stacktrace.as_ref());
    let mut files = stack.into_iter().flat_map(|stack| {
        let innermost_first = stack.frames.iter().rev();
        innermost_first.filter_map(|frame| frame.filename.as_deref())
    });
    let own = files.find(|file| file.starts_with("crates/"));
    if let Some(file) = own.map(str::to_owned) {
        let place = Place {
            file,
            line: 0,
            column: 0,
        };
        event.tags.entry("part".to_owned()).or_insert(place.part());
    }
}

fn exception(error: &CaughtError, value: Option<String>, is_handled: bool) -> Exception {
    let kind = if is_handled { "generic" } else { "onerror" };
    Exception {
        ty: error.name.clone().unwrap_or_else(|| "Error".to_owned()),
        value,
        stacktrace: error.stack.as_deref().and_then(frames_of_text),
        mechanism: Some(Mechanism {
            ty: kind.to_owned(),
            handled: Some(is_handled),
            ..Mechanism::default()
        }),
        ..Exception::default()
    }
}

/// The error and what it wraps, the outermost last. Of a wrapped one only the class goes, because its words are not the
/// app's.
fn exceptions(caught: &Caught, source: Option<&str>) -> Vec<Exception> {
    let error = words::only_own(caught.error(), source);
    let mut all = vec![exception(&error, Some(error.message.clone()), true)];
    let mut cause = caught.cause();
    while let Some(error) = cause {
        all.push(exception(&words::without_words(error.error()), None, true));
        cause = error.cause();
    }
    all.reverse();
    all
}

/// A failure the core caught.
pub fn of_capture(capture: Capture, page: Option<&str>) -> Event<'static> {
    let level = match capture.level {
        CaptureLevel::Error => Level::Error,
        CaptureLevel::Warning => Level::Warning,
        CaptureLevel::Info => Level::Info,
    };
    let mut event = event(level, ProgramName::Core.name(), MAIN_PROCESS);
    match capture.what {
        Captured::Error(caught) => {
            let source = capture.tags.get("source").map(String::as_str);
            event.exception = exceptions(&caught, source).into();
        }
        Captured::Message(message) => event.message = Some(message),
    }
    add(
        &mut event,
        capture.tags,
        capture.contexts,
        capture.fingerprint,
    );
    add_part(&mut event);
    add_page(&mut event, page);
    event
}

/// `page` is the number of this build's page.
pub fn of_seen(seen: Seen, at: SystemTime, page: Option<&str>) -> Event<'static> {
    let mut event = match seen {
        Seen::GonePage(gone) => of_gone_page(&gone, at),
        Seen::PageError(error) => of_page_error(*error),
    };
    event.timestamp = at;
    add_page(&mut event, page);
    event
}

/// Says which page the frames are in that have an address in one (`stack.rs` has them point at the first file of this list).
fn add_page(event: &mut Event<'static>, page: Option<&str>) {
    let mut stacks = event
        .exception
        .values
        .iter()
        .flat_map(|error| &error.stacktrace);
    if !stacks.any(|stack| stack.frames.iter().any(|frame| frame.addr_mode.is_some())) {
        return;
    }
    let Some(number) = page.and_then(|number| number.parse().ok()) else {
        return;
    };
    let page = DebugImage::Wasm(WasmDebugImage {
        name: PAGE_FILE.to_owned(),
        debug_id: number,
        debug_file: None,
        code_id: None,
        code_file: format!("app:///{PAGE_FILE}"),
    });
    event.debug_meta.to_mut().images.insert(0, page);
}

/// No web view hands out a dump of a page that crashed, so a message stands for it.
fn of_gone_page(gone: &GonePage, at: SystemTime) -> Event<'static> {
    let GonePage {
        process,
        reason,
        code,
    } = gone;
    let has_crashed = ["crashed", "oom"].contains(reason);
    let of_others = match *process {
        BROWSER_GUEST_RENDERER_NAME => Some((
            BROWSER_GUEST_CRASH_MESSAGE,
            BROWSER_GUEST_CRASH_FINGERPRINT_PREFIX,
        )),
        ARTIFACT_VIEWER_RENDERER_NAME => Some((
            ARTIFACT_VIEWER_CRASH_MESSAGE,
            ARTIFACT_VIEWER_CRASH_FINGERPRINT_PREFIX,
        )),
        _ => None,
    };
    let level = if *reason == "abnormal-exit" || of_others.is_some() {
        Level::Warning
    } else {
        Level::Fatal
    };
    let mut event = event(level, "web-view", process);
    tag(&mut event, "exit.reason", reason);
    event.message = Some(match of_others.filter(|_| has_crashed) {
        Some((message, group)) => {
            event.fingerprint = vec![Cow::Borrowed(group), Cow::Borrowed(*reason)].into();
            message.to_owned()
        }
        None if has_crashed => format!("'{process}' process crashed"),
        // One of a page that is not the app's own is dropped (`is_ignored_error`).
        None => format!("'{process}' process exited with '{reason}'"),
    });
    let mut add_context = |name: &str, field: &str, value: Value| {
        let fields = Context::Other([(field.to_owned(), value)].into());
        event.contexts.insert(name.to_owned(), fields);
    };
    if let Some(code) = code {
        add_context("process_gone", "exit_code", (*code).into());
    }
    if *process == PAGE_PROCESS && has_crashed {
        // The notice in the window that loaded again goes by it (`crash_notice.rs`).
        let at = Timestamp::try_from(at).unwrap_or_else(|_| Timestamp::now());
        add_context("native_crash", "crash_time", to_iso_string(at).into());
    }
    event
}

fn of_page_error(mut page: PageError) -> Event<'static> {
    if page.how == PageFailure::Caught {
        let source = page.tags.get("source").map(String::as_str);
        page.error = words::only_own(&page.error, source);
    }
    let is_dead = matches!(page.how, PageFailure::Panicked(_));
    let level = if is_dead { Level::Fatal } else { Level::Error };
    let mut event = event(level, "page", PAGE_PROCESS);
    let value = match &page.how {
        PageFailure::Caught => page.error.message.clone(),
        PageFailure::Uncaught => NOBODY_CAUGHT.to_owned(),
        PageFailure::Panicked(place) => format!("Panicked at {}", line_of(Some(place))),
    };
    let is_caught = page.how == PageFailure::Caught;
    let mut thrown = exception(&page.error, Some(value), is_caught);
    add(&mut event, page.tags, page.contexts, page.fingerprint);
    if let PageFailure::Panicked(place) = &page.how {
        PANIC.clone_into(&mut thrown.ty);
        event.fingerprint = vec!["panic".into(), line_of(Some(place)).into()].into();
        tag(&mut event, "part", &place.part());
    }
    event.exception = vec![thrown].into();
    add_part(&mut event);
    event
}

/// What a program wrote down when it failed. `started_at` is when this run of the core did.
pub fn of_record(
    kept: &Kept,
    app_name: &str,
    started_at: i64,
) -> (Event<'static>, Option<Attachment>) {
    let record = &kept.record;
    let program = record.program.name();
    let process = if record.program == ProgramName::Core {
        MAIN_PROCESS
    } else {
        program
    };
    let mut event = event(Level::Fatal, program, process);
    event.event_id = record.id;
    event.timestamp = time(record.at);
    event.release = Some(release(app_name, &record.build).into());
    if let Some(thread) = &record.thread {
        tag(&mut event, "thread", thread);
    }
    if kept.is_count {
        tag(&mut event, "repeated", &record.count.to_string());
    }
    let mut dump = None;
    match &record.kind {
        Kind::Panic {
            place,
            ended_program,
        } => {
            // Rust ends a program whose first thread panicked, and most others go on.
            let is_end = *ended_program || record.thread.as_deref() == Some("main");
            event.level = if is_end { Level::Fatal } else { Level::Error };
            of_panic(&mut event, record, place.as_ref());
        }
        Kind::Native { code, .. } => {
            tag(&mut event, "event.environment", "native");
            tag(&mut event, "exit.code", &code_of(*code));
            if record.at >= started_at {
                tag(&mut event, "exit.reason", SEEN_NOW);
            }
            dump = kept.dump.clone().map(|buffer| Attachment {
                buffer,
                filename: format!("{program}.dmp"),
                content_type: None,
                ty: Some(AttachmentType::Minidump),
            });
            if dump.is_none() {
                of_code(&mut event, program, "crashed", *code);
            }
        }
        Kind::Exit { code } => of_code(&mut event, program, "ended", *code),
        Kind::TooMany => {
            event.level = Level::Warning;
            event.message = Some(format!(
                "The program {program} failed in more ways than are reported in one run"
            ));
        }
    }
    let app = app_context(app_name, &record.build, None);
    event.contexts.insert("app".to_owned(), app);
    (event, dump)
}

fn line_of(place: Option<&Place>) -> String {
    place.map_or_else(
        || "an unknown place".to_owned(),
        |place| format!("{}:{}", place.file, place.line),
    )
}

fn of_panic(event: &mut Event<'static>, record: &Record, place: Option<&Place>) {
    let place_text = line_of(place);
    let innermost = record.frames.iter().take(SENTRY_STACK_FRAME_LIMIT);
    let outermost_first = innermost.rev();
    let frames: Vec<SentFrame> = outermost_first
        .map(|frame| native_frame(*frame, &record.modules))
        .collect();
    event.exception = vec![Exception {
        ty: PANIC.to_owned(),
        value: Some(format!("Panicked at {place_text}")),
        stacktrace: (!frames.is_empty()).then(|| Stacktrace {
            frames,
            ..Stacktrace::default()
        }),
        mechanism: Some(Mechanism {
            ty: "panic".to_owned(),
            handled: Some(false),
            ..Mechanism::default()
        }),
        ..Exception::default()
    }]
    .into();
    // By its place, because the server can group by a stack only after it has the files with names.
    event.fingerprint = vec!["panic".into(), place_text.into()].into();
    if let Some(place) = place {
        tag(event, "part", &place.part());
    }
    event.debug_meta = Cow::Owned(DebugMeta {
        images: record.modules.iter().filter_map(image).collect(),
        ..DebugMeta::default()
    });
}

/// The codes of Windows are known by their hexadecimal form.
fn code_of(code: i64) -> String {
    if code.unsigned_abs() > 0xffff {
        format!("{:#010x}", code & 0xffff_ffff)
    } else {
        code.to_string()
    }
}

fn of_code(event: &mut Event<'static>, program: &str, how: &str, code: i64) {
    let code = code_of(code);
    event.message = Some(format!("The program {program} {how} with code {code}"));
    let words = ["program-end", program, how, &code];
    event.fingerprint = words
        .map(|word| Cow::Owned(word.to_owned()))
        .to_vec()
        .into();
}

fn native_frame(frame: Frame, modules: &[Module]) -> SentFrame {
    let module = frame.module.and_then(|at| modules.get(at));
    SentFrame {
        instruction_addr: Some(Addr(frame.address)),
        image_addr: module.map(|module| Addr(module.base)),
        package: module.map(|module| module.name.clone()),
        in_app: module.map(|module| module.name.starts_with("kangentic")),
        ..SentFrame::default()
    }
}

fn image(module: &Module) -> Option<DebugImage> {
    Some(DebugImage::Symbolic(SymbolicDebugImage {
        name: module.name.clone(),
        arch: None,
        image_addr: Addr(module.base),
        image_size: module.size,
        image_vmaddr: Addr(0),
        id: module.debug_id.as_deref()?.parse().ok()?,
        code_id: module.code_id.as_deref().and_then(|id| id.parse().ok()),
        debug_file: None,
    }))
}

/// `Kangentic@0.74.0`
pub fn release(app_name: &str, build: &Build) -> String {
    format!("{app_name}@{}", build.version)
}

pub fn app_context(app_name: &str, build: &Build, started_at: Option<i64>) -> Context {
    Context::App(Box::new(AppContext {
        app_start_time: started_at.map(time),
        app_name: Some(app_name.to_owned()),
        app_version: Some(build.version.clone()),
        app_build: build.commit.clone(),
        ..AppContext::default()
    }))
}

fn time(milliseconds: i64) -> SystemTime {
    // A damaged record can say anything.
    let since = Duration::from_millis(u64::try_from(milliseconds).unwrap_or(0));
    UNIX_EPOCH.checked_add(since).unwrap_or(UNIX_EPOCH)
}
