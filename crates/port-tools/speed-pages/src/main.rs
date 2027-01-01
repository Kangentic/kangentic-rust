//! The port's side of `node scripts/port-speed-pages.mjs`: screens that `scripts/port-speed/pages/measure.js` fills,
//! draws and changes through `window.speed`. `scripts/port-speed/pages/main.tsx` is the original's side.
//!
//! What is drawn is read by `prepare`, before the clock starts.
#![expect(clippy::unwrap_used, reason = "a measuring program")]

#[path = "../../../renderer/components/board/examples/pages/app/mod.rs"]
mod app;
#[path = "../../../renderer/components/common/examples/pages/outside.rs"]
mod outside;

use std::rc::Rc;

use dioxus::prelude::*;
use jiff::tz::TimeZone;
use js_sys::{Object, Reflect};
use kangentic_i18n::Locale;
use kangentic_shared_types::{ActivityState, TranscriptEntry, TranscriptSource};
use kangentic_ui_board::board_page::BoardPage;
use kangentic_ui_board::kanban_board::KanbanBoard;
use kangentic_ui_common::layout::data_table::{
    ColumnAlign, DataTable, DataTableColumn, SortValue, TableFn,
};
use kangentic_ui_common::outside::use_outside_provider;
use kangentic_ui_common::text::markdown_renderer::MarkdownRenderer;
use kangentic_ui_conversation::conversation::conversation_view::{
    ConversationView, InitialPosition,
};
use kangentic_ui_hooks::format::datetime::LocalTime;
use kangentic_ui_hooks::input::BrowserInput;
use kangentic_ui_hooks::input::use_keybinding::Shortcuts;
use kangentic_ui_kit::link::{Core, FakeCore, use_core_provider};
use kangentic_ui_stores_board::screen::Screens;
use kangentic_ui_stores_board::{Shared, Store};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use wasm_bindgen::closure::Closure;

/// `NOW` of `scripts/port-speed/pages/inputs.mjs`
const NOW: f64 = 1_794_225_608_373.0;

#[derive(Debug, Clone, PartialEq, Deserialize)]
struct Row {
    id: String,
    name: String,
    amount: Option<f64>,
}

type Tail = Vec<Shared<TranscriptEntry>>;

/// Equals its clones, and no other.
#[derive(Clone, PartialEq)]
enum What {
    Board(Shared<Value>),
    /// Rows as the backlog has them.
    Table(Shared<Vec<Shared<Row>>>),
    Markdown(Shared<Vec<String>>),
    /// The turns there are, and those that come later.
    Conversation(Shared<Tail>, Shared<Tail>),
}

/// Counts the inputs. A component that fills the app fills a new one for each.
static GENERATION: GlobalSignal<usize> = Signal::global(|| 0);
static WHAT: GlobalSignal<Option<What>> = Signal::global(|| None);
static IS_DRAWN: GlobalSignal<bool> = Signal::global(|| false);
static BOARD: GlobalSignal<Option<BoardPage>> = Signal::global(|| None);

fn read<T: DeserializeOwned>(text: &str) -> T {
    serde_json::from_str(text).unwrap()
}

/// The last input goes here and not in `clear`, because the original keeps it that long too.
fn prepare(kind: &str, text: &str) {
    BOARD.write().take();
    *GENERATION.write() += 1;
    let what = match kind {
        "board" => What::Board(Shared::new(read(text))),
        "table" => What::Table(Shared::new(read(text))),
        "markdown" => What::Markdown(Shared::new(read(text))),
        _ => {
            let mut turns: Vec<TranscriptEntry> = read(text);
            let later = turns.split_off(turns.len() - 1);
            let shared = |turns: Vec<TranscriptEntry>| {
                Shared::new(turns.into_iter().map(Shared::new).collect())
            };
            What::Conversation(shared(turns), shared(later))
        }
    };
    *WHAT.write() = Some(what);
}

/// One small thing that happens on a screen that is there already.
fn change(how: &str) {
    let what = WHAT.peek().clone();
    if let Some(What::Conversation(turns, later)) = what {
        let mut turns = (*turns).clone();
        turns.extend((*later).iter().cloned());
        *WHAT.write() = Some(What::Conversation(Shared::new(turns), later));
        return;
    }
    let page = BOARD.peek().clone().unwrap();
    match how {
        "title" => {
            page.board.store().set(|board| {
                let mut tasks = (*board.tasks).clone();
                let middle = tasks.len() / 2;
                tasks[middle].change(|task| task.title.push_str(", again"));
                board.tasks = Shared::new(tasks);
            });
        }
        "activity" => {
            page.sessions.store().set(|sessions| {
                let id = sessions.sessions[3].id.clone();
                let next = match sessions.session_activity.get(&id) {
                    Some(ActivityState::Thinking) => ActivityState::Idle,
                    _ => ActivityState::Thinking,
                };
                sessions.session_activity.change(|activity| {
                    activity.insert(id, next);
                });
            });
        }
        query => {
            let query = query.trim_start_matches("search ").to_owned();
            page.board
                .store()
                .set(|board| board.board_search_query = query);
        }
    }
}

