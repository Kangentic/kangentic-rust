//! Slowing a page down: its network, its processor, and single requests held for a while.
//!
//! All three belong to the connection. They outlive a navigation and end with the session. Each call says
//! whether it worked, because an agent that believes a page is on a slow network when it is not reads every
//! time it measures wrong.
//!
//! Each reaches the page's frames too. While anything is slowed the page attaches its frames as sessions of
//! their own, and every call sends the same command to each of them. Only the page's own answer decides
//! success: a frame can go away between the two sends, and a new one gets the whole state when it attaches.

use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::time::{Instant, timeout_at};

use crate::driver::PageDriver;
use crate::js;
use crate::page::Reply;
use crate::session::{Session, SessionState};
use crate::started::Started;

/// How long a call waits for the frames' answers. One that never answers must not hold it.
const FRAME_COMMAND_WAIT: Duration = Duration::from_millis(2000);

/// A network in the units Chromium takes. A throughput of -1 is no limit.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NetworkConditions {
    pub offline: bool,
    #[serde(serialize_with = "js::serialize")]
    pub latency_ms: f64,
    #[serde(serialize_with = "js::serialize")]
    pub download_bytes_per_second: f64,
    #[serde(serialize_with = "js::serialize")]
    pub upload_bytes_per_second: f64,
}

/// Online, with no added latency and no limit either way.
pub const NO_NETWORK_CONDITIONS: NetworkConditions = NetworkConditions {
    offline: false,
    latency_ms: 0.0,
    download_bytes_per_second: -1.0,
    upload_bytes_per_second: -1.0,
};

/// A processor that is not slowed.
pub(crate) const FULL_CPU_RATE: f64 = 1.0;

/// Hold each request whose URL contains `url_contains` for `delay_ms`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RequestHoldRule {
    pub url_contains: String,
    #[serde(serialize_with = "js::serialize")]
    pub delay_ms: f64,
}

/// What a page is slowed by.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThrottleState {
    pub network: Option<NetworkConditions>,
    #[serde(serialize_with = "js::serialize")]
    pub cpu_throttling_rate: f64,
    pub request_hold_rules: Vec<RequestHoldRule>,
    pub held_now: usize,
    pub held_total: u64,
    /// How many of the page's frames the throttle reaches.
    pub frame_count: usize,
}

/// A `Fetch` pattern for any URL that contains `text`. `*` and `?` are wildcards there and a backslash
/// escapes, so all three are escaped.
#[must_use]
pub fn fetch_pattern_for_substring(text: &str) -> String {
    let mut pattern = String::from("*");
    for character in text.chars() {
        if matches!(character, '\\' | '*' | '?') {
            pattern.push('\\');
        }
        pattern.push(character);
    }
    pattern.push('*');
    pattern
}

pub(crate) fn network_params(conditions: Option<NetworkConditions>) -> Value {
    let conditions = conditions.unwrap_or(NO_NETWORK_CONDITIONS);
    json!({
        "offline": conditions.offline,
        "latency": js::number(conditions.latency_ms),
        "downloadThroughput": js::number(conditions.download_bytes_per_second),
        "uploadThroughput": js::number(conditions.upload_bytes_per_second),
    })
}

pub(crate) fn cpu_params(rate: f64) -> Value {
    json!({ "rate": js::number(rate) })
}

fn fetch_params(rules: &[RequestHoldRule]) -> Value {
    let patterns: Vec<Value> = rules
        .iter()
        .map(|rule| {
            json!({
                "urlPattern": fetch_pattern_for_substring(&rule.url_contains),
                "requestStage": "Request",
            })
        })
        .collect();
    json!({ "patterns": patterns })
}

/// Only frames. A worker is not a page the user sees, and nobody asked for its requests to be held.
fn attach_frames_params() -> Value {
    json!({
        "autoAttach": true,
        "waitForDebuggerOnStart": true,
        "flatten": true,
        "filter": [{ "type": "iframe", "exclude": false }],
    })
}

pub(crate) fn no_frames_params() -> Value {
    json!({ "autoAttach": false, "waitForDebuggerOnStart": false, "flatten": true })
}

