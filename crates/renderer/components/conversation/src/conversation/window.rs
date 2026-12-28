//! What a conversation asks of the window it is in.

use std::rc::Rc;

use dioxus::prelude::*;
use futures_util::FutureExt;
use futures_util::future::LocalBoxFuture;
use kangentic_core_link::Request;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::{
    TaskReportRouteColumn, TranscriptGetRequest, TranscriptLocateRequest, TranscriptLocateResponse,
    TranscriptPageRequest, TranscriptPageResponse, TranscriptTimelineRequest,
    TranscriptTimelineResponse, TranscriptsGetResult,
};
use kangentic_ui_common::outside::{Outside, use_outside};
use kangentic_ui_common::tab_focus::PageTimers;
use kangentic_ui_hooks::datetime::LocalTime;
use kangentic_ui_kit::{Core, use_core};
use kangentic_ui_stores_board::screen::{Screens, ask};
use kangentic_ui_stores_board::window::Answer;
use kangentic_ui_utils_board::page::Spawn;
use kangentic_ui_utils_text::page::{TimerId, Timers};

use crate::messages::{
    GetTaskRoute, GetTranscript, GetTranscriptPage, GetTranscriptTimeline, LocateTranscriptTurn,
};

/// The core, the timers and the clipboard. Each call asks, not the first poll of its answer.
pub trait ConversationWindow: Spawn + Timers {
    fn transcript(&self, input: TranscriptGetRequest) -> Answer<TranscriptsGetResult>;
    fn transcript_page(&self, input: TranscriptPageRequest) -> Answer<TranscriptPageResponse>;
    fn locate_turn(&self, input: TranscriptLocateRequest) -> Answer<TranscriptLocateResponse>;
    fn timeline(&self, input: TranscriptTimelineRequest) -> Answer<TranscriptTimelineResponse>;
    fn task_route(&self, project_id: String, task_id: String)
    -> Answer<Vec<TaskReportRouteColumn>>;
    /// Puts a text in the clipboard. `false` when the browser refused.
    fn copy_text(&self, text: String) -> LocalBoxFuture<'static, bool>;
    /// `reportRendererFailure`
    fn report_failure(&self, area: &'static str, operation: &'static str, error: &CaughtError);

    fn local_time(&self) -> LocalTime {
        LocalTime::now()
    }
}

/// The window of the app.
struct PageWindow {
    core: Core,
    screens: Screens,
    outside: Rc<dyn Outside>,
    timers: PageTimers,
}

/// The window of the component that calls it.
#[must_use]
pub fn use_conversation_window() -> Rc<dyn ConversationWindow> {
    let (core, outside) = (use_core(), use_outside());
    use_hook(|| {
        Rc::new(PageWindow {
            core,
            screens: Screens::here(),
            outside,
            timers: PageTimers::default(),
        })
    })
}

impl PageWindow {
    fn ask<Message: Request>(&self, message: Message) -> Answer<Message::Answer> {
        ask(&self.core, |work| self.spawn(work), message).boxed_local()
    }
}

impl Spawn for PageWindow {
    fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
        self.screens.spawn(work);
    }
}

impl Timers for PageWindow {
    fn now(&self) -> f64 {
        self.timers.now()
    }

    fn set_timeout(&self, delay_ms: f64, run: Box<dyn FnOnce()>) -> TimerId {
        let screens = self.screens.clone();
        let run = move || {
            let _screens = screens.enter();
            run();
        };
        self.timers.set_timeout(delay_ms, Box::new(run))
    }

    fn clear_timeout(&self, timer: TimerId) {
        self.timers.clear_timeout(timer);
    }
}

impl ConversationWindow for PageWindow {
    fn transcript(&self, input: TranscriptGetRequest) -> Answer<TranscriptsGetResult> {
        self.ask(GetTranscript { input })
    }

    fn transcript_page(&self, input: TranscriptPageRequest) -> Answer<TranscriptPageResponse> {
        self.ask(GetTranscriptPage { input })
    }

    fn locate_turn(&self, input: TranscriptLocateRequest) -> Answer<TranscriptLocateResponse> {
        self.ask(LocateTranscriptTurn { input })
    }

    fn timeline(&self, input: TranscriptTimelineRequest) -> Answer<TranscriptTimelineResponse> {
        self.ask(GetTranscriptTimeline { input })
    }

    fn task_route(
        &self,
        project_id: String,
        task_id: String,
    ) -> Answer<Vec<TaskReportRouteColumn>> {
        self.ask(GetTaskRoute {
            project_id,
            task_id,
        })
    }

    fn copy_text(&self, text: String) -> LocalBoxFuture<'static, bool> {
        crate::page::copy_text(&text).boxed_local()
    }

    fn report_failure(&self, area: &'static str, operation: &'static str, error: &CaughtError) {
        self.outside.report_renderer_failure(area, operation, error);
    }
}
