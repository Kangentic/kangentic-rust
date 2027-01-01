//! A pane's terminal: its colors, what it does about its size, and the files dropped on it.

use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::rc::Rc;

use futures_util::future::{LocalBoxFuture, ready};
use kangentic_shared_types::{Number, PastedImageCapability, TerminalColorOverrides};
use kangentic_terminal_view::draw::color::{Color, Theme};
use kangentic_terminal_view::model;
use kangentic_ui_app::hooks::use_terminal::is_session_swap_without_remount;
use kangentic_ui_app::hooks::use_terminal::pty_echo::{
    EchoFacts, EchoSkipReason, PtyEcho, ReassertAttempts, TerminalGrid, resolve_pty_echo_reassert,
};
use kangentic_ui_app::hooks::use_terminal::replay_width::{
    ReplayWidth, resolve_replay_width_action,
};
use kangentic_ui_app::hooks::use_terminal::screen_switches::ScreenSwitches;
use kangentic_ui_app::hooks::use_terminal::theme::{
    TERMINAL_DEFAULT_COLORS, build_terminal_theme, resolve_terminal_background,
    resolve_terminal_foreground,
};
use kangentic_ui_app::hooks::use_terminal_file_drop::{DropTarget, DroppedFile, FileDrop};
use kangentic_ui_app::hooks::use_terminal_refit::{
    RefitOptions, RefitTerminal, RefitWindow, TerminalRefit, resolve_panel_resize_action,
    resolve_refit_timer_action, should_observer_schedule_refit,
};
use kangentic_ui_hooks::reactive::Effect;
use kangentic_ui_hooks::terminal::page_element::SizedElement;
use kangentic_ui_stores_board::Subscription;
use kangentic_ui_utils_board::page::Clock;
use kangentic_ui_utils_board::terminal::terminal_grid_registry::TerminalTrace;
use kangentic_ui_utils_text::page::{Frames, Timers};
use kangentic_ui_utils_text::terminal::terminal_layout_transition::{
    LayoutElement, TerminalLayouts,
};
use serde_json::{Value, json};

use crate::check;
use crate::fakes::{FakeApp, lay};
use crate::play::{FakeWindow, play, read};

#[test]
fn colors_are_the_originals() {
    check("terminal-theme", |case| {
        let colors: Option<TerminalColorOverrides> = case.argument(0);
        let colors = colors.as_ref();
        json!([
            resolve_terminal_background(colors),
            resolve_terminal_foreground(colors),
            build_terminal_theme(colors),
            TERMINAL_DEFAULT_COLORS,
        ])
    });
}

#[test]
fn a_color_nobody_can_read_is_the_terminals_own() {
    let colors: TerminalColorOverrides =
        read(&json!({ "background": "nonsense", "foreground": "#123" }));
    let theme = build_terminal_theme(Some(&colors)).drawn(Color::parse);
    let usual = Theme::default();
    assert_eq!(theme.background, usual.background);
    assert_eq!(theme.cursor_accent, usual.cursor_accent);
    assert_eq!(theme.foreground, Color(0x1122_33FF));
    assert_eq!(theme.palette[1], Color(0xC50F_1FFF));
    assert_eq!(theme.palette[15], Color(0xF2F2_F2FF));
}

#[test]
fn a_pane_never_changes_its_session() {
    check("terminal-session-swap", |case| {
        let (before, after): (Option<String>, Option<String>) =
            (case.argument(0), case.argument(1));
        is_session_swap_without_remount(before.as_deref(), after.as_deref(), case.argument(2))
    });
}

fn whole(value: &Value) -> Option<u32> {
    value.as_u64().map(|number| u32::try_from(number).unwrap())
}

#[test]
fn a_program_of_another_size_is_asked_again() {
    check("pty-echo", |case| {
        let input: Value = case.argument(0);
        let grid = |cols: &str, rows: &str| TerminalGrid {
            cols: whole(&input[cols]).unwrap(),
            rows: whole(&input[rows]).unwrap(),
        };
        let attempts = input["previousAttempts"]
            .as_object()
            .map(|attempts| ReassertAttempts {
                signature: read(&attempts["signature"]),
                count: read(&attempts["count"]),
                last_scheduled_at: read(&attempts["lastScheduledAt"]),
            });
        let decision = resolve_pty_echo_reassert(EchoFacts {
            echo: PtyEcho {
                grid: grid("echoedCols", "echoedRows"),
                origin: read(&input["origin"]),
            },
            own: grid("ownCols", "ownRows"),
            replay_pending: input["replayPending"] == true,
            parked: input["parked"] == true,
            own_resize_pending: input["ownResizePending"] == true,
            previous_attempts: attempts.as_ref(),
            last_refusal_at: input["lastRefusalAt"].as_f64(),
            now: input["now"].as_f64().unwrap(),
        });
        whole_numbers(json!(decision))
    });
}

