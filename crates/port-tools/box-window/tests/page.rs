//! A page's end of the WebSocket, against a small core in this process. Nothing is started.
#![expect(clippy::unwrap_used, reason = "test code")]

use std::sync::Arc;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use kangentic_box_window::Windows;
use kangentic_core_link::{
    Failure, OpenTerminal, OutputLimits, Request, Role, Services, SharedState, SnapshotOf,
    TerminalOutput, TerminalPlace, TerminalSnapshot, Topic, Window, claim,
};
use kangentic_run_guard::RunGuard;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;

#[derive(Serialize, Deserialize)]
struct Add(u32);

impl Request for Add {
    const NAME: &'static str = "add";
    type Answer = u32;
}

struct Numbers;

impl Topic for Numbers {
    const NAME: &'static str = "numbers";
    type State = Vec<u32>;
    type Change = u32;
}

/// What the core asks of the window's program, and who claimed a page.
struct Asks;

impl Topic for Asks {
    const NAME: &'static str = "window.asks";
    type State = Value;
    type Change = Value;
}

#[derive(Serialize, Deserialize)]
struct ClaimPage {
    run: String,
    page: u32,
}

impl Request for ClaimPage {
    const NAME: &'static str = "window.claimPage";
    type Answer = ();
}

/// What the page of the main window says to the core.
#[derive(Serialize, Deserialize)]
#[serde(transparent)]
struct PanesSaid(Value);

impl Request for PanesSaid {
    const NAME: &'static str = "window.panesSaid";
    type Answer = Value;
}

struct Core {
    windows: Arc<Windows>,
    news: mpsc::UnboundedReceiver<Value>,
    told: mpsc::UnboundedReceiver<Value>,
    asks: Arc<SharedState<Asks>>,
    _folder: tempfile::TempDir,
    port: u16,
    terminal: Value,
    output: Arc<TerminalOutput>,
    input: mpsc::Receiver<Vec<u8>>,
}

async fn core() -> Core {
    let folder = tempfile::tempdir().unwrap();
    let guard = RunGuard::new(folder.path()).unwrap();
    let claim = claim(&guard, Role::Core).unwrap();
    let host = kangentic_core_link::claim(&guard, Role::Terminals).unwrap();
    let OpenTerminal { id, output, input } = host.terminals().open(OutputLimits::default());
    let numbers = Arc::new(SharedState::<Numbers>::new(Vec::new()));
    let mut services = Services::new();
    services.share(Arc::clone(&numbers)).unwrap();
    let asks = Arc::new(SharedState::<Asks>::new(
        json!({ "run": "this", "waiting": [] }),
    ));
    services.share(Arc::clone(&asks)).unwrap();
    services
        .answer(|_, ClaimPage { run, page }| async move {
            let is_right = (run.as_str(), page) == ("this", 3);
            is_right
                .then_some(())
                .ok_or_else(|| Failure::new("Error", "another page"))
        })
        .unwrap();
    let (say, news) = mpsc::unbounded_channel();
    services
        .answer(move |_, PanesSaid(said)| {
            say.send(said).unwrap();
            async { Ok(json!([])) }
        })
        .unwrap();
    services
        .answer(move |_, Add(number)| {
            let count = numbers.change(|all| {
                all.push(number);
                (vec![number], u32::try_from(all.len()).unwrap())
            });
            async move { Ok(count) }
        })
        .unwrap();
    tokio::spawn(claim.serve(services, std::future::pending()));
    let mut of_host = Services::new();
    of_host
        .answer(move |_, SnapshotOf { session_id, .. }| async move {
            if session_id == "gone" {
                return Err(Failure::new("Error", "no such terminal"));
            }
            Ok(TerminalSnapshot {
                is_cut: false,
                data: session_id,
                place: Some(TerminalPlace {
                    terminal: id,
                    offset: 1,
                }),
            })
        })
        .unwrap();
    tokio::spawn(host.serve(of_host, std::future::pending()));
    let window = Arc::new(Window::connect(&guard, Role::Core).await.unwrap());
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let (tell, told) = mpsc::unbounded_channel();
    let windows = Arc::new(Windows::new(guard, window, tell));
    tokio::spawn(kangentic_box_window::serve(listener, Arc::clone(&windows)));
    Core {
        windows,
        news,
        told,
        asks,
        _folder: folder,
        port,
        terminal: serde_json::to_value(id).unwrap(),
        output,
        input,
    }
}

