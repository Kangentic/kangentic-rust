//! The app's window without a window, for the test container.
//!
//! On Windows the end to end specs drive the page inside the port's real window. The web view of Linux has no way
//! in for them. There the real page runs in Chromium, and this program stands between it and the real core: the same
//! commands as `crates/app/src/window.rs`, over a WebSocket. `scripts/port-spec/box-page.mjs` is the page's end.
//!
//! **What the page sends** is JSON: `{"call": 1, "command": "core_request", "members": {...}}`.
//!
//! **What it gets** is `{"call": 1, "ok": ...}`, or `{"call": 1, "refused": "..."}` with the text of a `Failure`.
//! What a `Channel` hears comes as `{"channel": 1, "message": "..."}`. Output of a terminal is a binary message, with
//! the channel's number in its first four bytes, the smallest first.
//!
//! The terminals are in a process of their own, as in the app's window. It is there once the core started it.
//!
//! Each connection is one load of the page. When it closes, everything it had open goes, as in `Bridge::forget_page`.
//! Unlike the app's window it does not look for a new process when one ends. No spec ends the core or the terminals. And
//! it is there only once the core is, so no page here waits for one.

mod own_page;
mod windows;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use kangentic_core_link::{
    Failure, JoinFrom, LinkError, Request, Role, SnapshotAfter, SnapshotOf, SnapshotOrFailure,
    TerminalEvent, TerminalId, Window,
};
use kangentic_run_guard::RunGuard;
use serde::Deserialize;
use serde_json::value::RawValue;
use serde_json::{Value, json};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Notify, OnceCell, mpsc};
use tokio::task::{AbortHandle, JoinSet};
use tokio_tungstenite::accept_async;
use tokio_tungstenite::tungstenite::Message;

pub use windows::Windows;

/// How often the terminals are looked for, once the page asks for one.
const LOOK_AGAIN: Duration = Duration::from_millis(50);

/// The way to the terminals, which the first page that needs them opens.
struct Terminals {
    guard: RunGuard,
    window: OnceCell<Arc<Window>>,
}

impl Terminals {
    async fn window(&self) -> Arc<Window> {
        let connect = || async {
            loop {
                if let Ok(window) = Window::connect(&self.guard, Role::Terminals).await {
                    return Arc::new(window);
                }
                tokio::time::sleep(LOOK_AGAIN).await;
            }
        };
        Arc::clone(self.window.get_or_init(connect).await)
    }
}

/// Serves pages until the caller drops it.
pub async fn serve(listener: TcpListener, windows: Arc<Windows>) {
    let terminals = Arc::new(Terminals {
        guard: windows.guard.clone(),
        window: OnceCell::new(),
    });
    let mut pages = JoinSet::new();
    let of_core = Arc::clone(&windows);
    pages.spawn(async move { of_core.answer_the_core().await });
    loop {
        // An error is one connection that was gone before it was taken.
        if let Ok((stream, _)) = listener.accept().await {
            pages.spawn(serve_page(
                stream,
                Arc::clone(&windows),
                Arc::clone(&terminals),
            ));
        }
        while pages.try_join_next().is_some() {}
    }
}

async fn serve_page(stream: TcpStream, windows: Arc<Windows>, terminal_host: Arc<Terminals>) {
    // Else a letter waits up to 40 ms in the socket behind the answer to its key, which Tauri's own way does not do.
    let _ = stream.set_nodelay(true);
    // Not a WebSocket, so not the page.
    let Ok(socket) = accept_async(stream).await else {
        return;
    };
    let (mut to_page, mut from_page) = socket.split();
    let (say, mut said) = mpsc::unbounded_channel();
    let mut page = Page {
        window: Arc::clone(&windows.main),
        windows,
        terminal_host,
        say,
        last: 0,
        followers: HashMap::new(),
        terminals: HashMap::new(),
        tasks: JoinSet::new(),
    };
    loop {
        tokio::select! {
            heard = from_page.next() => match heard {
                Some(Ok(Message::Text(text))) => page.hear(text.as_str()).await,
                Some(Ok(Message::Close(_)) | Err(_)) | None => return,
                Some(Ok(_)) => {}
            },
            // The page holds one end, so this never gives nothing.
            Some(message) = said.recv() => if to_page.send(message).await.is_err() {
                return;
            },
        }
        while page.tasks.try_join_next().is_some() {}
    }
}

#[derive(Deserialize)]
struct Called {
    call: u64,
    command: String,
    #[serde(default)]
    members: Value,
}

struct Joined {
    typed: mpsc::UnboundedSender<String>,
    drawn: Arc<Notify>,
}

/// What one load of the page has open. Its tasks end when it is dropped.
struct Page {
    windows: Arc<Windows>,
    /// Its own way to the core.
    window: Arc<Window>,
    terminal_host: Arc<Terminals>,
    say: mpsc::UnboundedSender<Message>,
    last: u64,
    followers: HashMap<u64, AbortHandle>,
    terminals: HashMap<u64, Joined>,
    tasks: JoinSet<()>,
}

