//! `PtyHostTransport` of `pty-host-client.ts`: how the app reaches a terminal host, and the questions it asks one.

use std::sync::Arc;
use std::time::Duration;

use kangentic_config::platform::AppNapCheckResult;
use kangentic_pty_output::process_tag::census::{HostMemoryCensus, HostMemoryCensusRequest};
use kangentic_pty_output::process_tag::reap::{
    StopProcessRequest, StopProcessResult, TaggedReapRequest, TaggedReapResult, TaskProbeRequest,
    TaskProbeResult,
};
use kangentic_remote_link::Later;
use kangentic_remote_link::error::RemoteError;
use kangentic_remote_link::link::LINK_REQUEST_TIMEOUT;
use kangentic_remote_link::protocol::messages::RemoteHostRequest;
use serde::de::DeserializeOwned;
use serde_json::Value;
use tokio::sync::oneshot;

use crate::processes::exited_root_wait::AgentExitWait;
use crate::protocol::{HostCommand, HostEvent, HostProcessInfo, HostRequest, ProcessIdentity};
use crate::request_errors::HostRequestError;

/// How much longer the app waits than the link, so that the link says first why nothing came.
pub(super) const REMOTE_ANSWER_GRACE: Duration = Duration::from_millis(2_000);

/// What a request gave, as JSON. `None` when it gives nothing.
pub type HostAnswer = Result<Option<Value>, HostRequestError>;

/// Takes the answer of a request, in its order among the events.
pub type TakeAnswer = Box<dyn FnOnce(HostAnswer) + Send>;

/// Hears what the host tells on its own, in order.
pub type HearEvent = Arc<dyn Fn(HostEvent) + Send + Sync>;

/// What became of a request whose time had run out.
#[derive(Debug, Clone, PartialEq)]
pub enum LateEnd {
    /// `onLateResult`
    Answered(Option<Value>),
    /// `onLateError`
    Failed,
    /// `onLateLost`: the host that owed the answer ended.
    Lost,
}

/// Told once, when a request that timed out ends after all.
pub type OnLate = Box<dyn FnOnce(LateEnd) + Send>;

/// Hears an answer that came after the wait for it. An error is an answer that nobody can read.
pub type HearLate<T> = Box<dyn FnOnce(Result<T, HostRequestError>) + Send>;

/// `PtyHostRequestOptions`
pub struct RequestOptions {
    /// The transport has its own when it is missing.
    pub timeout: Option<Duration>,
    pub on_late: Option<OnLate>,
    /// Wait once more when the timer fired far too late, because then this process did not run and an answer may
    /// be there unread.
    pub guards_late_timer: bool,
}

impl Default for RequestOptions {
    fn default() -> Self {
        Self {
            timeout: None,
            on_late: None,
            guards_late_timer: true,
        }
    }
}

impl RequestOptions {
    #[must_use]
    pub fn within(timeout: Duration) -> Self {
        Self {
            timeout: Some(timeout),
            ..Self::default()
        }
    }
}

/// `PtyHostLifecycleListener`
pub trait HostLifecycle: Send + Sync {
    /// `losses` counts the hosts of this run that were lost, this one too.
    fn host_down(&self, losses: u64);
    /// `is_restart` is false for the first host of the run.
    fn host_up(&self, is_restart: bool);
}

/// `PtyHostTransport`: the host in a process of its own, or the core inside the app.
///
/// `attachRendererPort` has no counterpart. A window connects to the process that has the terminals itself, so
/// the app has no port to hand on.
pub trait HostTransport: Send + Sync {
    /// Sends a command and does not wait for it. Never calls back from inside this call.
    fn post(&self, command: HostCommand);

    /// Sends the start of a program, and gives how many hosts were lost before. So a loss that is told later, from
    /// another thread, is known to be the loss of its host or not. The original has one thread and needs none.
    fn post_start(&self, command: HostCommand) -> u64 {
        self.post(command);
        0
    }

    /// Sends the request now. `take` never runs inside this call, and always before a later event is told.
    fn request(&self, request: HostRequest, options: RequestOptions, take: TakeAnswer);

    fn set_event_listener(&self, listener: HearEvent);

    /// Only a host that can end has a use for it.
    fn set_lifecycle_listener(&self, _listener: Arc<dyn HostLifecycle>) {}

    /// The process id of the host. `None` when the terminals are in the app.
    fn host_pid(&self) -> Option<u32>;

    /// Ends what a terminal of a host that is gone left behind.
    fn stop_lost_pty_tree(&self, _pid: u32) {}

    /// The app quits. A host of its own is told and not waited for. The core inside the app writes its transcripts
    /// first, which holds the caller for a second at most.
    fn shut_down(&self, exit_wait: Option<Duration>);
}

impl dyn HostTransport {
    /// Sends the request now. Waiting only takes the answer.
    pub fn ask_json(&self, request: HostRequest, options: RequestOptions) -> Later<HostAnswer> {
        let (sender, answered) = oneshot::channel();
        // It cannot be sent once nobody waits any more.
        self.request(
            request,
            options,
            Box::new(move |answer| drop(sender.send(answer))),
        );
        Box::pin(async move {
            answered
                .await
                .unwrap_or_else(|_| Err(HostRequestError::exited()))
        })
    }