impl PageDriver {
    /// Slows the page's network, or lifts that with `None`. A lift with nothing in force sends nothing.
    pub fn set_network_conditions(&self, conditions: Option<NetworkConditions>) -> Started<bool> {
        self.run(move |driver| async move {
            let Some(session) = driver.session() else {
                return false;
            };
            let accepted = {
                let state = session.lock();
                if conditions.is_none() && state.network_conditions.is_none() {
                    return true;
                }
                driver.send(
                    "Network.emulateNetworkConditions",
                    Some(network_params(conditions)),
                )
            };
            if accepted.await.is_err() {
                return false;
            }
            let frames = {
                let mut state = session.lock();
                state.network_conditions = conditions;
                driver.send_to_frames(
                    &state,
                    "Network.emulateNetworkConditions",
                    Some(&network_params(conditions)),
                )
            };
            frames.answered().await;
            driver.sync_frames(&session).await
        })
    }

    /// Slows the page's processor: 2 is twice as slow, and 1 lifts it.
    pub fn set_cpu_throttling_rate(&self, rate: f64) -> Started<bool> {
        self.run(move |driver| async move {
            const METHOD: &str = "Emulation.setCPUThrottlingRate";
            let Some(session) = driver.session() else {
                return false;
            };
            let accepted = {
                let state = session.lock();
                #[expect(
                    clippy::float_cmp,
                    reason = "the same rate asked for again, not a near one"
                )]
                if rate == state.cpu_throttling_rate {
                    return true;
                }
                driver.send(METHOD, Some(cpu_params(rate)))
            };
            if accepted.await.is_err() {
                return false;
            }
            let frames = {
                let mut state = session.lock();
                state.cpu_throttling_rate = rate;
                driver.send_to_frames(&state, METHOD, Some(&cpu_params(rate)))
            };
            frames.answered().await;
            driver.sync_frames(&session).await
        })
    }

    /// Holds every request whose URL contains a rule's text for that rule's delay, before it is sent. No
    /// rules lifts the holds: whatever is held goes on at once.
    ///
    /// The rules are in place before the interception is asked for, so a request paused the moment it
    /// starts finds its rule. A refusal puts the ones before back.
    pub fn set_request_holds(&self, rules: Vec<RequestHoldRule>) -> Started<bool> {
        self.run(move |driver| async move {
            let Some(session) = driver.session() else {
                return false;
            };
            let (method, params) = if rules.is_empty() {
                ("Fetch.disable", None)
            } else {
                ("Fetch.enable", Some(fetch_params(&rules)))
            };
            let (previous_rules, accepted) = {
                let mut state = session.lock();
                if rules.is_empty() && state.request_hold_rules.is_empty() {
                    return true;
                }
                let lifts = rules.is_empty();
                let previous_rules = std::mem::replace(&mut state.request_hold_rules, rules);
                if lifts {
                    session.release_holds(&mut state);
                } else if previous_rules.is_empty() {
                    state.held_total = 0;
                }
                (previous_rules, driver.send(method, params.clone()))
            };
            if accepted.await.is_err() {
                session.lock().request_hold_rules = previous_rules;
                return false;
            }
            let frames = driver.send_to_frames(&session.lock(), method, params.as_ref());
            frames.answered().await;
            driver.sync_frames(&session).await
        })
    }

    /// What the page is slowed by, or `None` when nothing is attached.
    #[must_use]
    pub fn throttle_state(&self) -> Option<ThrottleState> {
        let session = self.session()?;
        let state = session.lock();
        Some(ThrottleState {
            network: state.network_conditions,
            cpu_throttling_rate: state.cpu_throttling_rate,
            request_hold_rules: state.request_hold_rules.clone(),
            held_now: state.held_now(),
            held_total: state.held_total,
            frame_count: state.frame_sessions.len(),
        })
    }

    /// Sends one command to every frame. The page's own is sent first, by the caller.
    fn send_to_frames(
        &self,
        state: &SessionState,
        method: &str,
        params: Option<&Value>,
    ) -> FrameAnswers {
        FrameAnswers {
            deadline: Instant::now() + FRAME_COMMAND_WAIT,
            replies: state
                .frame_sessions
                .keys()
                .map(|frame| {
                    let params = params.cloned().unwrap_or_else(|| json!({}));
                    self.page().send(frame, method, Some(params))
                })
                .collect(),
        }
    }

    /// Attaches the page's frames while anything is slowed, and lets them go once nothing is. `false` when
    /// the page refused to attach them.
    async fn sync_frames(&self, session: &Session) -> bool {
        const METHOD: &str = "Target.setAutoAttach";
        let (wanted, asked) = {
            let mut state = session.lock();
            let wanted = state.throttle_in_force();
            if wanted == state.frame_auto_attach {
                return true;
            }
            let params = if wanted {
                attach_frames_params()
            } else {
                state.frame_auto_attach = false;
                no_frames_params()
            };
            (wanted, self.send(METHOD, Some(params)))
        };
        let accepted = asked.await.is_ok();
        if wanted {
            if accepted {
                session.lock().frame_auto_attach = true;
            }
            return accepted;
        }
        // The frames go either way. A frame inside a frame belongs to that one and goes with it.
        let releases: Vec<Reply> = {
            let mut state = session.lock();
            std::mem::take(&mut state.frame_sessions)
                .into_iter()
                .filter(|(_, parent)| parent.is_empty())
                .map(|(frame, _)| {
                    self.send(
                        "Target.detachFromTarget",
                        Some(json!({ "sessionId": frame })),
                    )
                })
                .collect()
        };
        for release in releases {
            // A refusal means the frame already went away.
            let _ = release.await;
        }
        true
    }
}

