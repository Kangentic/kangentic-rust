//! The page of one of the app's own windows, as a [`Pane`] for the tools for developers.
//!
//! The page is the app's. It was there before this and stays after it, so everything that would close, hide or move a
//! pane does nothing here, and neither does what would load another page over the app.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::mem::ManuallyDrop;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use serde_json::Value;
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{
    ContentLoadingEventHandler, NavigationCompletedEventHandler, NavigationStartingEventHandler,
    ProcessFailedEventHandler,
};

use super::events::flag;
use super::pane::{as_parameters, lock};
use super::protocol_calls::ProtocolCalls;
use super::{next_id, text};
use crate::{
    Answer, CdpEvents, Pane, PaneClient, PaneError, PaneEvent, PaneState, Place, Rect, Reply,
    cdp_events, reply,
};

/// Work with the page, on the thread that has it.
pub type PageWork = Box<dyn FnOnce(&ICoreWebView2) + Send>;

/// Runs work with the page of the app's window, one piece after another. It drops the work once the window is gone.
pub type WithPage = Arc<dyn Fn(PageWork) + Send + Sync>;

struct Live {
    view: ICoreWebView2,
    client: Arc<dyn PaneClient>,
    state: Arc<Mutex<PaneState>>,
    calls: ProtocolCalls,
    /// The navigation that is loading, by WebView2's id.
    loading: Cell<Option<u64>>,
    listening: Cell<Listening>,
}

/// What WebView2 knows each handler by.
#[derive(Clone, Copy, Default)]
struct Listening {
    starting: i64,
    content: i64,
    completed: i64,
    failed: i64,
}

thread_local! {
    /// Never dropped, as in `windows.rs`. A handler holds the number of its page and never the page.
    static OWN: ManuallyDrop<RefCell<HashMap<u64, Rc<Live>>>> = ManuallyDrop::new(RefCell::default());
}

fn live(id: u64) -> Option<Rc<Live>> {
    OWN.with(|own| own.borrow().get(&id).cloned())
}

impl Live {
    fn tell(&self, event: PaneEvent) {
        lock(&self.state).apply(&event);
        self.client.event(event);
    }

    fn address(&self) -> windows::core::Result<String> {
        // SAFETY: this is the page's thread, and `text` gives a place for the answer.
        text(|value| unsafe { self.view.Source(value) })
    }
}

/// Says when another document takes the page over, which a picture that is being taken has to know.
fn listen(id: u64, page: &Live) -> windows::core::Result<()> {
    let mut to = Listening::default();
    let starting = NavigationStartingEventHandler::create(Box::new(move |_, args| {
        let (Some(page), Some(args)) = (live(id), args) else {
            return Ok(());
        };
        let mut number = 0;
        // SAFETY: the arguments are alive until this returns, and `number` outlives the call.
        let url = unsafe {
            args.NavigationId(&mut number)?;
            text(|value| args.Uri(value))?
        };
        page.loading.set(Some(number));
        page.tell(PaneEvent::NavigationStarted { url });
        Ok(())
    }));
    let content = ContentLoadingEventHandler::create(Box::new(move |_, args| {
        let (Some(page), Some(args)) = (live(id), args) else {
            return Ok(());
        };
        // SAFETY: the arguments are alive until this returns.
        let is_error_page = flag(|value| unsafe { args.IsErrorPage(value) })?;
        let url = page.address()?;
        page.tell(PaneEvent::NavigationCommitted { url, is_error_page });
        Ok(())
    }));
    let completed = NavigationCompletedEventHandler::create(Box::new(move |_, args| {
        let (Some(page), Some(args)) = (live(id), args) else {
            return Ok(());
        };
        let mut number = 0;
        // SAFETY: the arguments are alive until this returns, and `number` outlives the call.
        unsafe { args.NavigationId(&mut number) }?;
        if page.loading.get() == Some(number) {
            page.loading.set(None);
        }
        let url = page.address()?;
        page.tell(PaneEvent::NavigationFinished {
            url,
            // Nobody loads anything through here, so nobody asks how it went.
            error: None,
            still_loading: page.loading.get().is_some(),
        });
        Ok(())
    }));
    let failed = ProcessFailedEventHandler::create(Box::new(move |_, args| {
        let (Some(page), Some(args)) = (live(id), args) else {
            return Ok(());
        };
        let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND::default();
        // SAFETY: the arguments are alive until this returns, and `kind` outlives the call.
        unsafe { args.ProcessFailedKind(&mut kind) }?;
        match kind {
            COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED => {
                page.calls.fail_waiting(&PaneError::BrowserCrashed);
            }
            COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED => {
                page.loading.set(None);
                page.calls.fail_waiting(&PaneError::PageCrashed);
            }
            _ => {}
        }
        Ok(())
    }));
    // SAFETY: this is the page's thread, the places outlive the calls, and WebView2 keeps its own reference to each
    // handler. The handlers run on this thread too.
    let added = unsafe {
        let view = &page.view;
        view.add_NavigationStarting(&starting, &mut to.starting)
            .and_then(|()| view.add_ContentLoading(&content, &mut to.content))
            .and_then(|()| view.add_NavigationCompleted(&completed, &mut to.completed))
            .and_then(|()| view.add_ProcessFailed(&failed, &mut to.failed))
    };
    // Also when one was refused, so that the ones before it are taken away.
    page.listening.set(to);
    added
}

