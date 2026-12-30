//! The graph with what the stand-in core says of it, and what a person does there in most cases.
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::app::{load_app, mock_page};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator};
use crate::page::{Open, Page};

const SIZE: (u32, u32) = (1600, 1000);
/// How many frames a test looks at to see that something does not happen. It is about a third of a second.
const WATCHED_FRAMES: u32 = 20;

/// What the core says of the open project, `project-1`. The usual one is indexed, has an agent that answers, and has no map.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Setup {
    /// How many conversations the map has. `None` is a project without a map.
    pub nodes: Option<u32>,
    pub is_building: bool,
    /// How far a first build is, such as `{ "pass": 1, "stage": "reading", "percent": 41 }`.
    pub build_progress: Value,
    /// The map is older than the index, so the page asks for a new one.
    pub is_stale: bool,
    /// The local model is there, which places the conversations by what they mean.
    pub has_meaning: bool,
    /// How many of the 51,365 passages of the conversations the model has read.
    pub embedded_passages: u32,
    /// The agent and the model that answer are chosen. Nothing stands in for them, so a question without them goes to Settings.
    pub has_agent: bool,
    /// The summaries of tasks are on. The agent that answers writes them too.
    pub has_summaries: bool,
    /// How many of the 412 finished tasks have a summary.
    pub summaries_written: u32,
    /// What the core does about the summaries: `idle`, `writing` or `retrying`.
    pub summary_state: &'static str,
    /// The source code is indexed.
    pub has_code: bool,
    /// The setting of the Knowledge Graph. A map that is drawn stays when it is switched off.
    pub is_on: bool,
    /// What the agent answers to each question, from `answered`.
    pub answer: Value,
    /// The list in the picker of projects, made of `project`.
    pub projects: Value,
    /// The graph of `project-2`: `drawn`, `building` or `reading`, which is a first build at 63 percent.
    pub second: Option<&'static str>,
    /// A function of JavaScript that gets the map of the open project before the app does, and changes it.
    #[serde(skip)]
    pub change_map: String,
    /// Another seed, after this one.
    #[serde(skip)]
    pub after: String,
    /// The test moves the time of the page.
    #[serde(skip)]
    pub has_clock: bool,
}

impl Default for Setup {
    fn default() -> Self {
        Self {
            nodes: None,
            is_building: false,
            build_progress: Value::Null,
            is_stale: false,
            has_meaning: true,
            embedded_passages: 51_365,
            has_agent: true,
            has_summaries: false,
            summaries_written: 300,
            summary_state: "writing",
            has_code: false,
            is_on: true,
            answer: Value::Null,
            projects: Value::Null,
            second: None,
            change_map: String::new(),
            after: String::new(),
            has_clock: false,
        }
    }
}

impl Setup {
    /// A map of so many conversations.
    pub fn map(nodes: u32) -> Self {
        Self {
            nodes: Some(nodes),
            ..Self::default()
        }
    }

    /// A map whose first conversation has a transcript, and an answer that names its task.
    pub fn with_conversation() -> Self {
        let mut row = chat_row(0, 1.0);
        row["passage"]["turnUuid"] = json!("u-1");
        Self {
            answer: answered("That was #100.", &[row], &[]),
            after: include_str!("../seeds/knowledge_graph_conversation.js").to_owned(),
            ..Self::map(30)
        }
    }

    #[track_caller]
    fn load(&self, last: &str) -> Page {
        let how = Open {
            size: Some(SIZE),
            ..Open::default()
        };
        let function = include_str!("../seeds/knowledge_graph.js").trim_end();
        let change_map = match self.change_map.as_str() {
            "" => "null",
            change => change,
        };
        let seed = format!("({function})({}, {change_map});", json!(self));
        let page = mock_page(&how, &[], &[&seed, &self.after, last]);
        if self.has_clock {
            page.install_clock(None);
        }
        load_app(&page);
        page
    }

    /// Starts the app, and does not open the graph yet.
    #[track_caller]
    pub fn launch(&self) -> Graph {
        let page = self.load("");
        page.wait_for_selector("text=Kangentic", 15_000);
        Graph { page }
    }

    /// Starts the app and opens the graph.
    #[track_caller]
    pub fn open(&self) -> Graph {
        let graph = self.launch();
        graph.open();
        graph
    }