/// The frames' answers to one command. All of them were sent it already.
struct FrameAnswers {
    deadline: Instant,
    replies: Vec<Reply>,
}

impl FrameAnswers {
    /// Ends when every frame answered, refused, or used its time up.
    async fn answered(self) {
        for reply in self.replies {
            // A frame that refuses or is late keeps the speed it has.
            let _ = timeout_at(self.deadline, reply).await;
        }
    }
}

impl Session {
    /// Gives a new frame everything in force, has it attach its own frames, and lets it run.
    ///
    /// Chromium holds a new frame until it is told to run, and the page's load waits on it. So every
    /// command goes out in one go, the release included, and no answer is waited for. A frame runs its
    /// commands in order, so the throttles are in place before its first line.
    pub(crate) fn configure_frame(&self, frame: &str) {
        if self.page_is_destroyed() {
            return;
        }
        let mut state = self.lock();
        if !state.throttle_in_force() || !state.frame_sessions.contains_key(frame) {
            // Announced as the last throttle was lifted. It still waits for us, so it is told to run and
            // then let go. Asked of the throttles and not of `frame_auto_attach`, which is not set yet when
            // Chromium announces the frames a page already had.
            let parent = state.frame_sessions.get(frame).cloned().unwrap_or_default();
            state.forget_frame(frame);
            self.send(frame, "Runtime.runIfWaitingForDebugger", Some(json!({})));
            self.send(
                &parent,
                "Target.detachFromTarget",
                Some(json!({ "sessionId": frame })),
            );
            return;
        }
        // The frame's own requests and lines belong in the page's lists.
        self.send(frame, "Network.enable", Some(json!({})));
        self.send(frame, "Console.enable", Some(json!({})));
        if state.network_conditions.is_some() {
            let params = network_params(state.network_conditions);
            self.send(frame, "Network.emulateNetworkConditions", Some(params));
        }
        if state.cpu_is_slowed() {
            let params = cpu_params(state.cpu_throttling_rate);
            self.send(frame, "Emulation.setCPUThrottlingRate", Some(params));
        }
        if !state.request_hold_rules.is_empty() {
            let params = fetch_params(&state.request_hold_rules);
            self.send(frame, "Fetch.enable", Some(params));
        }
        self.send(frame, "Target.setAutoAttach", Some(attach_frames_params()));
        self.send(frame, "Runtime.runIfWaitingForDebugger", Some(json!({})));
    }
}
