//! The sessions as the tools ask for them, from threads of their own. The session manager lives on the desk's.

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use futures_util::future::LocalBoxFuture;
use kangentic_devtools::preview::stop::ProcessListing;
use kangentic_devtools::reply::Unexpected;
use kangentic_devtools::scroll_latency::{HostDiagnostics, HostError};
use kangentic_devtools::server::app::{InspectedSessions, SessionDimensions, SessionPipelineStats};
use kangentic_devtools::terminal::composed_width_sampler::{
    ComposedSampleDimensions, ComposedSampleSource,
};
use kangentic_diagnostics::lag::round_trip_probe::HostRoundTripReading;
use kangentic_pty_host::client::transport::{HostTransport, RequestOptions};
use kangentic_pty_host::host_transport::UtilityHostTransport;
use kangentic_pty_host::protocol::{HostProcessInfo, HostRequest, WriteOrigin};
use kangentic_pty_host::request_errors::HostRequestError;
use kangentic_pty_sessions::manager::SessionManager;
use kangentic_shared_types::{Number, SessionEvent};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use tokio::sync::oneshot;

use std::rc::Rc;

use kangentic_pty_session_access::sessions::SessionsAfar;

type Asked<T> = LocalBoxFuture<'static, Result<T, HostRequestError>>;

/// The same value as another crate has it. The names of the fields are the same.
pub fn as_the_other<T: DeserializeOwned>(value: &impl Serialize) -> Result<T, String> {
    let value = serde_json::to_value(value).map_err(|error| error.to_string())?;
    serde_json::from_value(value).map_err(|error| error.to_string())
}

/// The sessions and the terminals' process, which there are only with agents.
#[derive(Clone)]
pub struct SessionsForTools {
    pub sessions: SessionsAfar,
    pub host: Arc<UtilityHostTransport>,
}

impl SessionsForTools {
    async fn ask<T: Send + 'static>(
        &self,
        work: impl FnOnce(&Rc<SessionManager>) -> Asked<T> + Send + 'static,
    ) -> Result<T, String> {
        let (tell, told) = oneshot::channel();
        self.sessions.0.tell(move |manager| {
            let asked = work(manager);
            tokio::task::spawn_local(async move {
                // Nobody waits any more when this fails.
                let _ = tell.send(asked.await.map_err(|error| error.to_string()));
            });
        });
        told.await
            .unwrap_or_else(|_| Err("The sessions have ended".to_owned()))
    }

    async fn ask_host<T: DeserializeOwned + Send + 'static>(
        &self,
        request: HostRequest,
        options: RequestOptions,
    ) -> Result<T, HostError> {
        let host: &dyn HostTransport = &*self.host;
        let answer = host.ask::<T>(request, options).await;
        answer.map_err(|error| HostError(error.to_string()))
    }
}

#[async_trait]
impl HostDiagnostics for SessionsForTools {
    async fn lag_report(&self) -> Result<Value, HostError> {
        self.ask_host(HostRequest::DevLagReport {}, RequestOptions::default())
            .await
    }

    async fn arm_round_trip_probe(&self, duration_ms: Number) -> Result<(), HostError> {
        let request = HostRequest::DevArmRoundTripProbe { duration_ms };
        let _: Value = self.ask_host(request, RequestOptions::default()).await?;
        Ok(())
    }

    async fn read_round_trip_probe(&self) -> Result<HostRoundTripReading, HostError> {
        self.ask_host(
            HostRequest::DevReadRoundTripProbe {},
            RequestOptions::default(),
        )
        .await
    }

    /// V8 writes such a profile. The port's host has no V8.
    async fn cpu_profile(
        &self,
        _duration_ms: Number,
        _timeout: Duration,
    ) -> Result<String, HostError> {
        Err(HostError(
            "The terminal host has no CPU profiler in this app".to_owned(),
        ))
    }
}

#[async_trait]
impl InspectedSessions for SessionsForTools {
    fn session_ids(&self) -> Vec<String> {
        let listed = self.sessions.ask(|manager| {
            let sessions = manager.list_sessions().into_iter();
            sessions.map(|session| session.id).collect()
        });
        listed.unwrap_or_default()
    }

    async fn terminal_dimensions(&self) -> Result<Vec<SessionDimensions>, Unexpected> {
        let read = self.ask(|manager| manager.terminal_dimensions()).await;
        read.and_then(|read| as_the_other(&read))
            .map_err(Unexpected)
    }

    async fn raw_scrollback(&self, session_id: &str) -> Result<String, Unexpected> {
        let id = session_id.to_owned();
        let read = self
            .ask(move |manager| manager.raw_scrollback(&id, None))
            .await;
        read.map_err(Unexpected)
    }

    async fn serialized_frame(&self, session_id: &str) -> Result<String, Unexpected> {
        let id = session_id.to_owned();
        let read = self.ask(move |manager| manager.serialized_frame(&id)).await;
        read.map_err(Unexpected)
    }

    async fn pipeline_stats(&self) -> Result<Vec<SessionPipelineStats>, Unexpected> {
        let read = self.ask(|manager| manager.pipeline_stats()).await;
        read.and_then(|read| as_the_other(&read))
            .map_err(Unexpected)
    }

    fn activity_stats(&self, session_id: &str) -> Value {
        let read = self.sessions.of(session_id, |manager, id| {
            let stats = manager.telemetry().engine().stats_snapshot(id)?;
            serde_json::to_value(stats).ok()
        });
        read.unwrap_or(Value::Null)
    }

    fn ingest_event(&self, session_id: &str, event: Value) -> Result<(), Unexpected> {
        let event: SessionEvent =
            serde_json::from_value(event).map_err(|error| Unexpected(error.to_string()))?;
        let id = session_id.to_owned();
        self.sessions
            .0
            .tell(move |manager| manager.telemetry().ingest_events(&id, vec![event], true));
        Ok(())
    }

    fn write(&self, session_id: &str, data: &str) {
        let (id, data) = (session_id.to_owned(), data.to_owned());
        self.sessions
            .0
            .tell(move |manager| manager.write(&id, &data, WriteOrigin::System));
    }
}

#[async_trait]
impl ComposedSampleSource for SessionsForTools {
    async fn terminal_dimensions(
        &self,
    ) -> Result<Vec<ComposedSampleDimensions>, Box<dyn std::error::Error + Send + Sync>> {
        let read = self.ask(|manager| manager.terminal_dimensions()).await?;
        let sample = |of: kangentic_pty_sessions::manager::SessionTerminalDimensions| {
            ComposedSampleDimensions {
                session_id: of.session_id,
                pty_cols: of.pty_cols,
                pty_rows: of.pty_rows,
                last_cols: of.last_cols,
                last_rows: of.last_rows,
                in_alt_screen: of.in_alt_screen,
            }
        };
        Ok(read.into_iter().map(sample).collect())
    }

    async fn raw_scrollback(
        &self,
        session_id: &str,
    ) -> Result<String, Box<dyn std::error::Error + Send + Sync>> {
        let id = session_id.to_owned();
        Ok(self
            .ask(move |manager| manager.raw_scrollback(&id, None))
            .await?)
    }
}

#[async_trait]
impl ProcessListing for SessionsForTools {
    async fn list(&self) -> Result<Vec<HostProcessInfo>, HostError> {
        let host: &dyn HostTransport = &*self.host;
        let listed = host.list_processes(None).await;
        listed.map_err(|error| HostError(error.to_string()))
    }
}