/// JavaScript writes a whole number without a point.
fn whole_numbers(value: Value) -> Value {
    match value {
        Value::Array(items) => items.into_iter().map(whole_numbers).collect(),
        Value::Object(members) => {
            let members = members.into_iter();
            Value::Object(
                members
                    .map(|(key, value)| (key, whole_numbers(value)))
                    .collect(),
            )
        }
        Value::Number(number) => json!(Number::new(number.as_f64().unwrap())),
        other => other,
    }
}

#[test]
fn some_sizes_are_looked_at_again_later() {
    use EchoSkipReason::{
        AttemptCap, ForeignHold, InSync, OwnResizePending, Parked, RefusedHold, ReplayInFlight,
    };
    let reasons = [
        InSync,
        ForeignHold,
        RefusedHold,
        Parked,
        ReplayInFlight,
        OwnResizePending,
        AttemptCap,
    ];
    check("pty-echo-deferred", |_| {
        let later = reasons
            .into_iter()
            .filter(|reason| reason.is_deferred_to_replay_settle());
        later.collect::<Vec<_>>()
    });
}

#[test]
fn a_screen_of_another_width_is_written_again() {
    check("replay-width", |case| {
        let width: Value = case.argument(0);
        resolve_replay_width_action(ReplayWidth {
            cols_at_write: whole(&width["colsAtWrite"]),
            cols_now: whole(&width["colsNow"]),
            alt_screen: width["altScreen"] == true,
            attempts: whole(&width["attempts"]).unwrap(),
        })
    });
}

#[test]
fn the_rules_of_refitting_are_the_originals() {
    check("refit-rules", |case| {
        let (left, right): (bool, bool) = (case.argument(0), case.argument(1));
        let panel = |in_landing| resolve_panel_resize_action(left, right, in_landing);
        whole_numbers(json!([
            should_observer_schedule_refit(left, right),
            resolve_refit_timer_action(left, right),
            [panel(false), panel(true)],
            panel(false),
        ]))
    });
}

/// The name of the screen a terminal shows, and all its lines.
fn screen(terminal: &model::Terminal) -> (&'static str, Vec<String>) {
    let content = terminal.content();
    let lines = content.buffer().lines.iter();
    let name = if content.is_alternate() {
        "alternate"
    } else {
        "normal"
    };
    (name, lines.map(|line| line.text(true, 0, None)).collect())
}

/// The terminal tells of a switch after a whole piece of output, and xterm before it reads on.
#[test]
fn what_comes_after_a_switch_of_the_screen_stays() {
    check("screen-switches", |case| {
        let chunks: Vec<String> = case.argument(0);
        let options = model::Options {
            scrollback: 50,
            ..model::Options::default()
        };
        let mut terminal = model::Terminal::new(20, 4, options);
        let mut switches = ScreenSwitches::default();
        let mut told = Vec::new();
        for chunk in &chunks {
            for part in switches.split(chunk) {
                terminal.write(part);
                for event in terminal.take_events() {
                    if matches!(event, model::Event::ScreenChanged) {
                        terminal.set_scrollback(0);
                        terminal.set_scrollback(50);
                        told.push(screen(&terminal));
                    }
                }
            }
        }
        let (name, lines) = screen(&terminal);
        json!({ "told": told, "type": name, "lines": lines })
    });
}

type Resized = Rc<dyn Fn(f64)>;

/// A pane, or what is around it.
#[derive(Clone)]
pub struct FakePane {
    is_scope: bool,
    size: Rc<Cell<(f64, f64)>>,
    resized: Rc<RefCell<Option<Resized>>>,
}

impl FakePane {
    pub fn new(is_scope: bool) -> Self {
        Self {
            is_scope,
            size: Rc::new(Cell::new((100.0, 100.0))),
            resized: Rc::default(),
        }
    }
}

impl PartialEq for FakePane {
    fn eq(&self, other: &Self) -> bool {
        self.is_scope == other.is_scope
    }
}

impl SizedElement for FakePane {
    fn has_room(&self) -> bool {
        let (width, height) = self.size.get();
        width > 0.0 && height > 0.0
    }
    fn height(&self) -> f64 {
        self.size.get().1
    }
    fn on_resize(&self, run: Box<dyn Fn(f64)>) -> Subscription {
        self.resized.replace(Some(run.into()));
        let resized = Rc::clone(&self.resized);
        Subscription::new(move || drop(resized.take()))
    }
    fn after_height_transition(&self, _run: Box<dyn FnOnce()>) -> bool {
        false
    }
}