    /// Asks, and reads the answer.
    pub fn ask<T: DeserializeOwned + 'static>(
        &self,
        request: HostRequest,
        options: RequestOptions,
    ) -> Later<Result<T, HostRequestError>> {
        let answer = self.ask_json(request, options);
        Box::pin(async move { read_answer(answer.await?) })
    }

    /// Asks with a time of its own, and hears of an answer that comes after it.
    fn ask_or_hear_late<T: DeserializeOwned + 'static>(
        &self,
        request: HostRequest,
        timeout: Duration,
        on_late: Option<HearLate<T>>,
    ) -> Later<Result<T, HostRequestError>> {
        let hear = |on_late: HearLate<T>| -> OnLate {
            Box::new(move |end| {
                if let LateEnd::Answered(answer) = end {
                    on_late(read_answer(answer));
                }
            })
        };
        let options = RequestOptions {
            on_late: on_late.map(hear),
            ..RequestOptions::within(timeout)
        };
        self.ask(request, options)
    }

    /// `remote(request)`: an operation on the links to the SSH hosts.
    pub fn remote(&self, request: RemoteHostRequest) -> Later<HostAnswer> {
        let options = match &request {
            RemoteHostRequest::Helper { timeout_ms, .. } => {
                let wait = timeout_ms.map_or(LINK_REQUEST_TIMEOUT, Duration::from_millis);
                RequestOptions::within(wait + REMOTE_ANSWER_GRACE)
            }
            _ => RequestOptions::default(),
        };
        self.ask_json(HostRequest::Remote(Box::new(request)), options)
    }

    /// `listProcesses(shellPid)`
    pub fn list_processes(
        &self,
        shell_pid: Option<u32>,
    ) -> Later<Result<Vec<HostProcessInfo>, HostRequestError>> {
        self.ask(
            HostRequest::ListProcesses { shell_pid },
            RequestOptions::default(),
        )
    }

    /// `reapTaggedProcesses(request, timeoutMs, onLateResult)`
    pub fn reap_tagged_processes(
        &self,
        request: TaggedReapRequest,
        timeout: Duration,
        on_late: Option<HearLate<TaggedReapResult>>,
    ) -> Later<Result<TaggedReapResult, HostRequestError>> {
        self.ask_or_hear_late(HostRequest::ReapTaggedProcesses(request), timeout, on_late)
    }

    /// `stopReportedProcess(request, timeoutMs, onLateResult)`
    pub fn stop_reported_process(
        &self,
        request: StopProcessRequest,
        timeout: Duration,
        on_late: Option<HearLate<StopProcessResult>>,
    ) -> Later<Result<StopProcessResult, HostRequestError>> {
        self.ask_or_hear_late(HostRequest::StopReportedProcess(request), timeout, on_late)
    }

    /// `checkReportedProcesses(identities, timeoutMs)`: for each whether it runs, or `None` when that could not
    /// be read.
    pub fn check_reported_processes(
        &self,
        identities: Vec<ProcessIdentity>,
        timeout: Duration,
    ) -> Later<Result<Vec<Option<bool>>, HostRequestError>> {
        self.ask(
            HostRequest::CheckReportedProcesses { identities },
            RequestOptions::within(timeout),
        )
    }

    /// `probeTaskProcesses(request, timeoutMs)`
    pub fn probe_task_processes(
        &self,
        request: TaskProbeRequest,
        timeout: Duration,
    ) -> Later<Result<TaskProbeResult, HostRequestError>> {
        self.ask(
            HostRequest::ProbeTaskProcesses(request),
            RequestOptions::within(timeout),
        )
    }

    /// `awaitAgentExit(taskIds, timeoutMs)`
    pub fn await_agent_exit(
        &self,
        task_ids: Vec<String>,
        timeout: Duration,
    ) -> Later<Result<AgentExitWait, HostRequestError>> {
        self.ask(
            HostRequest::AwaitAgentExit { task_ids },
            RequestOptions::within(timeout),
        )
    }

    /// `requestHostMemoryCensus(transport, request, timeoutMs)`
    pub fn census_host_memory(
        &self,
        request: HostMemoryCensusRequest,
        timeout: Duration,
    ) -> Later<Result<HostMemoryCensus, HostRequestError>> {
        self.ask(
            HostRequest::CensusHostMemory(request),
            RequestOptions::within(timeout),
        )
    }

    /// `requestPtyHostAppNapCheck(transport, timeoutMs)`
    pub fn check_app_nap(
        &self,
        timeout: Duration,
    ) -> Later<Result<AppNapCheckResult, HostRequestError>> {
        self.ask(
            HostRequest::AppNapSelfCheck {},
            RequestOptions::within(timeout),
        )
    }
}

/// The original takes whatever the host answers. Both ends are built together, so an answer of another shape is
/// a defect.
pub(super) fn read_answer<T: DeserializeOwned>(
    answer: Option<Value>,
) -> Result<T, HostRequestError> {
    serde_json::from_value(answer.unwrap_or_default())
        .map_err(|error| RemoteError::named("TypeError", error.to_string()).into())
}