    /// The graph in a window of its own, which has no board and no settings.
    #[track_caller]
    pub fn open_detached(&self) -> Graph {
        let page = self.load(
            "window.electronAPI.popOut.descriptor = { kind: 'knowledge-graph', params: {} };",
        );
        let graph = Graph { page };
        // Such a window has no title bar with the name of the app.
        graph.part("search-input").wait_visible(15_000);
        graph
    }
}

/// A project in the list of the picker.
pub fn project(
    id: &str,
    name: &str,
    conversations: u32,
    task_records: u32,
    last_activity: Option<i64>,
) -> Value {
    json!({
        "id": id,
        "name": name,
        "conversations": conversations,
        "taskRecords": task_records,
        "lastActivityMs": last_activity,
    })
}

/// A row below an answer, as the core sends it: the task of this conversation of the map.
pub fn chat_row(index: u32, strength: f64) -> Value {
    json!({
        "key": format!("task-{index}"),
        "taskId": format!("task-{index}"),
        "displayId": 100 + index,
        "title": format!("Conversation {index}"),
        "strength": strength,
        "docKeys": [format!("conversation::doc-{index}")],
        "passage": { "sessionId": format!("session-{index}"), "turnUuid": format!("u-{index}") },
    })
}

/// An answer of the agent. `rows` are the tasks it is about, and `related` those it was given to read.
pub fn answered(answer: &str, rows: &[Value], related: &[Value]) -> Value {
    json!({
        "ok": true,
        "agentName": "Claude Code",
        "answer": answer,
        "rows": rows,
        "related": related,
        "handedCount": related.len(),
        "promptTokens": 100,
    })
}

/// The number after a word, such as 12 in `Conversation 12`.
pub fn number_after(word: &str, text: &str) -> Option<u32> {
    let word = format!("{word} ");
    text.split(&word).skip(1).find_map(|rest| {
        let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
        digits.parse().ok()
    })
}

/// The title of a conversation that is drawn on the map, and where.
#[derive(Clone, Debug, Deserialize)]
pub struct Title {
    pub text: String,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Title {
    /// A place near its start, which is where its conversation is drawn.
    pub fn aim(&self) -> (f64, f64) {
        let (_, y) = self.middle();
        (self.x + (self.width / 2.0).min(12.0), y)
    }

    pub fn middle(&self) -> (f64, f64) {
        (self.x + self.width / 2.0, self.y + self.height / 2.0)
    }
}

/// What was on the page during a run of frames.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Watched {
    pub frames: u32,
    /// How many of the frames had the element.
    pub frames_with_match: u32,
    /// The most questions that had been asked in any of the frames.
    pub answer_calls: u32,
}

/// The app with the graph.
pub struct Graph {
    pub page: Page,
}

impl Graph {
    /// An element whose test id is `knowledge-graph-` and this.
    pub fn part(&self, id: &str) -> Locator {
        self.page.get_by_test_id(&format!("knowledge-graph-{id}"))
    }

    /// Opens the graph and waits for what is in it. The part for its index is not there, because it is closed over a map.
    #[track_caller]
    pub fn open(&self) {
        self.part("button").click();
        self.part("page").wait_visible(10_000);
        self.part("body").wait_visible(10_000);
    }

    /// The titles that are drawn. The others are on the page too, with an opacity of 0.
    #[track_caller]
    pub fn titles(&self) -> Vec<Title> {
        self.page.read(
            r#"() => [...document.querySelectorAll('[data-testid="knowledge-graph-node-title"]')]
              .filter((title) => Number(title.style.opacity || '0') > 0)
              .map((title) => {
                const { x, y, width, height } = title.getBoundingClientRect();
                return { text: title.textContent ?? '', x, y, width, height };
              })"#,
            (),
        )
    }

    #[track_caller]
    pub fn title_texts(&self) -> Vec<String> {
        self.titles().into_iter().map(|title| title.text).collect()
    }

    /// The drawn titles that the mouse can get at, because no panel is over them.
    #[track_caller]
    pub fn free_titles(&self) -> Vec<Title> {
        let (width, _) = self.page.viewport_size();
        let is_free = |title: &Title| {
            let (x, y) = title.aim();
            x > 280.0 && x < width - 440.0 && y > 60.0
        };
        self.titles().into_iter().filter(is_free).collect()
    }

