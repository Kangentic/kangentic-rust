//! Whether use is counted, and the one way in for every count.

use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError};

use regex::Regex;

use super::umami::{
    UmamiClient, UmamiContext, UmamiProps, UmamiRequest, UsageTransport, build_umami_user_agent,
    resolve_umami_url,
};
use crate::js;
use crate::outside::{Clock, Platform};

/// How often a run with a working agent reports that it is alive.
pub const HEARTBEAT_INTERVAL_MS: i64 = 55 * 60_000;
/// The longest text an event carries, in UTF-16 units.
pub const MAX_ANALYTICS_STRING_LENGTH: usize = 180;

/// What the counting reads from the environment.
#[derive(Debug, Clone, Default)]
pub struct AnalyticsEnvironment {
    /// `KANGENTIC_TELEMETRY`.
    pub telemetry: Option<String>,
    /// `KANGENTIC_UMAMI_URL`.
    pub umami_url: Option<String>,
    /// Whether this build counts when nothing is set. Only a release does.
    pub on_by_default: bool,
}

/// What is known about the app once its window system is up.
#[derive(Debug, Clone)]
pub struct AppFacts {
    pub platform: Platform,
    /// As Node names it: `x64` or `arm64`.
    pub arch: String,
    pub chrome_version: Option<String>,
    pub version: String,
    /// The app's language. Empty when the system names none.
    pub locale: String,
}

/// Counts use, when it is on. One for the whole app.
pub struct Analytics {
    environment: AnalyticsEnvironment,
    clock: Arc<dyn Clock>,
    transport: Arc<dyn UsageTransport>,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    /// There once the counting is on.
    client: Option<Arc<UmamiClient>>,
    /// The request's address and browser name, known when the app is ready.
    destination: Arc<Mutex<Option<(String, String)>>>,
    client_id: Option<String>,
    /// The client id the start waits with, until the app is ready.
    starting: Option<String>,
    started: bool,
    app: Option<AppFacts>,
}

impl Analytics {
    #[must_use]
    pub fn new(
        environment: AnalyticsEnvironment,
        clock: Arc<dyn Clock>,
        transport: Arc<dyn UsageTransport>,
    ) -> Self {
        Self {
            environment,
            clock,
            transport,
            state: Mutex::default(),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn should_enable(&self) -> bool {
        match self.environment.telemetry.as_deref() {
            Some("0" | "false") => false,
            Some("1" | "true") => true,
            _ => self.environment.on_by_default,
        }
    }

    /// Turns the counting on when the environment allows it. Events wait until the client id is known.
    pub fn init(&self) {
        if !self.should_enable() {
            return;
        }
        let transport = Arc::clone(&self.transport);
        let mut state = self.state();
        let destination = Arc::clone(&state.destination);
        let send = move |body| {
            let destination = destination.lock().unwrap_or_else(PoisonError::into_inner);
            let Some((server_url, user_agent)) = &*destination else {
                return;
            };
            if let Some(request) = UmamiRequest::new(server_url, user_agent, &body) {
                transport.post(request);
            }
        };
        state.client = Some(Arc::new(UmamiClient::new(
            Box::new(send),
            Arc::clone(&self.clock),
        )));
    }

    /// Sending starts here, or when the app is ready. An id that comes before [`Self::init`] starts
    /// nothing, as in the original.
    pub fn set_client_id(&self, client_id: &str) {
        let mut state = self.state();
        state.client_id = Some(client_id.to_owned());
        if state.client.is_none() || state.started {
            return;
        }
        state.started = true;
        state.starting = Some(client_id.to_owned());
        self.start_when_ready(state);
    }

    /// The window system is up.
    pub fn app_ready(&self, app: AppFacts) {
        let mut state = self.state();
        state.app = Some(app);
        self.start_when_ready(state);
    }

    fn start_when_ready(&self, mut state: MutexGuard<'_, State>) {
        let State {
            client: Some(client),
            app: Some(app),
            starting,
            destination,
            ..
        } = &mut *state
        else {
            return;
        };
        let Some(client_id) = starting.take() else {
            return;
        };
        let user_agent = build_umami_user_agent(
            app.platform,
            &app.arch,
            app.chrome_version.as_deref().unwrap_or("0"),
        );
        let server_url = resolve_umami_url(self.environment.umami_url.as_deref());
        *destination.lock().unwrap_or_else(PoisonError::into_inner) =
            Some((server_url, user_agent));
        let context = UmamiContext {
            client_id,
            version: app.version.clone(),
            language: if app.locale.is_empty() {
                "en-US".to_owned()
            } else {
                app.locale.clone()
            },
        };
        let client = Arc::clone(client);
        drop(state);
        client.start(context);
    }

    /// The install's anonymous id, once it is known.
    #[must_use]
    pub fn client_id(&self) -> Option<String> {
        self.state().client_id.clone()
    }

    /// Counts one event, when the counting is on.
    pub fn track_event(&self, name: &str, props: Option<UmamiProps>) {
        let client = self.state().client.clone();
        if let Some(client) = client {
            client.track(name, props);
        }
    }
}

/// Whether the run says it is alive: only while an agent works.
#[must_use]
pub const fn should_emit_heartbeat(active_sessions: usize) -> bool {
    active_sessions > 0
}

#[expect(
    clippy::expect_used,
    reason = "both patterns are fixed, and a test runs them"
)]
static PATHS: LazyLock<[Regex; 2]> = LazyLock::new(|| {
    let rest = format!("[^{}:;,)]+", js::SPACE);
    [
        format!(r"[A-Za-z]:\\{rest}"),
        format!("/(?:home|Users|tmp|var|etc|root|opt)/{rest}"),
    ]
    .map(|pattern| Regex::new(&pattern).expect("a fixed pattern"))
});

/// An error's text with its paths taken out, cut to the length an event carries.
#[must_use]
pub fn sanitize_error_message(message: &str) -> String {
    let mut text = message.to_owned();
    for path in &*PATHS {
        text = path.replace_all(&text, "<path>").into_owned();
    }
    js::first_units(&text, MAX_ANALYTICS_STRING_LENGTH)
}