struct Page(WebSocketStream<TcpStream>);

impl Page {
    async fn open(core: &Core) -> Self {
        let stream = TcpStream::connect(("127.0.0.1", core.port)).await.unwrap();
        let address = format!("ws://127.0.0.1:{}/", core.port);
        Self(
            tokio_tungstenite::client_async(address, stream)
                .await
                .unwrap()
                .0,
        )
    }

    async fn call(&mut self, call: u32, command: &str, members: Value) {
        let text = json!({ "call": call, "command": command, "members": members }).to_string();
        self.0.send(Message::text(text)).await.unwrap();
    }

    async fn hear(&mut self) -> Message {
        let next = tokio::time::timeout(Duration::from_secs(10), self.0.next());
        next.await.unwrap().unwrap().unwrap()
    }

    async fn read(&mut self) -> Value {
        serde_json::from_str(self.hear().await.to_text().unwrap()).unwrap()
    }

    async fn is_quiet(&mut self) -> bool {
        tokio::time::timeout(Duration::from_millis(100), self.0.next())
            .await
            .is_err()
    }
}

#[tokio::test]
async fn a_window_that_the_core_opens_has_a_way_of_its_own() {
    let mut core = core().await;
    let arguments = json!(["--kangentic-page=3"]);
    let open = json!({ "do": "openWindow", "with": { "page": 3, "arguments": arguments } });
    let ask = json!({ "id": 1, "call": open });
    core.asks.change(|state| {
        state["waiting"] = json!([ask]);
        (vec![ask], ())
    });
    let told = tokio::time::timeout(Duration::from_secs(10), core.told.recv());
    let expected = json!({ "open": { "page": 3, "arguments": arguments } });
    assert_eq!(told.await.unwrap(), Some(expected));
    let mut page = Page::open(&core).await;
    page.call(1, "window_page", json!({ "page": 3 })).await;
    assert_eq!(page.read().await, json!({ "call": 1, "ok": null }));
    page.call(2, "core_request", json!({ "name": "add", "params": "7" }))
        .await;
    assert_eq!(page.read().await, json!({ "call": 2, "ok": "1" }));
    let mut other = Page::open(&core).await;
    other.call(1, "window_page", json!({ "page": 4 })).await;
    assert!(other.read().await["refused"].is_string());
}

#[tokio::test]
async fn whoever_has_the_browser_hears_that_a_window_closes() {
    let mut core = core().await;
    let closes = [
        (1, json!({ "page": 3, "act": "close" }), 3),
        // The tools for developers end the app by its main window.
        (2, json!({ "page": null, "act": "close" }), 0),
    ];
    for (id, with, page) in closes {
        let ask = json!({ "id": id, "call": { "do": "onWindow", "with": with } });
        core.asks.change(|state| {
            state["waiting"].as_array_mut().unwrap().push(ask.clone());
            (vec![ask], ())
        });
        let told = tokio::time::timeout(Duration::from_secs(10), core.told.recv());
        assert_eq!(told.await.unwrap(), Some(json!({ "close": page })));
    }
}

impl Core {
    fn ask_panes(&self, id: u32, ask: &Value) {
        let call = json!({ "do": "pane", "with": { "line": "one", "ask": ask } });
        let ask = json!({ "id": id, "call": call });
        self.asks.change(|state| {
            state["waiting"].as_array_mut().unwrap().push(ask.clone());
            (vec![ask], ())
        });
    }

    /// The next `count` things the page says.
    async fn said(&mut self, count: usize) -> Vec<Value> {
        let mut all = Vec::new();
        while all.len() < count {
            let news = tokio::time::timeout(Duration::from_secs(10), self.news.recv());
            all.extend(
                news.await.unwrap().unwrap()["said"]
                    .as_array()
                    .unwrap()
                    .clone(),
            );
        }
        all
    }
}

