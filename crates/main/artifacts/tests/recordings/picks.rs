//! What a click or a box on a board picks, against recordings and the cases of `board-pick.test.ts`.

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use kangentic_artifacts::canvas::board_pick::{
    PickBox, PickInput, ViewerPages, checked_pick_request, pick_board_element, pick_script, picked,
};
use kangentic_artifacts::error::Result;
use kangentic_artifacts::page::live_page::PageFrame;
use kangentic_shared_types::Number;
use serde_json::{Value, json};

use super::support::load;

const BOARD: &str = "http://127.0.0.1:4321/a/board.html";
const VIEWER: &str = "http://127.0.0.1:4321/viewer";

fn input(values: &[Value]) -> PickInput {
    let at = |index: usize| values.get(index).cloned().unwrap_or_default();
    PickInput {
        page_id: at(0),
        frame_url: at(1),
        x: at(2),
        y: at(3),
        width: at(4),
        height: at(5),
    }
}

#[test]
fn checks_a_pick_like_the_original() {
    for case in load("pick-requests") {
        let values: Vec<Value> = (0..6)
            .map(|index| case.raw_argument(index).cloned().unwrap_or_default())
            .collect();
        let answer = match checked_pick_request(&input(&values)) {
            Ok(request) => {
                let number = |value: f64| json!(Number::new(value));
                let size = request.size.map(
                    |size| json!({ "width": number(size.width), "height": number(size.height) }),
                );
                json!({ "request": {
                    "webContentsId": request.page_id, "frameUrl": request.frame_url,
                    "x": number(request.x), "y": number(request.y), "box": size,
                } })
            }
            Err(error) => json!({ "refused": error.to_string() }),
        };
        case.assert_returns(&answer);
    }
}

#[test]
fn writes_the_script_of_the_original() {
    for case in load("pick-scripts") {
        let size = case.argument::<Option<Value>>(2).map(|size| PickBox {
            width: size["width"].as_f64().unwrap(),
            height: size["height"].as_f64().unwrap(),
        });
        case.assert_returns(&pick_script(case.argument(0), case.argument(1), size));
    }
}

#[test]
fn knows_an_answer_that_is_an_element() {
    for case in load("pick-answers") {
        let answer = case.raw_argument(0).cloned().unwrap_or_default();
        case.assert_returns(&picked(&answer).is_some());
    }
}

struct Frame {
    url: &'static str,
    answer: Value,
    asked: Arc<Mutex<Vec<String>>>,
    /// `None` is a frame stuck in a loop.
    below: Option<Vec<Arc<dyn PageFrame>>>,
}

#[async_trait]
impl PageFrame for Frame {
    fn id(&self) -> &str {
        self.url
    }

    fn url(&self) -> &str {
        self.url
    }

    async fn evaluate(&self, script: &str) -> Result<Value> {
        self.asked.lock().unwrap().push(script.to_owned());
        Ok(self.answer.clone())
    }

    async fn children(&self) -> Result<Vec<Arc<dyn PageFrame>>> {
        match &self.below {
            Some(below) => Ok(below.clone()),
            None => std::future::pending().await,
        }
    }
}

/// One viewer with one board, page 7 of window 1.
struct Viewers {
    answer: Value,
    asked: Arc<Mutex<Vec<String>>>,
    is_busy: bool,
}

impl Viewers {
    fn new(answer: Value) -> Self {
        Self {
            answer,
            asked: Arc::default(),
            is_busy: false,
        }
    }
}

impl ViewerPages for Viewers {
    fn shown_in(&self, window_id: u32, page_id: i64) -> Option<Arc<dyn PageFrame>> {
        let frame = |url, below| {
            Arc::new(Frame {
                url,
                answer: self.answer.clone(),
                asked: self.asked.clone(),
                below,
            })
        };
        (window_id == 1 && page_id == 7).then(|| {
            let board = frame(BOARD, (!self.is_busy).then(Vec::new));
            frame(VIEWER, Some(vec![board as _])) as _
        })
    }
}

#[tokio::test]
async fn asks_only_a_board_in_a_viewer_of_the_window() {
    let element = json!({
        "selector": "button.buy", "text": "Buy now", "rect": { "x": 10, "y": 20, "width": 80, "height": 32 },
    });
    let viewers = Viewers::new(element.clone());
    let pick = async |window: u32, values: Value| {
        let picked = pick_board_element(&viewers, window, &input(values.as_array().unwrap())).await;
        match picked {
            Ok(element) => json!(element),
            Err(error) => json!(error.to_string()),
        }
    };
    let elsewhere = "That page is not in this window.";
    assert_eq!(pick(2, json!([7, BOARD, 15, 25])).await, elsewhere);
    assert_eq!(pick(1, json!([8, BOARD, 15, 25])).await, elsewhere);
    // Never the viewer page itself, and nothing once the board has gone.
    assert_eq!(pick(1, json!([7, VIEWER, 15, 25])).await, Value::Null);
    assert_eq!(viewers.asked.lock().unwrap().len(), 0);

    assert_eq!(pick(1, json!([7, BOARD, 15, 25])).await, element);
    assert_eq!(pick(1, json!([7, BOARD, 15, 25, 200, 100])).await, element);
    let scripts = std::mem::take(&mut *viewers.asked.lock().unwrap());
    let size = PickBox {
        width: 200.0,
        height: 100.0,
    };
    assert_eq!(
        scripts,
        [
            pick_script(15.0, 25.0, None),
            pick_script(15.0, 25.0, Some(size))
        ]
    );

    let nothing = Viewers::new(Value::Null);
    let answer = pick_board_element(
        &nothing,
        1,
        &input(&[json!(7), json!(BOARD), json!(1), json!(1)]),
    )
    .await;
    assert_eq!(answer.unwrap(), None);
}

/// The original finds a board the page of which is stuck, and so does a pick, at once.
#[tokio::test(start_paused = true)]
async fn a_board_that_lists_no_frames_is_still_found() {
    let mut viewers = Viewers::new(Value::Null);
    viewers.is_busy = true;
    let began = tokio::time::Instant::now();
    let at = |address: &str| input(&[json!(7), json!(address), json!(1), json!(1)]);
    pick_board_element(&viewers, 1, &at(BOARD)).await.unwrap();
    assert_eq!(viewers.asked.lock().unwrap().len(), 1);
    assert_eq!(began.elapsed(), std::time::Duration::ZERO);

    // Another address may be inside it, and the search for that ends.
    let elsewhere = pick_board_element(&viewers, 1, &at("http://127.0.0.1:4321/gone")).await;
    assert_eq!(elsewhere.unwrap(), None);
    assert_eq!(began.elapsed(), std::time::Duration::from_secs(1));
}
