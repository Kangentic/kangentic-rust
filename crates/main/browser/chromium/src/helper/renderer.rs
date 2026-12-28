//! What runs in the page's own process: the app's start scripts, before any script of the page, and the word that
//! the page's elements are there.

use std::cell::RefCell;
use std::collections::HashMap;

use cef::*;

pub(super) const DOM_READY: &str = "dom-ready";

/// Gets a function to call, and leaves nothing behind that a page can see.
const WHEN_READY: &str = "(ready) => document.readyState === 'loading' \
    ? document.addEventListener('DOMContentLoaded', () => ready(), { once: true }) : ready()";

/// Chromium offers a passkey in the list under a field, and a pane has no such list. Electron says no here too. The
/// class is not there yet when the first scripts run. It is once the page has an element, which is still before any
/// script of the page.
const NO_PASSKEY_LIST: &str = "new MutationObserver((_, waiting) => { waiting.disconnect(); \
    if (self.PublicKeyCredential) \
        PublicKeyCredential.isConditionalMediationAvailable = () => Promise.resolve(false); \
    }).observe(document, { childList: true })";

thread_local! {
    /// The start scripts of each browser, by its number.
    static SCRIPTS: RefCell<HashMap<i32, Vec<CefString>>> = RefCell::default();
}

wrap_v8_handler! {
    struct Ready {
        frame: Frame,
    }

    impl V8Handler {
        fn execute(
            &self,
            _name: Option<&CefString>,
            _object: Option<&mut V8Value>,
            _arguments: Option<&[Option<V8Value>]>,
            _retval: Option<&mut Option<V8Value>>,
            _exception: Option<&mut CefString>,
        ) -> i32 {
            let mut message = process_message_create(Some(&DOM_READY.into()));
            self.frame.send_process_message(ProcessId::BROWSER, message.as_mut());
            1
        }
    }
}

wrap_render_process_handler! {
    pub(super) struct Scripts;

    impl RenderProcessHandler {

        fn on_browser_created(&self, browser: Option<&mut Browser>, extra_info: Option<&mut DictionaryValue>) {
            let (Some(browser), Some(info)) = (browser, extra_info) else { return };
            let Some(list) = info.list(Some(&"scripts".into())) else { return };
            let scripts = (0..list.size()).map(|index| CefString::from(&list.string(index))).collect();
            SCRIPTS.with(|all| all.borrow_mut().insert(browser.identifier(), scripts));
        }

        fn on_browser_destroyed(&self, browser: Option<&mut Browser>) {
            if let Some(browser) = browser {
                SCRIPTS.with(|all| all.borrow_mut().remove(&browser.identifier()));
            }
        }

        fn on_context_created(
            &self,
            browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            context: Option<&mut V8Context>,
        ) {
            let (Some(browser), Some(frame), Some(context)) = (browser, frame, context) else { return };
            let scripts = SCRIPTS.with(|all| all.borrow().get(&browser.identifier()).cloned());
            for script in [NO_PASSKEY_LIST.into()].into_iter().chain(scripts.unwrap_or_default()) {
                // One that throws is the app's own mistake, and the page goes on.
                context.eval(Some(&script), None, 1, Some(&mut None), Some(&mut None));
            }
            if frame.is_main() != 0 {
                tell_when_ready(frame, context);
            }
        }
    }
}

fn tell_when_ready(frame: &Frame, context: &V8Context) {
    let mut when_ready = None;
    context.eval(
        Some(&WHEN_READY.into()),
        None,
        1,
        Some(&mut when_ready),
        Some(&mut None),
    );
    // Without a name Chromium's framework never calls it, and says nothing.
    let ready =
        v8_value_create_function(Some(&"ready".into()), Some(&mut Ready::new(frame.clone())));
    if let Some(when_ready) = when_ready {
        when_ready.execute_function(None, Some(&[ready]));
    }
}