fn refused(failure: &Failure) -> String {
    serde_json::to_string(failure).unwrap_or_else(|_| failure.message.clone())
}

fn failure(error: LinkError) -> Failure {
    match error {
        LinkError::Failed(failure) => failure,
        // As `not_yet` in `crates/shared/app-link/src/messages.rs`.
        LinkError::UnknownName { .. } => {
            Failure::new("RefusalError", "This part of the app is not available yet.")
        }
        error => Failure::new("LinkError", error.to_string()),
    }
}

fn answer(call: u64, answered: Result<Value, Failure>) -> Message {
    Message::text(match answered {
        Ok(value) => json!({ "call": call, "ok": value }).to_string(),
        Err(failure) => json!({ "call": call, "refused": refused(&failure) }).to_string(),
    })
}

fn update(channel: u32, message: &str) -> Message {
    Message::text(json!({ "channel": channel, "message": message }).to_string())
}

fn output(channel: u32, bytes: &[u8]) -> Message {
    Message::binary([&channel.to_le_bytes(), bytes].concat())
}

impl Page {
    /// Takes one message of the page. Requests are on their way to the core when this returns, so they keep their order.
    async fn hear(&mut self, text: &str) {
        let Ok(Called {
            call,
            command,
            members,
        }) = serde_json::from_str(text)
        else {
            eprintln!("box-window: the page sent something that is no call");
            return;
        };
        let answered = match command.as_str() {
            // Answers by itself, once the core has.
            "core_request" => return self.request(call, &members).await,
            // The page's first word: which window it is in.
            "window_page" => self.loads(&members).await,
            "core_follow" => self.follow(&members),
            "terminal_join" => self.join(&members),
            "core_unfollow" => self.with_number(&members, |page, number| {
                if let Some(task) = page.followers.remove(&number) {
                    task.abort();
                }
            }),
            "terminal_drawn" => self.with_number(&members, |page, number| {
                if let Some(joined) = page.terminals.get(&number) {
                    joined.drawn.notify_one();
                }
            }),
            "terminal_type" => self.with_number(&members, |page, number| {
                if let (Some(joined), Some(text)) =
                    (page.terminals.get(&number), members["text"].as_str())
                {
                    // Fails only when the terminal has ended.
                    let _ = joined.typed.send(text.to_owned());
                }
            }),
            "terminal_leave" => self.with_number(&members, |page, number| {
                // Its task ends by itself, once what was typed is on its way.
                drop(page.terminals.remove(&number));
            }),
            _ => Err(wrong(&format!("the window has no command {command}"))),
        };
        // Fails only when the page is gone.
        let _ = self.say.send(answer(call, answered));
    }

    async fn loads(&mut self, members: &Value) -> Result<Value, Failure> {
        let page = members["page"]
            .as_u64()
            .and_then(|page| u32::try_from(page).ok());
        let page = page.ok_or_else(|| wrong("window_page takes a page"))?;
        self.window = self.windows.loads(page).await.map_err(|error| {
            eprintln!("box-window: page {page} has no way to the core: {error}");
            failure(error)
        })?;
        Ok(Value::Null)
    }

    async fn request(&mut self, call: u64, members: &Value) {
        if members["name"] == SnapshotOf::NAME {
            return self.ask_terminals(call, members);
        }
        if members["name"] == SnapshotAfter::NAME {
            return self.ask_core_then_terminals(call, members);
        }
        let asked = match (members["name"].as_str(), members["params"].as_str()) {
            (Some(name), Some(params)) => match RawValue::from_string(params.to_owned()) {
                Ok(params) => self.window.ask_by_name(name, params).await.map_err(failure),
                Err(error) => Err(failure(error.into())),
            },
            _ => Err(wrong("core_request takes a name and params")),
        };
        let say = self.say.clone();
        self.tasks.spawn(async move {
            let answered = match asked {
                Ok(asked) => asked.await.map_err(failure),
                Err(failure) => Err(failure),
            };
            // The page reads the answer as text, as it gets it from the app's window.
            let answered = answered.map(|value| Value::from(value.get()));
            let _ = say.send(answer(call, answered));
        });
    }

    /// It waits for the terminals by itself, so that the core still hears the page.
    fn ask_terminals(&mut self, call: u64, members: &Value) {
        let asked = members["params"]
            .as_str()
            .map(serde_json::from_str::<SnapshotOf>);
        let (terminals, say) = (Arc::clone(&self.terminal_host), self.say.clone());
        self.tasks.spawn(async move {
            let answered = match asked {
                Some(Ok(asked)) => terminals
                    .window()
                    .await
                    .request(&asked)
                    .await
                    .map_err(failure),
                _ => Err(wrong("core_request takes a name and params")),
            };
            let answered = answered.and_then(|snapshot| {
                let text =
                    serde_json::to_string(&snapshot).map_err(|error| wrong(&error.to_string()))?;
                Ok(Value::from(text))
            });
            let _ = say.send(answer(call, answered));
        });
    }

