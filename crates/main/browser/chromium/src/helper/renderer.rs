//! What runs in the page's own process: the app's start scripts, before any script of the page, and the word that
//! the page's elements are there.

use std::cell::RefCell;
use std::collections::HashMap;

use cef::*;

use super::{own, owned};
use crate::own_page::origin_of;

pub(super) const DOM_READY: &str = "dom-ready";
/// With how far the wheel turned, in turns times the scale of the screen. Above 0 is in.
pub(super) const WHEEL_ZOOMED: &str = "wheel-zoomed";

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

/// Chromium goes back or forward by itself when a page leaves the release of a side button unhandled. The app takes that
/// step too, so the person would land two pages away. Electron's Chromium stays. It is in each
/// frame, because a frame of another site hears its own mouse. A page that cancels `pointerdown` gets no `mouseup`, so `pointerup`
/// is marked too. The page still gets every event.
const STAYS_ON_SIDE_BUTTONS: &str = "for (const name of ['pointerup', 'mouseup']) addEventListener(name, (event) => { \
    if (event.isTrusted && (event.button === 3 || event.button === 4)) event.preventDefault(); \
    }, true)";

/// Gets a function to call. Chromium tells nobody here that somebody zooms with the wheel. It divides the turn by the scale the
/// page is drawn at, so this multiplies it again, and `page::zooms` counts. The page comes first, so one that takes the
/// wheel for itself, as a map does, is left alone. `later` and `scale` are kept from before the page's scripts, which
/// can replace both.
const WHEN_WHEEL_ZOOMS: &str = "(zooms) => { const later = setTimeout; \
    const scale = Object.getOwnPropertyDescriptor(window, 'devicePixelRatio').get.bind(window); \
    addEventListener('wheel', (event) => { \
        if (!event.isTrusted || !event.ctrlKey) return; \
        const turned = event.wheelDeltaY * scale() / 120; \
        later(() => { if (!event.defaultPrevented) zooms(turned); }, 0); \
    }, { capture: true, passive: true }); }";

thread_local! {
    /// The start scripts of each browser, by its number.
    static SCRIPTS: RefCell<HashMap<i32, Vec<CefString>>> = RefCell::default();
    /// The bridge of the app's own page, by its browser.
    static BRIDGES: RefCell<HashMap<i32, Bridge>> = RefCell::default();
}

struct Bridge {
    script: CefString,
    origin: String,
    /// The function that hears the app, while the page is there.
    hears: Option<(V8Context, V8Value)>,
}

