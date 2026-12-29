//! The DevTools commands and events of one page, on the window's thread.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{
    CallDevToolsProtocolMethodCompletedHandler, DevToolsProtocolEventReceivedEventHandler,
};
use windows::core::{HSTRING, Interface};

use super::text;
use crate::protocol::command_error;
use crate::waiting::Waiting;
use crate::{CdpEventSender, PaneError, ReplyTo};

type Subscription = Vec<(ICoreWebView2DevToolsProtocolEventReceiver, i64)>;

pub(super) struct ProtocolCalls {
    view: ICoreWebView2,
    /// Shared with the handlers of the commands, which must not hold the page.
    waiting: Rc<Waiting>,
    subscriptions: RefCell<HashMap<u64, Subscription>>,
}

impl ProtocolCalls {
    pub(super) fn new(view: ICoreWebView2) -> Self {
        Self {
            view,
            waiting: Rc::default(),
            subscriptions: RefCell::default(),
        }
    }

    pub(super) fn send(&self, session: &str, method: &str, params: &str, to: ReplyTo<String>) {
        self.send_and_then(session, method, params, to, || {});
    }

    /// `then` runs when the browser has answered, before anyone hears the answer.
    pub(super) fn send_and_then(
        &self,
        session: &str,
        method: &str,
        params: &str,
        to: ReplyTo<String>,
        then: impl FnOnce() + 'static,
    ) {
        let command = self.waiting.add(to);
        let waiting = Rc::clone(&self.waiting);
        let answered =
            CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |code, answer| {
                let answer = match code {
                    Ok(()) => Ok(answer),
                    Err(error) => Err(command_error(&answer, &error.code().message())),
                };
                then();
                waiting.answer(command, answer);
                Ok(())
            }));
        // SAFETY: this is the page's thread, every text outlives the call, and WebView2 keeps its own
        // reference to the handler.
        let sent = unsafe {
            self.view.cast::<ICoreWebView2_11>().and_then(|view| {
                view.CallDevToolsProtocolMethodForSession(
                    &HSTRING::from(session),
                    &HSTRING::from(method),
                    &HSTRING::from(params),
                    &answered,
                )
            })
        };
        if let Err(error) = sent {
            self.waiting.answer(command, Err(error.into()));
        }
    }

    pub(super) fn subscribe(
        &self,
        id: u64,
        methods: &[Arc<str>],
        sender: &CdpEventSender,
    ) -> Result<(), PaneError> {
        // Kept from the start, so a method that fails leaves the ones before it to `unsubscribe`.
        self.subscriptions.borrow_mut().insert(id, Vec::new());
        for method in methods {
            let (sender, name) = (sender.clone(), Arc::clone(method));
            let received =
                DevToolsProtocolEventReceivedEventHandler::create(Box::new(move |_, args| {
                    let Some(args) = args else { return Ok(()) };
                    // SAFETY: the arguments are alive until this returns.
                    let (params, session) = unsafe {
                        let with_session =
                            args.cast::<ICoreWebView2DevToolsProtocolEventReceivedEventArgs2>()?;
                        (
                            text(|value| args.ParameterObjectAsJson(value))?,
                            text(|value| with_session.SessionId(value))?,
                        )
                    };
                    sender.send(
                        Arc::clone(&name),
                        (!session.is_empty()).then_some(session),
                        params,
                    );
                    Ok(())
                }));
            let mut token = 0;
            // SAFETY: this is the page's thread, the arguments outlive the calls, and WebView2 keeps its
            // own reference to the handler.
            let receiver = unsafe {
                let receiver = self
                    .view
                    .GetDevToolsProtocolEventReceiver(&HSTRING::from(&**method))?;
                receiver.add_DevToolsProtocolEventReceived(&received, &mut token)?;
                receiver
            };
            if let Some(subscription) = self.subscriptions.borrow_mut().get_mut(&id) {
                subscription.push((receiver, token));
            }
        }
        Ok(())
    }

    pub(super) fn unsubscribe(&self, id: u64) {
        let subscription = self.subscriptions.borrow_mut().remove(&id);
        end_subscription(subscription.unwrap_or_default());
    }

    /// The page answers nothing it was asked before.
    pub(super) fn fail_waiting(&self, error: &PaneError) {
        self.waiting.fail_all(error);
    }

    /// Nobody asks any more. Whoever still waits gets the error.
    pub(super) fn end(&self, error: &PaneError) {
        self.fail_waiting(error);
        for subscription in self.subscriptions.take().into_values() {
            end_subscription(subscription);
        }
    }
}

fn end_subscription(subscription: Subscription) {
    for (receiver, token) in subscription {
        // A page that is gone answers an error that needs nothing done.
        // SAFETY: this is the page's thread.
        let _ = unsafe { receiver.remove_DevToolsProtocolEventReceived(token) };
    }
}