fn offer() {
    let object = Object::new();
    let screens = Screens::here();
    let offer = |name: &str, does: fn(&str, &str)| {
        let screens = screens.clone();
        let does = move |one: String, other: String| {
            let _screens = screens.enter();
            does(&one, &other);
        };
        let does = Closure::<dyn FnMut(String, String)>::new(does).into_js_value();
        Reflect::set(&object, &name.into(), &does).unwrap();
    };
    offer("prepare", prepare);
    offer("draw", |_, _| *IS_DRAWN.write() = true);
    offer("change", |how, _| change(how));
    offer("clear", |_, _| *IS_DRAWN.write() = false);
    let window = web_sys::window().unwrap();
    let root = window.document().unwrap().document_element().unwrap();
    root.set_class_name("theme-night");
    Reflect::set(&window, &"speed".into(), &object).unwrap();
}

fn main() {
    std::panic::set_hook(Box::new(|panic| {
        web_sys::console::error_1(&panic.to_string().into())
    }));
    // `?language=de`. Without it the compiler leaves out every language but English, and the page is smaller than the
    // app's.
    let address = web_sys::window().unwrap().location().search().unwrap();
    let language = address
        .strip_prefix("?language=")
        .and_then(Locale::from_code);
    kangentic_i18n::set_language(language.unwrap_or(Locale::En));
    dioxus::launch(Speed);
}

#[component]
fn Speed() -> Element {
    use_hook(offer);
    let what = WHAT();
    rsx! {
        kangentic_ui_kit::Styles {}
        main { "data-speed": "true",
            match what {
                // A list, because only in one a new key makes a new component.
                Some(What::Board(data)) => rsx! {
                    for generation in [GENERATION()] {
                        BoardAround { key: "{generation}", data: data.clone() }
                    }
                },
                Some(What::Table(rows)) => rsx! { Around { Table { rows } } },
                Some(What::Markdown(texts)) => rsx! { Around { Texts { texts } } },
                Some(What::Conversation(turns, _)) => rsx! { Around { Turns { turns } } },
                None => rsx! {},
            }
        }
    }
}

#[component]
fn Around(children: Element) -> Element {
    use_outside_provider(|| Rc::new(outside::Example::default()));
    use_core_provider(|| Core::new(FakeCore::default()));
    use_context_provider(|| Shortcuts {
        config: Store::default(),
        rebind: Rc::default(),
        page: Rc::new(BrowserInput),
        is_mac: false,
    });
    rsx! {
        if IS_DRAWN() {
            div { "data-drawn": "true", {children} }
        }
    }
}

/// The app is filled before the board is drawn.
#[component]
fn BoardAround(data: Shared<Value>) -> Element {
    let time = LocalTime {
        now: NOW,
        zone: TimeZone::UTC,
        locale: Locale::En,
    };
    let page = app::use_app(&data, Some(time));
    use_hook(|| *BOARD.write() = Some(page));
    rsx! {
        if IS_DRAWN() {
            div { "data-drawn": "true", style: "width: 1600px; height: 900px;", KanbanBoard {} }
        }
    }
}

#[component]
fn Table(rows: Shared<Vec<Shared<Row>>>) -> Element {
    let columns = use_hook(|| {
        let name = DataTableColumn::new(
            "name",
            "Name",
            |row: &Shared<Row>| rsx! { {row.name.clone()} },
        );
        let amount = DataTableColumn::new("amount", "Amount", |row: &Shared<Row>| {
            let amount = row
                .amount
                .map_or_else(|| "-".to_owned(), |amount| amount.to_string());
            rsx! { {amount} }
        });
        vec![
            DataTableColumn {
                width: "w-[60%]",
                sort_value: Some(TableFn::new(|row: &Shared<Row>| {
                    Some(SortValue::Text(row.name.clone()))
                })),
                ..name
            },
            DataTableColumn {
                align: ColumnAlign::Right,
                sort_value: Some(TableFn::new(|row: &Shared<Row>| {
                    row.amount.map(SortValue::Number)
                })),
                ..amount
            },
        ]
    });
    let row_key = use_hook(|| TableFn::new(|row: &Shared<Row>| row.id.clone()));
    rsx! {
        div { style: "height: 800px; overflow-y: auto; display: flex; flex-direction: column;",
            DataTable { columns, data: (*rows).clone(), row_key, default_sort_key: "name", row_test_id: "row", virtualized: true }
        }
    }
}

#[component]
fn Texts(texts: Shared<Vec<String>>) -> Element {
    rsx! {
        for (index, text) in texts.iter().enumerate() {
            div { key: "{index}", "data-text": "true", MarkdownRenderer { content: text.clone() } }
        }
    }
}

#[component]
fn Turns(turns: Shared<Tail>) -> Element {
    rsx! {
        div { style: "width: 900px; height: 800px; display: flex; flex-direction: column;",
            ConversationView {
                entries: turns,
                degraded: false,
                source: TranscriptSource::Live,
                agent_name: "Claude Code",
                onconsumedscroll: |()| {},
                auto_follow_new_messages: true,
                initial_position: InitialPosition::Bottom,
                is_focused: true,
            }
        }
    }
}