fn take_over(
    view: &ICoreWebView2,
    client: Arc<dyn PaneClient>,
    with_page: WithPage,
) -> Result<Arc<dyn Pane>, PaneError> {
    let id = next_id();
    let state = Arc::new(Mutex::new(PaneState::default()));
    let page = Rc::new(Live {
        view: view.clone(),
        client,
        state: Arc::clone(&state),
        calls: ProtocolCalls::new(view.clone()),
        loading: Cell::default(),
        listening: Cell::default(),
    });
    lock(&state).url = page.address()?;
    OWN.with(|own| own.borrow_mut().insert(id, Rc::clone(&page)));
    // From here on the handle lets go of it, also when this fails.
    let pane = Arc::new(OwnPage {
        id,
        with_page,
        state,
    });
    listen(id, &page)?;
    Ok(pane)
}

/// The page of the app's own window as a pane. Dropping the pane lets go of the page and leaves it as it is.
#[must_use]
pub fn own_page(with_page: &WithPage, client: Arc<dyn PaneClient>) -> Reply<Arc<dyn Pane>> {
    let (to, answer) = reply();
    let again = Arc::clone(with_page);
    with_page(Box::new(move |view| {
        to.send(take_over(view, client, again))
    }));
    answer
}

struct OwnPage {
    id: u64,
    with_page: WithPage,
    state: Arc<Mutex<PaneState>>,
}

impl OwnPage {
    /// Posts work with the page. Dropped with the window, it answers that the pane is closed.
    fn with<T: Send + 'static>(
        &self,
        work: impl FnOnce(&Live) -> Result<T, PaneError> + Send + 'static,
    ) -> Reply<T> {
        let (to, answer) = reply();
        let id = self.id;
        (self.with_page)(Box::new(move |_| {
            to.send(
                live(id)
                    .ok_or(PaneError::Closed)
                    .and_then(|page| work(&page)),
            );
        }));
        answer
    }
}

impl Drop for OwnPage {
    fn drop(&mut self) {
        let id = self.id;
        (self.with_page)(Box::new(move |_| {
            let Some(page) = OWN.with(|own| own.borrow_mut().remove(&id)) else {
                return;
            };
            page.calls.end(&PaneError::Closed);
            let to = page.listening.get();
            // SAFETY: this is the page's thread.
            unsafe {
                // A handler that was never added answers an error that needs nothing done.
                let _ = page.view.remove_NavigationStarting(to.starting);
                let _ = page.view.remove_ContentLoading(to.content);
                let _ = page.view.remove_NavigationCompleted(to.completed);
                let _ = page.view.remove_ProcessFailed(to.failed);
            }
        }));
    }
}

