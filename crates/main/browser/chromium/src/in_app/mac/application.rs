//! What Chromium wants of the app's `NSApplication`: it has to say whether it is in the middle of an event.
//!
//! Chromium's own examples give the app a class for that. Here the window library has made the app already, of a class
//! of its own (`TaoApp`). So that class gets the two methods and the protocols they belong to, and its `sendEvent:` is
//! wrapped. No other class changes. This is what the Java binding of the same framework does to Java's class.
//!
//! Its `terminate:` is wrapped too, because the app ends inside that call, and Chromium cannot end in one of its turns.

use std::ffi::{CStr, CString};
use std::mem::transmute;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use objc2::encode::Encode;
use objc2::ffi;
use objc2::runtime::{AnyClass, AnyObject, AnyProtocol, Bool, Imp, Sel};
use objc2::{MainThreadMarker, msg_send, sel};
use objc2_app_kit::NSApplication;

use super::engine;

static IS_IN_EVENT: AtomicBool = AtomicBool::new(false);

/// A method with one object, and nothing to answer.
type Action = unsafe extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject);

/// What `sendEvent:` was before.
static SEND_EVENT: OnceLock<Action> = OnceLock::new();
/// What `terminate:` was before.
static TERMINATE: OnceLock<Action> = OnceLock::new();

/// Chromium asks whether the class conforms to these, by their names.
const PROTOCOLS: [&CStr; 3] = [c"CrAppProtocol", c"CrAppControlProtocol", c"CefAppProtocol"];

extern "C-unwind" fn is_handling(_: *mut AnyObject, _: Sel) -> Bool {
    Bool::new(IS_IN_EVENT.load(Ordering::Relaxed))
}

extern "C-unwind" fn set_handling(_: *mut AnyObject, _: Sel, is_handling: Bool) {
    IS_IN_EVENT.store(is_handling.as_bool(), Ordering::Relaxed);
}

/// Puts the old value back, also when an exception passes through.
struct InEvent(bool);

impl Drop for InEvent {
    fn drop(&mut self) {
        IS_IN_EVENT.store(self.0, Ordering::Relaxed);
    }
}

extern "C-unwind" fn send_event(app: *mut AnyObject, name: Sel, event: *mut AnyObject) {
    let _before = InEvent(IS_IN_EVENT.swap(true, Ordering::Relaxed));
    if let Some(send) = SEND_EVENT.get() {
        // SAFETY: the method this one took the place of, with the arguments the system gave.
        unsafe { send(app, name, event) }
    }
}

/// Cmd+Q, the menu and the Dock all end here. A key that a page had no use for can come back to the menu in a turn.
extern "C-unwind" fn terminate(app: *mut AnyObject, name: Sel, sender: *mut AnyObject) {
    if engine::quit_waits() {
        return;
    }
    if let Some(terminate) = TERMINATE.get() {
        // SAFETY: as in `send_event`.
        unsafe { terminate(app, name, sender) }
    }
}

/// Quit, as the user asked for in the middle of a turn.
pub(super) fn quit() {
    if let Some(main) = MainThreadMarker::new() {
        NSApplication::sharedApplication(main).terminate(None);
    }
}

/// Put a method in the place of the class's own, and keep that one in `before`. Only the first time.
///
/// # Safety
/// The method of this name takes one object and answers nothing.
unsafe fn wrap(
    class: &AnyClass,
    name: Sel,
    own: Action,
    before: &OnceLock<Action>,
) -> Result<(), String> {
    let method = class
        .instance_method(name)
        .ok_or_else(|| format!("the app's class has no {name}"))?;
    let changed = std::ptr::from_ref::<AnyClass>(class).cast_mut();
    // SAFETY: the class is registered and lives as long as the program, and both functions have the arguments the
    // caller vouches for.
    unsafe {
        let own = transmute::<Action, Imp>(own);
        if before
            .set(transmute::<Imp, Action>(method.implementation()))
            .is_ok()
        {
            let types = ffi::method_getTypeEncoding(method);
            // A class with no such method of its own gets one, so that the one of `NSApplication` stays as it is.
            if !ffi::class_addMethod(changed, name, own, types).as_bool() {
                ffi::method_setImplementation(method, own);
            }
        }
    }
    Ok(())
}

/// The protocol of this name, which Chromium brings along or which is made here.
fn protocol(name: &CStr) -> *const AnyProtocol {
    // SAFETY: the name ends with a zero, and a protocol lives as long as the program.
    unsafe {
        let known = ffi::objc_getProtocol(name.as_ptr());
        if !known.is_null() {
            return known;
        }
        let made = ffi::objc_allocateProtocol(name.as_ptr());
        if !made.is_null() {
            ffi::objc_registerProtocol(made);
        }
        made
    }
}

/// Start Chromium, and give the app back what it had. Chromium is made to be an app of its own, with a menu and
/// something that hears when the user quits.
pub(super) fn keeping_the_apps_own<T>(main: MainThreadMarker, start: impl FnOnce() -> T) -> T {
    let app = NSApplication::sharedApplication(main);
    let (delegate, menu) = (app.delegate(), app.mainMenu());
    let started = start();
    app.setDelegate(delegate.as_deref());
    app.setMainMenu(menu.as_deref());
    started
}

/// Teach the app's class. Once, after Chromium is loaded and before it starts.
pub(super) fn prepare(main: MainThreadMarker) -> Result<(), String> {
    let app = NSApplication::sharedApplication(main);
    // By asking the app. While something observes it, the system puts a class of its own in place of this one, and
    // takes it away again later.
    // SAFETY: every object answers this with its class, which lives as long as the program.
    let class: &AnyClass = unsafe { msg_send![&*app, class] };
    let changed = std::ptr::from_ref::<AnyClass>(class).cast_mut();
    let bool_code = Bool::ENCODING;
    let code = |text: String| CString::new(text).map_err(|error| error.to_string());
    let (says, takes) = (
        code(format!("{bool_code}@:"))?,
        code(format!("v@:{bool_code}"))?,
    );

    // SAFETY: the class is registered and lives as long as the program. Each function has the arguments its text
    // names, which are the ones the methods have in Chromium's headers and in AppKit's.
    unsafe {
        type IsHandling = extern "C-unwind" fn(*mut AnyObject, Sel) -> Bool;
        type SetHandling = extern "C-unwind" fn(*mut AnyObject, Sel, Bool);
        let is_handling = transmute::<IsHandling, Imp>(is_handling);
        let set_handling = transmute::<SetHandling, Imp>(set_handling);

        // A class that has them already keeps its own.
        ffi::class_addMethod(
            changed,
            sel!(isHandlingSendEvent),
            is_handling,
            says.as_ptr(),
        );
        ffi::class_addMethod(
            changed,
            sel!(setHandlingSendEvent:),
            set_handling,
            takes.as_ptr(),
        );
        wrap(class, sel!(sendEvent:), send_event, &SEND_EVENT)?;
        wrap(class, sel!(terminate:), terminate, &TERMINATE)?;
        for name in PROTOCOLS {
            ffi::class_addProtocol(changed, protocol(name));
        }
    }
    let is_known =
        |name: &&CStr| AnyProtocol::get(name).is_some_and(|protocol| class.conforms_to(protocol));
    if !PROTOCOLS.iter().all(is_known) {
        return Err("the app's class did not take Chromium's protocols".to_owned());
    }
    Ok(())
}
