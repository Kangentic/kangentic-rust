//! Reports what the messages of the pages fail with.
//!
//! The page hears of each failure too. It is told that the core has seen it, so it makes no second report of it.

use std::future::Future;
use std::sync::Arc;

use kangentic_analytics::analytics::handled_report::ErrorReports;
use kangentic_analytics::analytics::ipc_handler_report::{Began, IpcHandlerReports};
use kangentic_analytics::outside::SystemClock;
use kangentic_core_link::Failure;
use kangentic_ipc_handlers::app::Failure as HandlerFailure;
use kangentic_ipc_handlers::register_all::messages::link_failure_of;
use kangentic_shared_content::error_reporting::reported_failure_marker::{
    has_reported_failure_marker, without_reported_failure_marker,
};
use kangentic_shared_types::SeenByCore;
use kangentic_shared_types::ipc;

use super::reported_starts::ReportedStarts;

/// The messages whose answer the page does not wait for.
const LISTENERS: [&str; 21] = [
    ipc::ACCOUNTS_LOGIN_INPUT,
    ipc::ACCOUNTS_LOGIN_RESIZE,
    ipc::BROWSER_AGENT_INPUT_ARMED,
    ipc::CONFIG_SET_SYNC,
    ipc::DETAIL_SYNC_OWNED,
    ipc::GIT_DIFF_SUBSCRIBE,
    ipc::GIT_DIFF_UNSUBSCRIBE,
    ipc::KNOWLEDGE_GRAPH_END_CHAT,
    ipc::KNOWLEDGE_GRAPH_PREWARM,
    ipc::NOTIFICATION_SHOW,
    ipc::PTY_PORT_REQUEST,
    ipc::TRACK_FEATURE_USED,
    ipc::TRACK_RENDERER_ERROR,
    ipc::TRANSCRIBE_AUDIO_CHUNK,
    ipc::TRANSCRIBE_HOLD_TRACE,
    ipc::TRANSCRIBE_LIVE_WRITE,
    ipc::TRANSCRIBE_PREWARM,
    ipc::WINDOW_CLOSE,
    ipc::WINDOW_FLASH_FRAME,
    ipc::WINDOW_MAXIMIZE,
    ipc::WINDOW_MINIMIZE,
];

/// Whether the core reports a failure of this message. The page reports one of any other message itself.
fn is_reported_here(name: &str) -> bool {
    ipc::ALL.iter().any(|(_, channel)| *channel == name)
}

/// The one of a core.
pub struct MessageFailures {
    reports: IpcHandlerReports,
    /// Whoever reports a failed start says so here.
    pub starts: ReportedStarts,
}

impl MessageFailures {
    pub fn new(reports: Arc<dyn ErrorReports>) -> Self {
        Self {
            reports: IpcHandlerReports::new(reports, Arc::new(SystemClock)),
            starts: ReportedStarts::default(),
        }
    }

    /// Has to be taken before the handler is called.
    pub fn begin(&self) -> Began {
        self.reports.begin()
    }

    /// Waits for what the handler of `name` answers.
    pub async fn run<Answer>(
        &self,
        name: &'static str,
        began: Began,
        answering: impl Future<Output = Result<Answer, HandlerFailure>>,
    ) -> Result<Answer, Failure> {
        if LISTENERS.contains(&name) {
            return answering.await.map_err(|error| {
                let error = self.starts.end(&*error);
                self.reports.listener_failed(name, &error);
                link_failure_of(&error, SeenByCore::Seen)
            });
        }
        if !is_reported_here(name) {
            return answering.await.map_err(|error| {
                let error = self.starts.end(&*error);
                let is_known = error.is_reported();
                link_failure_of(
                    &error,
                    if is_known {
                        SeenByCore::Seen
                    } else {
                        SeenByCore::No
                    },
                )
            });
        }
        let answering = async { answering.await.map_err(|error| self.starts.end(&*error)) };
        let answered = self.reports.run_handler(name, began, answering);
        answered.await.map_err(|error| {
            let mut failure = link_failure_of(&error, SeenByCore::Seen);
            if has_reported_failure_marker(&failure.message) {
                failure.seen = SeenByCore::Reported;
                failure.message = without_reported_failure_marker(&failure.message).to_owned();
            }
            failure
        })
    }
}

