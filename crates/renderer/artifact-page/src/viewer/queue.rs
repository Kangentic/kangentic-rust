//! The events the view reads with `next()`.

use kangentic_shared_content::artifacts::viewer_protocol::ViewerEvent;

use super::{Answer, Page, Timer, Viewer, json};

/// How long `next()` waits before it answers with nothing.
const NEXT_POLL_MS: f64 = 20_000.0;
/// How long the view stands still before it has rested.
const VIEW_REST_MS: f64 = 250.0;

fn is_view(event: &ViewerEvent) -> bool {
    matches!(event, ViewerEvent::View { .. })
}

impl<P: Page> Viewer<P> {
    pub(super) fn settle_waiter(&mut self, events: Vec<ViewerEvent>) {
        self.page.stop_timer(Timer::NextPoll);
        if let Some(answer) = self.waiter.take() {
            answer(json(&events));
        }
    }

    fn send_queue(&mut self) {
        if self.waiter.is_some() {
            let events = std::mem::take(&mut self.queue);
            self.settle_waiter(events);
        }
    }

    /// Queues an event. A view replaces the one before it, and waits until the view rests.
    pub(super) fn emit(&mut self, event: ViewerEvent) {
        if is_view(&event) {
            if let Some(previous) = self.queue.iter().position(is_view) {
                self.queue.remove(previous);
            }
            self.queue.push(event);
            self.view_unrested = true;
            self.page.start_timer(Timer::ViewRest, VIEW_REST_MS);
            return;
        }
        self.queue.push(event);
        self.end_rest_wait();
        self.send_queue();
    }

    fn end_rest_wait(&mut self) {
        self.page.stop_timer(Timer::ViewRest);
        self.view_unrested = false;
        self.moving = false;
    }

    pub(super) fn send_rested_view(&mut self) {
        self.end_rest_wait();
        if !self.queue.is_empty() {
            self.send_queue();
        }
    }

    pub(super) fn next(&mut self, answer: Answer) {
        if !self.view_unrested && !self.queue.is_empty() {
            answer(json(&std::mem::take(&mut self.queue)));
            return;
        }
        let (views, ready): (Vec<_>, Vec<_>) = std::mem::take(&mut self.queue)
            .into_iter()
            .partition(is_view);
        self.queue = views;
        if !ready.is_empty() {
            answer(json(&ready));
            return;
        }
        // One call waits at a time.
        self.settle_waiter(Vec::new());
        self.waiter = Some(answer);
        self.page.start_timer(Timer::NextPoll, NEXT_POLL_MS);
    }
}