    #[track_caller]
    pub fn expect_titles(&self) {
        poll(|| self.titles().len()).until(|count| *count > 0);
    }

    /// Waits until the camera stands still, which it does when the titles stay the same to the last digit for 12 frames. The map
    /// writes them in each frame it draws, and draws none once the camera is at rest. While it still moves, a place that was read
    /// is wrong by the time of the press, and a drag turns the map about the wrong point.
    #[track_caller]
    pub fn expect_camera_at_rest(&self) {
        let is_at_rest = self.page.evaluate(
            r#"async () => {
              const look = () => [...document.querySelectorAll('[data-testid="knowledge-graph-node-title"]')]
                .map((title) => `${title.textContent}|${title.style.opacity}|${title.style.transform}`)
                .join(';');
              let last = look();
              let same = 0;
              for (let frame = 0; frame < 300; frame += 1) {
                await new Promise((resolve) => requestAnimationFrame(() => resolve(null)));
                const now = look();
                same = now === last ? same + 1 : 0;
                last = now;
                if (same >= 12) return true;
              }
              return false;
            }"#,
        );
        assert_eq!(is_at_rest, true, "the camera still moves");
    }

    /// Presses on a conversation of the map, at its title, and gives back which one it was. That stands in the panel that opens,
    /// because the map decides which titles it draws.
    #[track_caller]
    pub fn select_conversation(&self) -> u32 {
        self.expect_titles();
        self.expect_camera_at_rest();
        let Some(title) = self.free_titles().into_iter().next() else {
            panic!("no title is free of the panels: {:?}", self.titles());
        };
        let (x, y) = title.aim();
        self.page.mouse_move(x, y);
        self.page.mouse_down();
        self.page.mouse_up();
        let title = self.part("detail-title");
        expect(&title).to_be_visible();
        number_after("Conversation", &title.inner_text()).expect("the panel names a conversation")
    }

    /// Looks at each of the next frames, for something that must not happen. A poll would pass at its first look, and a single look
    /// at the end would miss what comes and goes. Frames in place of a time give a slow computer as many looks.
    #[track_caller]
    pub fn watch_frames(&self, id: &str) -> Watched {
        self.page.read(
            r#"async ({ id, frames }) => {
              let framesWithMatch = 0;
              let answerCalls = 0;
              for (let frame = 0; frame < frames; frame += 1) {
                await new Promise((resolve) => requestAnimationFrame(() => resolve(null)));
                if (document.querySelector(`[data-testid="knowledge-graph-${id}"]`)) framesWithMatch += 1;
                answerCalls = Math.max(answerCalls, window.__mockGraphAnswerCalls?.length ?? 0);
              }
              return { frames, framesWithMatch, answerCalls };
            }"#,
            json!({ "id": id, "frames": WATCHED_FRAMES }),
        )
    }

    /// Types a question into the box over the map and presses Enter.
    #[track_caller]
    pub fn ask(&self, question: &str) {
        let input = self.part("search-input");
        input.fill(question);
        input.press("Enter");
    }

    /// The questions that went to the core, each with its `question`, `projectId`, `granularity`, `requestId` and `context`.
    #[track_caller]
    pub fn answer_calls(&self) -> Vec<Value> {
        self.page
            .read("() => window.__mockGraphAnswerCalls ?? []", ())
    }

    /// Opens the first conversation through the answer of `Setup::with_conversation`, because its row is a sure aim and the map is not.
    #[track_caller]
    pub fn open_conversation_from_chat(&self) {
        self.ask("what was conversation 0?");
        self.part("chat-row").first().click();
        self.page
            .get_by_test_id("conversation-window")
            .wait_visible(10_000);
    }

    /// The windows of a layer as `kind:anchor`. The layers are `knowledgeGraphWindows`, over the map, and `window`, over the board.
    #[track_caller]
    pub fn windows_in(&self, layer: &str) -> Vec<String> {
        self.page.read(
            "(layer) => Object.values(window.__zustandStores?.[layer]?.getState().windows ?? {})
              .map((one) => `${one.kind}:${one.anchor}`)",
            layer,
        )
    }

    /// The task that the board was asked to open.
    #[track_caller]
    pub fn task_on_board(&self) -> Value {
        self.page
            .evaluate("() => window.__zustandStores.session.getState().detailTaskId")
    }
}