/// The DevTools of a page, which has one line to the console for each script. It ends with its connection.
async fn devtools(listener: TcpListener) {
    let stream = listener.accept().await.unwrap().0;
    let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
    while let Some(Ok(Message::Text(asked))) = socket.next().await {
        let asked: Value = serde_json::from_str(asked.as_str()).unwrap();
        let mut say = Vec::new();
        let answer = match asked["method"].as_str().unwrap() {
            "Runtime.evaluate" => {
                let line = json!({ "text": asked["params"]["expression"] });
                say.push(json!({ "method": "Runtime.consoleAPICalled", "params": line }));
                say.push(json!({ "method": "Runtime.other", "params": {} }));
                json!({ "id": asked["id"], "result": { "value": 1.50 } })
            }
            "Page.enable" | "Page.getFrameTree" => json!({ "id": asked["id"], "result": {} }),
            _ => json!({ "id": asked["id"], "error": { "code": -32601, "message": "not found" } }),
        };
        say.push(answer);
        for text in say {
            socket.send(Message::text(text.to_string())).await.unwrap();
        }
    }
}

#[tokio::test]
async fn the_tools_drive_the_main_page_and_leave_it_open() {
    let mut core = core().await;
    core.ask_panes(
        1,
        &json!({ "Adopt": { "call": 1, "pane": 2, "window": 0 } }),
    );
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("ws://{}/devtools/page/A", listener.local_addr().unwrap());
    let page = tokio::spawn(devtools(listener));
    core.windows.drive_main_page(address);
    let done = |call: u32| json!({ "Answered": { "call": call, "answer": { "Ok": "Done" } } });
    assert_eq!(core.said(1).await, [done(1)]);

    let act = |call: u32, act: Value| json!({ "Act": { "call": call, "pane": 2, "act": act } });
    let send = |method: &str| json!({ "Send": { "session": null, "method": method, "params": { "expression": "x" } } });
    let methods = json!(["Runtime.consoleAPICalled"]);
    core.ask_panes(
        2,
        &act(3, json!({ "Events": { "stream": 4, "methods": methods } })),
    );
    assert_eq!(core.said(1).await, [done(3)]);
    core.ask_panes(3, &act(5, send("Runtime.evaluate")));
    let event = json!({ "method": "Runtime.consoleAPICalled", "session": null, "params": r#"{"text":"x"}"# });
    assert_eq!(
        core.said(2).await,
        [
            json!({ "DevTools": { "stream": 4, "event": event } }),
            json!({ "Answered": { "call": 5, "answer": { "Ok": { "Text": r#"{"value":1.5}"# } } } }),
        ]
    );
    core.ask_panes(4, &act(6, send("Nothing.known")));
    let refused = json!({ "Command": { "code": -32601, "message": "not found" } });
    assert_eq!(
        core.said(1).await,
        [json!({ "Answered": { "call": 6, "answer": { "Err": refused } } })]
    );
    core.ask_panes(5, &act(7, json!("Close")));
    core.ask_panes(6, &act(8, send("Page.enable")));
    let text = json!({ "Answered": { "call": 8, "answer": { "Ok": { "Text": "{}" } } } });
    assert_eq!(core.said(2).await, [done(7), text]);

    page.abort();
    core.said(1).await;
    core.ask_panes(7, &act(9, send("Page.enable")));
    let gone = json!({ "Answered": { "call": 9, "answer": { "Err": "Closed" } } });
    assert_eq!(core.said(1).await, [gone]);
}

#[tokio::test]
async fn requests_reach_the_core_in_their_order() {
    let core = core().await;
    let mut page = Page::open(&core).await;
    for number in 0..100 {
        let members = json!({ "name": "add", "params": number.to_string() });
        page.call(number, "core_request", members).await;
    }
    let mut answers = Vec::new();
    for _ in 0..100 {
        answers.push(page.read().await);
    }
    // The answers may come in any order. Each says how many had come before it.
    for answer in answers {
        let call = answer["call"].as_u64().unwrap();
        assert_eq!(answer["ok"], (call + 1).to_string());
    }
}

#[tokio::test]
async fn a_refusal_is_the_text_of_a_failure() {
    let core = core().await;
    let mut page = Page::open(&core).await;
    for (command, members, name) in [
        (
            "core_request",
            json!({ "name": "nothing", "params": "{}" }),
            "RefusalError",
        ),
        (
            "core_request",
            json!({ "name": "add", "params": "{" }),
            "LinkError",
        ),
        ("core_request", json!({ "name": "add" }), "TypeError"),
        ("core_follow", json!({ "topic": "numbers" }), "TypeError"),
        ("terminal_join", json!({ "updates": 1 }), "TypeError"),
        ("terminal_drawn", json!({}), "TypeError"),
        ("no_command", json!({}), "TypeError"),
    ] {
        page.call(7, command, members).await;
        let answer = page.read().await;
        assert_eq!(answer["call"], 7, "{command}");
        let failure: Value = serde_json::from_str(answer["refused"].as_str().unwrap()).unwrap();
        assert_eq!(failure["name"], name, "{command}");
    }
}

#[tokio::test]
async fn a_followed_state_comes_whole_then_by_changes_until_it_is_let_go() {
    let core = core().await;
    let mut page = Page::open(&core).await;
    page.call(
        1,
        "core_follow",
        json!({ "topic": "numbers", "updates": 5 }),
    )
    .await;
    assert_eq!(page.read().await, json!({ "call": 1, "ok": 1 }));
    let whole = json!({ "whole": { "revision": 0, "state": [] } }).to_string();
    assert_eq!(page.read().await, json!({ "channel": 5, "message": whole }));

    let mut other = Page::open(&core).await;
    other
        .call(1, "core_request", json!({ "name": "add", "params": "4" }))
        .await;
    other.read().await;
    let change = json!({ "change": { "revision": 1, "change": 4 } }).to_string();
    assert_eq!(
        page.read().await,
        json!({ "channel": 5, "message": change })
    );

    page.call(2, "core_unfollow", json!({ "number": 1 })).await;
    assert_eq!(page.read().await, json!({ "call": 2, "ok": null }));
    other
        .call(2, "core_request", json!({ "name": "add", "params": "5" }))
        .await;
    other.read().await;
    assert!(page.is_quiet().await);
}

#[tokio::test]
async fn a_terminal_sends_more_only_when_the_last_is_drawn() {
    let mut core = core().await;
    let mut page = Page::open(&core).await;
    core.output.append(b"-one");
    let params = json!({ "sessionId": "a session", "settle": true }).to_string();
    page.call(
        0,
        "core_request",
        json!({ "name": "pty-host:snapshot", "params": params }),
    )
    .await;
    let snapshot: Value = serde_json::from_str(page.read().await["ok"].as_str().unwrap()).unwrap();
    assert_eq!(snapshot["data"], "a session");
    let place = &snapshot["place"];
    assert_eq!(place["terminal"], core.terminal);
    let params = json!({
        "name": "add", "params": 7, "snapshot": { "sessionId": "another", "settle": true },
    });
    let asked = json!({ "name": "pty-host:snapshotAfter", "params": params.to_string() });
    page.call(7, "core_request", asked).await;
    let both: Value = serde_json::from_str(page.read().await["ok"].as_str().unwrap()).unwrap();
    assert_eq!(both[0], 1, "what the core says to the first question");
    assert_eq!(both[1]["data"], "another");
    let params = json!({
        "name": "add", "params": 7, "snapshot": { "sessionId": "gone", "settle": true },
    });
    let asked = json!({ "name": "pty-host:snapshotAfter", "params": params.to_string() });
    page.call(8, "core_request", asked).await;
    let both: Value = serde_json::from_str(page.read().await["ok"].as_str().unwrap()).unwrap();
    assert!(both[0].is_u64(), "what the core said is not lost");
    assert_eq!(both[1]["failure"]["message"], "no such terminal");
    page.call(
        1,
        "terminal_join",
        json!({ "terminal": place["terminal"], "offset": place["offset"], "updates": 258 }),
    )
    .await;
    assert_eq!(page.read().await, json!({ "call": 1, "ok": 1 }));
    // 258 is 2 and 1, the smallest part first.
    assert_eq!(
        page.hear().await.into_data().as_ref(),
        b"\x02\x01\x00\x00one"
    );
    core.output.append(b"two");
    assert!(page.is_quiet().await, "the page still draws");
    page.call(2, "terminal_drawn", json!({ "number": 1 })).await;
    assert_eq!(page.read().await["call"], 2);
    assert_eq!(
        page.hear().await.into_data().as_ref(),
        b"\x02\x01\x00\x00two"
    );

    page.call(3, "terminal_type", json!({ "number": 1, "text": "hi" }))
        .await;
    assert_eq!(page.read().await["call"], 3);
    assert_eq!(core.input.recv().await.unwrap(), b"hi");

    page.call(4, "terminal_drawn", json!({ "number": 1 })).await;
    page.read().await;
    core.output.end();
    assert_eq!(
        page.read().await,
        json!({ "channel": 258, "message": "ended" })
    );
}
