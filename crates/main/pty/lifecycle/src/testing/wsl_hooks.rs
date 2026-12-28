//! What a session's WSL hooks call, made up: bridges that log what they were asked, and an MCP server that
//! answers when the test says so.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use futures_util::future::LocalBoxFuture;
use kangentic_agent_common::Platform;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_shared_domain::js;
use serde_json::{Value, json};
use tokio::sync::oneshot;

use super::log::StoryLog;
use super::main_thread::FakeMain;
use super::reports::session_manager_reporter;
use crate::readers::wsl_hook_inbox::{
    HookBridges, HookEvent, PlanApproval, PlanApprovalQuestion, WslHooks,
};
use crate::readers::wsl_mcp_relay::{McpRelay, RelayAnswer, RelayHttp, RelayPost};

/// A time as the recordings write it.
fn whole(milliseconds: f64) -> Value {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a time is a whole number here"
    )]
    let whole = milliseconds as i64;
    json!(whole)
}

struct LoggingBridges(StoryLog);

impl LoggingBridges {
    fn reply(&self, kind: &str, spec: &str, input: &str) -> Option<String> {
        self.0.push(json!([kind, spec, input]));
        (input != "none").then(|| format!("{kind} for {input}"))
    }
}

impl HookBridges for LoggingBridges {
    fn event_lines(&self, event: &HookEvent<'_>, log_error: &dyn Fn(&str)) -> Vec<String> {
        let now = whole(event.now_ms);
        self.0.push(json!([
            "event",
            event.event_type,
            event.directives,
            event.input,
            now
        ]));
        if event.input == "bad" {
            log_error("malformed directive: x");
        }
        let line = js::stringify(&json!({ "ts": now, "type": event.event_type }));
        match event.input {
            "none" => Vec::new(),
            "two" => vec![line, r#"{"second":true}"#.to_owned()],
            _ => vec![line],
        }
    }

    fn background_shell_hint(&self, encoded_spec: &str, input: &str) -> Option<String> {
        self.reply("hint", encoded_spec, input)
    }

    fn browser_policy(&self, encoded_spec: &str, input: &str) -> Option<String> {
        self.reply("policy", encoded_spec, input)
    }

    fn design_edit(&self, encoded_spec: &str, input: &str) -> Option<String> {
        self.reply("edit", encoded_spec, input)
    }

    fn plan_approval(
        &self,
        question: &PlanApprovalQuestion<'_>,
    ) -> Result<Option<PlanApproval>, Caught> {
        let now = whole(question.now_ms);
        self.0.push(json!([
            "plan",
            question.encoded_spec,
            question.input,
            question.decision,
            now
        ]));
        match question.input {
            "throws" => Err(Caught::named("Error", "malformed spec")),
            "none" => Ok(None),
            _ => Ok(Some(PlanApproval {
                marker: json!({ "ts": now, "type": "plan_approval_sent", "detail": "to\u{e9}" }),
                reply: "approved".to_owned(),
            })),
        }
    }
}

/// Posts that wait for their answer, the oldest first.
pub struct WaitingPosts {
    log: StoryLog,
    waiting: RefCell<Vec<oneshot::Sender<String>>>,
}

impl WaitingPosts {
    pub fn new(log: &StoryLog) -> Rc<Self> {
        Rc::new(Self {
            log: log.clone(),
            waiting: RefCell::default(),
        })
    }

    pub fn answer_oldest(&self, answer: &str) {
        let oldest = self.waiting.borrow_mut().remove(0);
        oldest.send(answer.to_owned()).unwrap();
    }
}

/// Logs a post that ends without its answer.
struct Ending {
    log: StoryLog,
    is_answered: bool,
}

impl Ending {
    fn answered(mut self) {
        self.is_answered = true;
    }
}

impl Drop for Ending {
    fn drop(&mut self) {
        if !self.is_answered {
            self.log.push(json!(["relay ends"]));
        }
    }
}

impl RelayHttp for WaitingPosts {
    fn post(&self, post: RelayPost) -> LocalBoxFuture<'static, Result<RelayAnswer, Caught>> {
        let argument = format!("{} {}", post.token, post.url);
        self.log.push(json!(["relay", argument, post.body]));
        let (sender, answered) = oneshot::channel();
        self.waiting.borrow_mut().push(sender);
        let ending = Ending {
            log: self.log.clone(),
            is_answered: false,
        };
        Box::pin(async move {
            let body = answered.await.unwrap();
            ending.answered();
            Ok(RelayAnswer {
                status: 200,
                content_type: "application/json".to_owned(),
                body: Ok(body.into_bytes()),
            })
        })
    }
}

/// With `posts` as the MCP server.
pub fn wsl_hooks_with(main: &FakeMain, log: &StoryLog, posts: Rc<WaitingPosts>) -> WslHooks {
    let thread = main.main();
    WslHooks {
        platform: Platform::Windows,
        bridges: Rc::new(LoggingBridges(log.clone())),
        relay: McpRelay {
            http: posts,
            server: Rc::new(|| None),
            reporter: session_manager_reporter(log),
            timeout: Duration::from_secs(1),
        },
        read_tracked: Rc::new(move |path| {
            let path = path.to_owned();
            Box::pin(thread.with_files(move |files| files.read_text(&path)))
        }),
    }
}

pub fn wsl_hooks(main: &FakeMain, log: &StoryLog) -> WslHooks {
    wsl_hooks_with(main, log, WaitingPosts::new(log))
}
