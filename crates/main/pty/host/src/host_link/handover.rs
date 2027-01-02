//! How an app leaves its agents in the host for the version that replaces it, and how that version takes them over.
//!
//! The app asks for `beginHandover` first. All the host said before the answer to it is for that app, and all after it
//! waits for the next one. Then it leaves with [`LeaveHost`]. The next app asks [`HostNumber`], and takes over with
//! [`TakeOverHost`] or has the agents ended with [`EndWaitingHost`].
//!
//! The host never reads the note of an app. It keeps it in its memory, because it holds the token of the tool server and
//! what the user has typed.

use std::time::Duration;

use kangentic_core_link::{LinkError, Request, Role, Window};
use kangentic_run_guard::{RunGuard, TestBox};
use kangentic_shared_types::ExitSequenceStep;
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use tokio::time::timeout;

use crate::protocol::{HostCommand, HostRequest, ToHost};

/// Goes up with every change to what an app and a host say to each other, or to what the note of an app holds. Two
/// versions with different numbers hand nothing over. `handover/messages.json` has an example of each message here, and the
/// recordings of this crate have those of all others.
pub const HANDOVER_NUMBER: u32 = 1;

/// The number that a host gives in the test container, so that a test has two versions with different ones.
const NUMBER_OF_A_TEST: &str = "KANGENTIC_TEST_HANDOVER_NUMBER";

/// What this host answers to [`HostNumber`].
pub(crate) fn number_of_this_host() -> u32 {
    let of_a_test = || std::env::var(NUMBER_OF_A_TEST).ok()?.parse().ok();
    let is_test_box = TestBox::here().is_ok();
    let of_a_test = is_test_box.then(of_a_test).flatten();
    of_a_test.unwrap_or(HANDOVER_NUMBER)
}

/// How long the whole talk with a waiting host may take. The board of the new version waits for it.
const ANSWERS_WITHIN: Duration = Duration::from_secs(2);

/// Asks which version of these messages the host speaks. This question and its answer never change.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostNumber;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HostNumberIs {
    pub number: u32,
    pub pid: u32,
    /// Whether an app has left its agents there.
    pub waits: bool,
}

impl Request for HostNumber {
    const NAME: &'static str = "pty-host:number";
    type Answer = HostNumberIs;
}

/// Has a waiting host end its agents in order, and then itself. This never changes either.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct EndWaitingHost;

impl Request for EndWaitingHost {
    const NAME: &'static str = "pty-host:end";
    /// Whether one waited.
    type Answer = bool;
}

/// How the host ends an agent when no app comes for it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentEnd {
    pub pty_id: u64,
    pub exit_sequence: Vec<ExitSequenceStep>,
    /// The agent ends by itself when its console closes, so nothing is typed.
    pub console_close_is_graceful: bool,
}

/// The app is about to end, and its agents go on. It has no `Debug`, because of the note.
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LeaveHost {
    pub note: Box<RawValue>,
    pub ends: Vec<AgentEnd>,
    /// How long the host waits for the next app.
    pub wait_ms: u64,
}

impl Request for LeaveHost {
    const NAME: &'static str = "pty-host:leave";
    type Answer = ();
}

/// The last numbers that an app has given. The next one goes on after them, because the host may still tell of what has
/// them, or answer a question of the app before.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LastNumbers {
    pub request_id: u64,
    pub pty_id: u64,
    pub process_id: u64,
}

impl LastNumbers {
    /// Takes note of what an app says.
    pub(crate) fn note(&mut self, message: &ToHost) {
        let (last, number) = match message {
            ToHost::Request { id, request } => {
                self.request_id = self.request_id.max(*id);
                match request {
                    HostRequest::Spawn(params) => (&mut self.pty_id, params.pty_id),
                    HostRequest::SpawnRaw(params) => (&mut self.pty_id, params.pty_id),
                    _ => return,
                }
            }
            ToHost::Command(HostCommand::CliSpawn { params }) => {
                (&mut self.process_id, params.process_id)
            }
            _ => return,
        };
        *last = (*last).max(number);
    }
}

/// The app that asks has the terminals from here on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TakeOverHost {
    /// Its own process, which the host never ends.
    pub pid: u32,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TakenOverHost {
    pub note: Box<RawValue>,
    /// The next app goes on with the news after this many.
    pub news_from: u64,
    pub last: LastNumbers,
}

impl Request for TakeOverHost {
    const NAME: &'static str = "pty-host:take-over";
    type Answer = TakenOverHost;
}

/// A host that an earlier app left, and that this app has now.
pub struct WaitingHost {
    pub(super) window: Window,
    pub(super) pid: u32,
    pub(super) news_from: u64,
    last: LastNumbers,
}

impl WaitingHost {
    #[must_use]
    pub const fn last_numbers(&self) -> LastNumbers {
        self.last
    }
}

/// Takes over the host that an earlier app left for this one, with what `read` makes of its note. `None` when none waits,
/// or when it cannot be taken over. Its agents are then told to end, and the host that is started next waits for that, so
/// no agent runs twice.
pub async fn take_over_waiting_host<T>(
    guard: &RunGuard,
    read: impl FnOnce(&RawValue) -> Option<T>,
) -> Option<(WaitingHost, T)> {
    match timeout(ANSWERS_WITHIN, take_over(guard, read)).await {
        Ok(Ok(taken)) => taken,
        // The usual start.
        Ok(Err(LinkError::NotRunning { .. })) => None,
        Ok(Err(error)) => {
            tracing::warn!(
                "[pty-host] the agents of the app before this one are lost to it: {error}"
            );
            None
        }
        Err(_) => {
            tracing::warn!("[pty-host] a host of the app before this one did not answer in time");
            None
        }
    }
}

async fn take_over<T>(
    guard: &RunGuard,
    read: impl FnOnce(&RawValue) -> Option<T>,
) -> Result<Option<(WaitingHost, T)>, LinkError> {
    // A host with another number of the link itself ends its agents when it refuses this connection.
    let window = Window::connect(guard, Role::Terminals).await?;
    let HostNumberIs { number, pid, waits } = window.request(&HostNumber).await?;
    if !waits {
        // Its app is gone, and so it ends.
        return Ok(None);
    }
    if number != HANDOVER_NUMBER {
        tracing::warn!(
            "[pty-host] the app before this one speaks version {number} of the handover and this one {HANDOVER_NUMBER}, so its agents end"
        );
        window.request(&EndWaitingHost).await?;
        return Ok(None);
    }
    let own = std::process::id();
    let TakenOverHost {
        note,
        news_from,
        last,
    } = window.request(&TakeOverHost { pid: own }).await?;
    let Some(note) = read(&note) else {
        // The host ends its agents once this connection is gone, as after any end of an app.
        tracing::warn!(
            "[pty-host] the note of the app before this one cannot be read, so its agents end"
        );
        return Ok(None);
    };
    let host = WaitingHost {
        window,
        pid,
        news_from,
        last,
    };
    Ok(Some((host, note)))
}

#[cfg(test)]
mod tests;