#[cfg(test)]
mod tests {
    use std::future::ready;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, Ordering};

    use kangentic_analytics::analytics::caught::Caught;
    use kangentic_analytics::analytics::handled_report::{
        ChokepointDetails, ChokepointReporter, ReportDetails,
    };
    use kangentic_shared_content::error_reporting::refusal::RefusalError;

    use super::*;

    #[derive(Default)]
    struct Told {
        details: Mutex<Vec<(String, ReportDetails)>>,
        is_off: AtomicBool,
    }

    impl ErrorReports for Told {
        fn report_handled_error(&self, error: &Caught, details: ReportDetails) -> bool {
            let mut told = self.details.lock().unwrap();
            told.push((error.error().message.clone(), details));
            !self.is_off.load(Ordering::Relaxed)
        }

        fn is_shutting_down(&self) -> bool {
            false
        }
    }

    impl Told {
        fn tags(&self) -> Vec<Vec<String>> {
            let told = self.details.lock().unwrap();
            let named = |details: &ReportDetails, name: &str| details.tags.get(name).cloned();
            let of = |(_, details): &(String, ReportDetails)| {
                ["source", "channel", "kind"]
                    .into_iter()
                    .filter_map(|name| named(details, name))
                    .collect()
            };
            told.iter().map(of).collect()
        }
    }

    const TEXT: &str = "no folder C:/work/zebra-marker";

    fn broken() -> Result<(), HandlerFailure> {
        Err(TEXT.into())
    }

    async fn failed(messages: &MessageFailures, name: &'static str) -> Failure {
        let answer = messages.run(name, messages.begin(), ready(broken()));
        answer.await.unwrap_err()
    }

    #[tokio::test]
    async fn a_broken_handler_is_reported_and_the_page_hears_it_in_its_own_words() {
        let told = Arc::<Told>::default();
        let messages = MessageFailures::new(told.clone());
        let failure = failed(&messages, ipc::TASK_MOVE).await;
        assert_eq!((&*failure.name, &*failure.message), ("Error", TEXT));
        assert_eq!(failure.seen, SeenByCore::Reported);
        assert_eq!(told.tags(), [["ipc_handler", "task:move"]]);
        {
            let details = told.details.lock().unwrap();
            let (message, details) = &details[0];
            assert!(!message.contains("zebra"), "{message}");
            assert!(details.tags.contains_key("ran_for"));
            let grouped = details.fingerprint.as_deref().unwrap();
            assert_eq!(grouped, ["{{ default }}", "task:move"]);
        }

        // The same failure once more is no second report. Another message has one of its own.
        failed(&messages, ipc::TASK_MOVE).await;
        failed(&messages, ipc::TASK_UPDATE).await;
        assert_eq!(told.tags().len(), 2);
        let answer = messages
            .run(ipc::TASK_MOVE, messages.begin(), ready(Ok(3)))
            .await;
        assert_eq!(answer, Ok(3));
    }

    #[tokio::test]
    async fn a_refusal_is_no_report_and_the_page_leaves_it_too() {
        let told = Arc::<Told>::default();
        let messages = MessageFailures::new(told.clone());
        let refused: HandlerFailure = RefusalError::new("This task is running.").into();
        let answer = messages.run(
            ipc::TASK_MOVE,
            messages.begin(),
            ready(Err::<(), _>(refused)),
        );
        let failure = answer.await.unwrap_err();
        assert_eq!(failure.name, "RefusalError");
        assert_eq!(failure.seen, SeenByCore::Seen);

        // Nobody says that a report was made when none is sent.
        assert_eq!(told.tags(), Vec::<Vec<String>>::new());
        told.is_off.store(true, Ordering::Relaxed);
        let failure = failed(&messages, ipc::TASK_MOVE).await;
        assert_eq!(failure.seen, SeenByCore::Seen);
        assert_eq!(failure.message, TEXT);
    }

    #[tokio::test]
    async fn a_message_nobody_waits_for_says_so_and_one_of_this_app_is_left_to_the_page() {
        let told = Arc::<Told>::default();
        let messages = MessageFailures::new(told.clone());
        let failure = failed(&messages, ipc::WINDOW_MINIMIZE).await;
        assert_eq!(failure.seen, SeenByCore::Seen);
        assert_eq!(
            told.tags(),
            [["ipc_handler", "window:minimize", "listener"]]
        );
        let failure = failed(&messages, ipc::SESSION_READY_TRANSIENT).await;
        assert_eq!(failure.seen, SeenByCore::No);
        assert_eq!(told.tags().len(), 1);
    }

    #[tokio::test]
    async fn a_failed_start_that_was_reported_is_not_reported_again_as_a_message() {
        let told = Arc::<Told>::default();
        let messages = MessageFailures::new(told.clone());
        for (name, seen) in [
            (ipc::TASK_MOVE, SeenByCore::Reported),
            (ipc::WINDOW_MINIMIZE, SeenByCore::Seen),
            (ipc::SESSION_READY_TRANSIENT, SeenByCore::Seen),
        ] {
            let starts = ChokepointReporter::new("agent_launch", told.clone());
            let error: HandlerFailure = TEXT.into();
            let marked = messages.starts.report(&*error);
            assert!(starts.report(&marked, ChokepointDetails::default()));
            let answer = messages.run(name, messages.begin(), ready(Err::<(), _>(error)));
            let failure = answer.await.unwrap_err();
            assert_eq!((failure.seen, &*failure.message), (seen, TEXT), "{name}");
        }
        assert_eq!(told.tags(), [["agent_launch"]; 3]);
    }

    #[test]
    fn each_message_nobody_waits_for_is_reported_here() {
        for name in LISTENERS {
            assert!(is_reported_here(name), "{name}");
        }
    }
}