impl LayoutElement for FakePane {
    fn is_connected(&self) -> bool {
        true
    }
    fn contains(&self, other: &Self) -> bool {
        self.is_scope || !other.is_scope
    }
    fn closest_layout_scope(&self) -> Option<Self> {
        None
    }
    fn terminal_boxes(&self) -> Vec<[f64; 4]> {
        Vec::new()
    }
    fn trace_name(&self) -> String {
        String::new()
    }
}

fn options(props: &Value) -> RefitOptions {
    RefitOptions {
        enabled: props["enabled"] != false,
        defer_container_resize: props["defer"] == true,
        immediate_panel_resize: props["immediate"] == true,
    }
}

/// Plays a pane that changes its size, and gives the lines of each step.
fn played_refit(first: &Value, steps: &[Vec<Value>]) -> Vec<Vec<Value>> {
    let window = Rc::<FakeWindow>::default();
    let (pane, scope) = (FakePane::new(false), FakePane::new(true));
    let clock = Rc::clone(&window) as Rc<dyn Clock>;
    let layouts = TerminalLayouts::new(
        Rc::clone(&window) as _,
        Rc::clone(&window) as Rc<dyn Frames>,
        Rc::new(TerminalTrace::new(false, clock)),
        Box::new(|| false),
    );
    let is_dragging = Rc::new(Cell::new(false));
    let is_initialized = Rc::new(Cell::new(true));
    let notes = |line: &'static str| {
        let window = Rc::clone(&window);
        Rc::new(move || window.note(json!([line]))) as Rc<dyn Fn()>
    };
    let terminal = Rc::new(RefCell::new(RefitTerminal {
        is_initialized: Rc::clone(&is_initialized),
        fit: notes("fits"),
        flush_resize: notes("flushes"),
        on_deferred_resize_settled: None,
    }));
    let effect = RefCell::new(Some(Effect::<(bool, RefitOptions, bool)>::default()));
    let refit = Rc::new(RefCell::new(None::<Rc<TerminalRefit<FakePane>>>));
    let draw = |props: &Value| {
        let settles = props["settles"] == true;
        terminal.borrow_mut().on_deferred_resize_settled = settles.then(|| notes("settled"));
        let effect = effect.borrow();
        // The original starts over for another `onDeferredResizeSettled` too, which no pane ever changes.
        let with = (props["there"] != false, options(props), settles);
        effect
            .as_ref()
            .unwrap()
            .update(with, |(is_there, options, _)| {
                if !is_there || !options.enabled {
                    return None;
                }
                let (dragging, layouts, of_page) =
                    (Rc::clone(&is_dragging), Rc::clone(&layouts), pane.clone());
                let around = RefitWindow {
                    timers: Rc::clone(&window) as Rc<dyn Timers>,
                    is_resize_in_progress: Box::new(move || dragging.get()),
                    is_landing: Box::new(move || layouts.is_landing_for(Some(&of_page))),
                };
                let new = TerminalRefit::new(pane.clone(), around, *options, Rc::clone(&terminal));
                let watch = new.watch();
                refit.replace(Some(new));
                let refit = Rc::clone(&refit);
                Some(Subscription::new(move || drop((watch, refit.take()))))
            });
    };
    play(&window, steps, |step, values| match step {
        "mount" => draw(first),
        "props" => draw(&values[0]),
        "unmount" => drop(effect.take()),
        "observed" => {
            let resized = pane.resized.borrow().clone();
            if let Some(run) = resized {
                run(0.0);
            }
        }
        "panel" => {
            let refit = refit.borrow().clone();
            if let Some(refit) = refit {
                refit.panel_resized();
            }
        }
        "initialized" => is_initialized.set(values[0] == true),
        "size" => pane
            .size
            .set((values[0].as_f64().unwrap(), values[1].as_f64().unwrap())),
        "drag" => is_dragging.set(true),
        "release" => is_dragging.set(false),
        "landing" => layouts.run_layout_change(Some(&scope), || ()),
        other => unreachable!("no step {other}"),
    })
}

/// The original sends the size 200 ms after a wait has fitted the terminal, so none of its waits has a `flushes`.
#[test]
fn a_terminal_takes_the_size_of_its_pane() {
    check("terminal-refit", |case| {
        let steps: Vec<Vec<Value>> = case.argument(1);
        let mut lines = played_refit(&case.argument(0), &steps);
        for (step, lines) in steps.iter().zip(&mut lines) {
            if step[0] == "wait" {
                lines.retain(|line| line[0] != "flushes");
            }
        }
        lines
    });
}