fn bridge<T>(browser: &Browser, work: impl FnOnce(&mut Bridge) -> T) -> Option<T> {
    BRIDGES.with(|all| all.borrow_mut().get_mut(&browser.identifier()).map(work))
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

wrap_v8_handler! {
    struct WheelZooms {
        frame: Frame,
    }

    impl V8Handler {
        fn execute(
            &self,
            _name: Option<&CefString>,
            _object: Option<&mut V8Value>,
            arguments: Option<&[Option<V8Value>]>,
            _retval: Option<&mut Option<V8Value>>,
            _exception: Option<&mut CefString>,
        ) -> i32 {
            let turned = arguments.and_then(|all| all.first()?.as_ref());
            let mut message = process_message_create(Some(&WHEEL_ZOOMED.into()));
            let list = message.as_ref().and_then(|message| message.argument_list());
            if let (Some(turned), Some(list)) = (turned, list) {
                list.set_double(0, turned.double_value());
                self.frame.send_process_message(ProcessId::BROWSER, message.as_mut());
            }
            1
        }
    }
}

wrap_v8_handler! {
    struct Call {
        frame: Frame,
    }

    impl V8Handler {
        fn execute(
            &self,
            _name: Option<&CefString>,
            _object: Option<&mut V8Value>,
            arguments: Option<&[Option<V8Value>]>,
            _retval: Option<&mut Option<V8Value>>,
            _exception: Option<&mut CefString>,
        ) -> i32 {
            let text = arguments.and_then(|all| all.first()?.as_ref());
            let mut message = process_message_create(Some(&own::CALLED.into()));
            let list = message.as_ref().and_then(|message| message.argument_list());
            if let (Some(text), Some(list)) = (text, list) {
                list.set_string(0, Some(&CefString::from(&text.string_value())));
                self.frame.send_process_message(ProcessId::BROWSER, message.as_mut());
            }
            1
        }
    }
}

wrap_render_process_handler! {
    pub(super) struct Scripts;

    impl RenderProcessHandler {

        fn on_browser_created(&self, browser: Option<&mut Browser>, extra_info: Option<&mut DictionaryValue>) {
            let (Some(browser), Some(info)) = (browser, extra_info) else { return };
            let script = CefString::from(&info.string(Some(&"bridge".into())));
            if !script.to_string().is_empty() {
                let origin = owned(&info.string(Some(&"origin".into())));
                let bridge = Bridge { script, origin, hears: None };
                BRIDGES.with(|all| all.borrow_mut().insert(browser.identifier(), bridge));
            }
            let Some(list) = info.list(Some(&"scripts".into())) else { return };
            let scripts = (0..list.size()).map(|index| CefString::from(&list.string(index))).collect();
            SCRIPTS.with(|all| all.borrow_mut().insert(browser.identifier(), scripts));
        }

        fn on_browser_destroyed(&self, browser: Option<&mut Browser>) {
            if let Some(browser) = browser {
                SCRIPTS.with(|all| all.borrow_mut().remove(&browser.identifier()));
                BRIDGES.with(|all| all.borrow_mut().remove(&browser.identifier()));
            }
        }

        fn on_context_created(
            &self,
            browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            context: Option<&mut V8Context>,
        ) {
            let (Some(browser), Some(frame), Some(context)) = (browser, frame, context) else { return };
            // A script of DevTools can have a world of its own in the page, as the app's for the side buttons has. That world hears
            // the same page, so each of these would run, and tell the app, once more for it.
            if frame.v8_context().is_none_or(|own| own.is_same(Some(&mut *context)) == 0) {
                return;
            }
            let is_main = frame.is_main() != 0;
            // The app's scripts hold what a call of the app needs, so a frame in its page or another address gets none.
            let home = bridge(browser, |bridge| bridge.origin.clone());
            // On macOS the wheel only scrolls with Ctrl too.
            if home.is_none() && !cfg!(target_os = "macos") {
                hand(context, WHEN_WHEEL_ZOOMS, "zooms", &mut WheelZooms::new(frame.clone()));
            }
            let gets_scripts = match home {
                None => true,
                Some(origin) => is_main && origin_of(&address_of(context)) == origin,
            };
            if gets_scripts && is_main {
                build_bridge(browser, frame, context);
            }
            let scripts = SCRIPTS.with(|all| all.borrow().get(&browser.identifier()).cloned());
            let scripts = scripts.filter(|_| gets_scripts).unwrap_or_default();
            let ours = [NO_PASSKEY_LIST, STAYS_ON_SIDE_BUTTONS].into_iter().map(CefString::from);
            for script in ours.chain(scripts) {
                // One that throws is the app's own mistake, and the page goes on.
                context.eval(Some(&script), None, 1, Some(&mut None), Some(&mut None));
            }
            if is_main {
                hand(context, WHEN_READY, "ready", &mut Ready::new(frame.clone()));
            }
        }

        fn on_context_released(
            &self,
            browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            context: Option<&mut V8Context>,
        ) {
            if let Some(browser) = browser {
                let hears = bridge(browser, |bridge| {
                    bridge.hears.take_if(|(of, _)| of.is_same(context) != 0)
                });
                drop(hears);
            }
        }

        fn on_process_message_received(
            &self,
            browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            _source_process: ProcessId,
            message: Option<&mut ProcessMessage>,
        ) -> i32 {
            let (Some(browser), Some(message)) = (browser, message) else { return 0 };
            if owned(&message.name()) != own::SAID {
                return 0;
            }
            if let Some(list) = message.argument_list() {
                hear(browser, &list);
            }
            1
        }
    }
}

fn address_of(context: &V8Context) -> String {
    let mut address = None;
    context.eval(
        Some(&"location.href".into()),
        None,
        1,
        Some(&mut address),
        Some(&mut None),
    );
    address.map_or_else(String::new, |address| owned(&address.string_value()))
}

/// Nothing for a page that is not the app's own.
fn build_bridge(browser: &Browser, frame: &Frame, context: &V8Context) {
    let Some(script) = bridge(browser, |bridge| bridge.script.clone()) else {
        return;
    };
    let mut build = None;
    context.eval(Some(&script), None, 1, Some(&mut build), Some(&mut None));
    let call = v8_value_create_function(Some(&"call".into()), Some(&mut Call::new(frame.clone())));
    let hears = build.and_then(|build| build.execute_function(None, Some(&[call])));
    let hears = hears.map(|hears| (context.clone(), hears));
    bridge(browser, |bridge| bridge.hears = hears);
}

fn hear(browser: &Browser, list: &ListValue) {
    // Taken out of the bridge first, because the page can call the app while it hears.
    let Some((mut context, hears)) = bridge(browser, |bridge| bridge.hears.clone()).flatten()
    else {
        return;
    };
    if context.enter() == 0 {
        return;
    }
    let value = match list.binary(3) {
        Some(bytes) => {
            v8_value_create_array_buffer_with_copy(bytes.raw_data().cast_mut().cast(), bytes.size())
        }
        None => v8_value_create_string(Some(&CefString::from(&list.string(3)))),
    };
    let [kind, number, index] = [0, 1, 2].map(|at| v8_value_create_int(list.int(at)));
    let arguments = [kind, number, index, value];
    hears.execute_function_with_context(Some(&mut context), None, Some(&arguments));
    context.exit();
}

/// Runs a script that gives a function, and calls that one with a function of ours.
fn hand(context: &V8Context, script: &str, name: &str, ours: &mut V8Handler) {
    let mut takes = None;
    context.eval(
        Some(&script.into()),
        None,
        1,
        Some(&mut takes),
        Some(&mut None),
    );
    // Without a name Chromium's framework never calls it, and says nothing.
    let ours = v8_value_create_function(Some(&name.into()), Some(ours));
    if let Some(takes) = takes {
        takes.execute_function(None, Some(&[ours]));
    }
}