    /// As the app's window does it, so that a page here meets the same order.
    fn ask_core_then_terminals(&mut self, call: u64, members: &Value) {
        let params = members["params"].as_str().unwrap_or_default();
        let asked = serde_json::from_str::<SnapshotAfter>(params);
        let (window, terminals) = (Arc::clone(&self.window), Arc::clone(&self.terminal_host));
        let say = self.say.clone();
        self.tasks.spawn(async move {
            let both = async {
                let asked = asked.map_err(|error| wrong(&error.to_string()))?;
                let params = RawValue::from_string(asked.params.to_string())
                    .map_err(|error| failure(error.into()))?;
                let first = window.ask_by_name(&asked.name, params).await;
                let first = first.map_err(failure)?.await.map_err(failure)?;
                let terminals = terminals.window().await;
                let snapshot = match terminals.request(&asked.snapshot).await {
                    Ok(snapshot) => SnapshotOrFailure::Snapshot(snapshot),
                    Err(error) => SnapshotOrFailure::Failed {
                        failure: failure(error),
                    },
                };
                serde_json::to_string(&(first, snapshot)).map_err(|error| wrong(&error.to_string()))
            };
            let answered = both.await.map(Value::from);
            // Fails only when the page is gone.
            let _ = say.send(answer(call, answered));
        });
    }

    fn follow(&mut self, members: &Value) -> Result<Value, Failure> {
        let topic = members["topic"].as_str().map(str::to_owned);
        let (Some(topic), Some(channel)) = (topic, channel_of(members)) else {
            return Err(wrong("core_follow takes a topic and updates"));
        };
        let (window, say) = (Arc::clone(&self.window), self.say.clone());
        let task = self.tasks.spawn(async move {
            let mut follower = match window.follow_by_name(&topic).await {
                Ok(follower) => follower,
                Err(error) => return eprintln!("box-window: cannot follow {topic}: {error}"),
            };
            loop {
                let next = follower.next().await;
                match next.and_then(|next| Ok(serde_json::to_string(&next)?)) {
                    Ok(text) => drop(say.send(update(channel, &text))),
                    Err(error) => return eprintln!("box-window: cannot follow {topic}: {error}"),
                }
            }
        });
        self.last += 1;
        self.followers.insert(self.last, task);
        Ok(self.last.into())
    }

    fn join(&mut self, members: &Value) -> Result<Value, Failure> {
        let terminal = TerminalId::deserialize(&members["terminal"]).ok();
        let (Some(terminal), Some(channel)) = (terminal, channel_of(members)) else {
            return Err(wrong("terminal_join takes a terminal and updates"));
        };
        let from = members["offset"]
            .as_u64()
            .map_or(JoinFrom::Oldest, JoinFrom::Offset);
        let (typed, keys) = mpsc::unbounded_channel();
        let drawn = Arc::new(Notify::new());
        let reading = read_terminal(
            Arc::clone(&self.terminal_host),
            (terminal, from),
            channel,
            self.say.clone(),
            keys,
            Arc::clone(&drawn),
        );
        self.tasks.spawn(reading);
        self.last += 1;
        self.terminals.insert(self.last, Joined { typed, drawn });
        Ok(self.last.into())
    }

    fn with_number(
        &mut self,
        members: &Value,
        run: impl FnOnce(&mut Self, u64),
    ) -> Result<Value, Failure> {
        let number = members["number"]
            .as_u64()
            .ok_or_else(|| wrong("a number is missing"))?;
        run(self, number);
        Ok(Value::Null)
    }
}

fn wrong(why: &str) -> Failure {
    Failure::new("TypeError", why)
}

fn channel_of(members: &Value) -> Option<u32> {
    members["updates"]
        .as_u64()
        .and_then(|number| u32::try_from(number).ok())
}

/// The next output goes to the page once it says that the last is drawn.
async fn read_terminal(
    terminals: Arc<Terminals>,
    (terminal, from): (TerminalId, JoinFrom),
    channel: u32,
    say: mpsc::UnboundedSender<Message>,
    mut typed: mpsc::UnboundedReceiver<String>,
    drawn: Arc<Notify>,
) {
    let tell = |word: &str| drop(say.send(update(channel, word)));
    let window = terminals.window().await;
    let Ok((mut view, input)) = window.join_terminal(terminal, from).await else {
        return tell("lost");
    };
    let mut is_drawn = true;
    loop {
        tokio::select! {
            // What was typed first, so that all of it is sent before a page that left ends this.
            biased;
            text = typed.recv() => {
                let Some(text) = text else { return };
                // A lost connection shows in the next read.
                let _ = input.send(text.as_bytes()).await;
            }
            () = drawn.notified(), if !is_drawn => is_drawn = true,
            event = view.next(), if is_drawn => match event {
                Ok(TerminalEvent::Output { bytes, .. }) => {
                    is_drawn = false;
                    let _ = say.send(output(channel, &bytes));
                }
                Ok(TerminalEvent::Gap { .. }) => tell("gap"),
                Ok(TerminalEvent::Ended) => return tell("ended"),
                Err(_) => return tell("lost"),
            },
        }
    }
}