/// The original waits 200 ms in the page, and then 200 more before the program hears it.
#[test]
fn the_program_hears_a_new_size_without_a_second_wait() {
    let played = |steps: Value| json!(played_refit(&json!({}), &read::<Vec<Vec<Value>>>(&steps)));
    let took = json!([["fits"], ["flushes"]]);
    assert_eq!(
        played(json!([
            ["mount"],
            ["observed"],
            ["wait", 150],
            ["observed"],
            ["wait", 199],
            ["wait", 1],
            ["wait", 999]
        ])),
        json!([[], [], [], [], [], took, []])
    );
    // While the user drags an edge of the window's own, and in a pane with no room.
    assert_eq!(
        played(json!([
            ["mount"],
            ["observed"],
            ["wait", 100],
            ["drag"],
            ["wait", 300],
            ["release"],
            ["wait", 200],
            ["size", 0, 0],
            ["observed"],
            ["wait", 300],
        ])),
        json!([[], [], [], [], [], [], took, [], [], []])
    );
    // The page can say it several times for one change, so that size still waits.
    assert_eq!(
        played(json!([["mount"], ["panel"], ["wait", 50]])),
        json!([[], [], [["fits"]]])
    );
}

struct FakeFile(Value);

impl DroppedFile for FakeFile {
    fn path(&self) -> String {
        read(&self.0["path"])
    }
    fn name(&self) -> String {
        read(&self.0["name"])
    }
    fn media_type(&self) -> String {
        self.0["type"].as_str().unwrap_or_default().to_owned()
    }
    /// Its name stands for its bytes.
    fn png(&self) -> LocalBoxFuture<'static, Option<Vec<u8>>> {
        let bytes = (self.0["unreadable"] != true).then(|| self.name().into_bytes());
        Box::pin(async move { bytes })
    }
}

fn target(window: &Rc<FakeWindow>, props: &Value) -> DropTarget {
    let capability: Option<PastedImageCapability> = read(&props["capability"]);
    let (pastes, focuses) = (Rc::clone(window), Rc::clone(window));
    let (takes, shell) = (props["takes"] != false, props["shell"].clone());
    DropTarget {
        session_id: match props.get("session") {
            Some(session) => read(session),
            None => Some("s1".to_owned()),
        },
        shell_name: read(&props["shell"]),
        paste_image_capability: capability,
        focus: Rc::new(move || focuses.note(json!(["focuses", shell]))),
        paste: Rc::new(move |text| {
            pastes.note(json!(["pastes", text]));
            takes
        }),
    }
}

#[test]
fn dropped_files_are_pasted() {
    check("terminal-file-drop", |case| {
        let (first, steps): (Value, Vec<Vec<Value>>) = (case.argument(0), case.argument(1));
        let app = FakeApp::new();
        let frame = app.frame();
        let window = &app.window;
        let props = RefCell::new(first);
        let drops = FileDrop::new(frame.clone(), "win32".to_owned());
        play(window, &steps, |step, values| match step {
            "mount" | "unmount" => {}
            "props" => drop(props.replace(values[0].clone())),
            "result" => {
                let (active, hovering) = (
                    drops.file_drag_active().get(),
                    drops.hovering_overlay().get(),
                );
                window.note(json!(["result", active.0, hovering.0]));
            }
            "page" => match values[0].as_str().unwrap() {
                "dragenter" => {
                    let types: Option<BTreeSet<String>> = read(&values[1]);
                    drops.window_entered(types.is_some_and(|types| types.contains("Files")));
                }
                "dragleave" => drops.window_left(),
                _ => drops.window_ended(),
            },
            // What the handlers do to the event is in the browser's part, so the lines `prevented` and `effect` prove
            // nothing here. A real file dropped on the port's page does.
            "enter" => {
                window.note(json!(["prevented"]));
                drops.overlay_entered();
            }
            "leave" => drops.overlay_left(),
            "over" => {
                window.note(json!(["prevented"]));
                window.note(json!(["effect", "copy"]));
            }
            "drop" => {
                window.note(json!(["prevented"]));
                let files = values
                    .iter()
                    .map(|file| Rc::new(FakeFile(file.clone())) as Rc<_>);
                drops.dropped(ready(files.collect()), &target(window, &props.borrow()));
            }
            "activity" => {
                let (session, activity) = (values[0].as_str().unwrap(), &values[1]);
                let mut known = json!(*frame.sessions.get().session_activity);
                known[session] = activity.clone();
                lay(&frame, "sessions", &json!({ "sessionActivity": known }));
            }
            other => unreachable!("no step {other}"),
        })
    });
}