/// What a pane can be told and the app's own page is not.
fn left_alone() -> Reply<()> {
    Reply::ready(Ok(()))
}

impl Pane for OwnPage {
    fn state(&self) -> PaneState {
        lock(&self.state).clone()
    }

    fn send(&self, session: Option<&str>, method: &str, params: Value) -> Answer {
        let (to, answer) = reply();
        let id = self.id;
        let session = session.unwrap_or_default().to_owned();
        let (method, params) = (method.to_owned(), as_parameters(&params));
        (self.with_page)(Box::new(move |_| match live(id) {
            Some(page) => page.calls.send(&session, &method, &params, to),
            None => to.send(Err(PaneError::Closed)),
        }));
        Answer::from_text(answer)
    }

    fn events(&self, methods: &[&str]) -> Reply<CdpEvents> {
        let methods: Vec<Arc<str>> = methods.iter().map(|method| Arc::from(*method)).collect();
        let (id, subscription, with_page) = (self.id, next_id(), Arc::clone(&self.with_page));
        let (sender, events) = cdp_events(move || {
            with_page(Box::new(move |_| {
                if let Some(page) = live(id) {
                    page.calls.unsubscribe(subscription);
                }
            }));
        });
        self.with(move |page| {
            page.calls.subscribe(subscription, &methods, &sender)?;
            Ok(events)
        })
    }

    fn place(&self, _: Rect) -> Reply<()> {
        left_alone()
    }

    fn cut(&self, _: Vec<Rect>) -> Reply<()> {
        left_alone()
    }

    fn show(&self) -> Reply<()> {
        left_alone()
    }

    fn hide(&self) -> Reply<()> {
        left_alone()
    }

    fn raise(&self) -> Reply<()> {
        left_alone()
    }

    fn focus(&self) -> Reply<()> {
        left_alone()
    }

    fn move_to(&self, _: Place) -> Reply<()> {
        left_alone()
    }

    fn window_moved(&self) -> Reply<()> {
        left_alone()
    }

    fn close(&self) -> Reply<()> {
        left_alone()
    }

    fn navigate(&self, _: &str) -> Reply<()> {
        left_alone()
    }

    fn reload(&self) -> Reply<()> {
        left_alone()
    }

    fn stop(&self) -> Reply<()> {
        left_alone()
    }

    fn go_back(&self) -> Reply<()> {
        left_alone()
    }

    fn go_forward(&self) -> Reply<()> {
        left_alone()
    }

    fn set_zoom(&self, _: f64) -> Reply<()> {
        left_alone()
    }

    fn set_muted(&self, _: bool) -> Reply<()> {
        left_alone()
    }

    fn set_user_agent(&self, _: &str) -> Reply<()> {
        left_alone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::WindowHandle;

    #[tokio::test]
    async fn nothing_that_ends_or_moves_a_pane_reaches_the_apps_own_page() {
        let asked = Arc::new(Mutex::new(0));
        let count = Arc::clone(&asked);
        let page = OwnPage {
            id: next_id(),
            with_page: Arc::new(move |_| *count.lock().unwrap() += 1),
            state: Arc::default(),
        };
        let nowhere = Rect::new(0, 0, 0, 0);
        let place = Place {
            window: WindowHandle(0),
            bounds: nowhere,
            is_shown: false,
        };
        let told = [
            page.place(nowhere),
            page.cut(vec![nowhere]),
            page.show(),
            page.hide(),
            page.raise(),
            page.focus(),
            page.move_to(place),
            page.window_moved(),
            page.close(),
            page.navigate("about:blank"),
            page.reload(),
            page.stop(),
            page.go_back(),
            page.go_forward(),
            page.set_zoom(2.0),
            page.set_muted(true),
            page.set_user_agent("other"),
        ];
        for told in told {
            assert_eq!(told.await, Ok(()));
        }
        assert_eq!(*asked.lock().unwrap(), 0);
        // The window is gone, which drops the work.
        assert_eq!(
            page.send(None, "Page.enable", Value::Null).await,
            Err(PaneError::Closed)
        );
        assert_eq!(*asked.lock().unwrap(), 1);
    }
}
