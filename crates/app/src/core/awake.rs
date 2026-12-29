//! Keeps the computer awake while agents run, and on macOS keeps App Nap away from the core and its workers.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use futures_util::future::LocalBoxFuture;
use kangentic_config::outside::Later;
use kangentic_config::platform::{
    AppNapActivity, AppNapHolder, AppNapReporter, AppNapSelfChecks, MirroredAppNap, StayAwake,
    StayAwakeHolder, TAIL, app_nap_reporter, attach_app_nap, stay_awake_reporter, system_app_nap,
    system_stay_awake_blocker,
};
use kangentic_pty_host::client::transport::HostTransport;
use kangentic_pty_sessions::events::Subscription;
use kangentic_pty_sessions::manager::SessionManager;
use kangentic_retrieval_index::retrieval_client::RetrievalClient;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_startup::running::sessions::SessionMirror;
use tokio::runtime::Handle;

use super::desk::Desk;
use super::outside::Log;
use super::reports;

/// See the module.
pub struct Awake {
    stay_awake: Arc<StayAwake>,
    app_nap: Arc<AppNapActivity>,
    app_nap_reporter: AppNapReporter,
    retrieval: RetrievalClient,
    /// Where the terminals run. None without agents.
    terminals: Option<Arc<dyn HostTransport>>,
    runtime: Handle,
    /// The sessions, for what reads them on another thread. Without agents it stays empty, and nothing is ever held.
    sessions: SessionMirror,
    _mirrored: Vec<Subscription>,
    app_nap_follows: RefCell<Option<Box<dyn Send + Sync>>>,
}

impl Awake {
    pub fn new(
        desk: &Desk,
        retrieval: RetrievalClient,
        agents: Option<(&Rc<SessionManager>, Arc<dyn HostTransport>)>,
    ) -> Self {
        let sessions = SessionMirror::default();
        let app_nap_reporter = app_nap_reporter(Arc::new(Log));
        let mirrored = agents.as_ref().map(|(manager, _)| sessions.attach(manager));
        let app_nap = Arc::new(AppNapActivity::new(
            system_app_nap(),
            Arc::clone(&app_nap_reporter),
            None,
        ));
        if let Some(reports) = reports::here() {
            let held = Arc::clone(&app_nap);
            let state = Arc::new(move || Ok(held.state()));
            reports.run_state.set_app_nap_source(Some(state));
        }
        Self {
            stay_awake: Arc::clone(&desk.stay_awake),
            app_nap,
            app_nap_reporter,
            retrieval,
            terminals: agents.map(|(_, terminals)| terminals),
            runtime: desk.runtime.clone(),
            _mirrored: mirrored.unwrap_or_default(),
            sessions,
            app_nap_follows: RefCell::default(),
        }
    }

    /// `startStayAwakeOnce`. A later change of the setting reaches it through [`Desk::stay_awake`].
    pub fn start_stay_awake(&self, is_enabled: bool) {
        self.stay_awake.start_once(&self.sessions.events(), || {
            let blocker =
                system_stay_awake_blocker(self.runtime.clone(), stay_awake_reporter(Arc::new(Log)));
            StayAwakeHolder::new(
                blocker,
                is_enabled,
                Box::new(|line| tracing::info!("{line}")),
            )
        });
    }

    /// `attachAppNapHolder`, which the search worker follows.
    pub fn attach_app_nap(&self) {
        let retrieval = self.retrieval.clone();
        let mirrored = MirroredAppNap {
            activity: self.app_nap.clone(),
            follower: move |held| {
                retrieval.set_app_nap_held(held);
                Ok(())
            },
            reporter: Arc::clone(&self.app_nap_reporter),
        };
        let holder = AppNapHolder::new(Box::new(mirrored), TAIL, self.runtime.clone());
        let follows = attach_app_nap(Arc::new(holder), &*self.sessions.events());
        self.app_nap_follows.replace(Some(follows));
    }

    /// `runAppNapSelfChecks`
    pub fn check_app_nap(&self) -> LocalBoxFuture<'static, ()> {
        let (activity, reporter) = (
            Arc::clone(&self.app_nap),
            Arc::clone(&self.app_nap_reporter),
        );
        let (retrieval, terminals) = (self.retrieval.clone(), self.terminals.clone());
        Box::pin(async move {
            let ask_terminals = terminals.map(|terminals| {
                move |timeout| -> Later<_> {
                    let answer = terminals.check_app_nap(timeout);
                    Box::pin(async move {
                        answer.await.map(Some).map_err(|error| CaughtError {
                            name: Some(error.name().to_owned()),
                            message: error.to_string(),
                            ..CaughtError::default()
                        })
                    })
                }
            });
            AppNapSelfChecks {
                activity: &activity,
                pty_host: ask_terminals.as_ref().map(|ask| ask as _),
                retrieval_worker: Some(&move |timeout| retrieval.check_app_nap(timeout)),
                reporter: &reporter,
                note_process_failure: &reports::note_app_nap_failure,
                log: &|line| tracing::info!("{line}"),
            }
            .run()
            .await;
        })
    }
}
