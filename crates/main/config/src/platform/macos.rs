//! The macOS calls: an `NSProcessInfo` activity, and the power assertion Chromium makes for Electron.

use objc2::msg_send;
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::NSObject;
use objc2_core_foundation::CFString;
use objc2_foundation::{NSProcessInfo, NSString};
use objc2_io_kit::{
    IOPMAssertionCreateWithName, IOPMAssertionID, IOPMAssertionRelease, kIOPMAssertionLevelOn,
    kIOReturnSuccess,
};

use super::NativeCallError;
use super::app_nap::{ACTIVITY_OPTIONS, ACTIVITY_REASON, AppNapCalls, AppNapToken};
use super::stay_awake::STAY_AWAKE_REASON;

pub(super) struct ProcessActivities;

struct Token(Retained<NSObject>);

// SAFETY: the token is only kept and handed back to `endActivity:`. Apple documents `NSProcessInfo` as safe to
// use from any thread, and reference counts are atomic.
unsafe impl Send for Token {}

impl AppNapCalls for ProcessActivities {
    fn begin(&self) -> Result<Box<dyn AppNapToken>, NativeCallError> {
        autoreleasepool(|_| {
            let info = NSProcessInfo::processInfo();
            let reason = NSString::from_str(ACTIVITY_REASON);
            // SAFETY: the method takes an `NSActivityOptions`, which is a `uint64_t`, and an `NSString`, and
            // returns an object or nil. The library's own binding would panic on nil.
            let token: Option<Retained<NSObject>> = unsafe {
                msg_send![&*info, beginActivityWithOptions: ACTIVITY_OPTIONS, reason: &*reason]
            };
            let token = token.ok_or(NativeCallError(
                "beginActivityWithOptions:reason: returned null",
            ))?;
            Ok(Box::new(Token(token)) as Box<dyn AppNapToken>)
        })
    }
}

impl AppNapToken for Token {
    fn end(self: Box<Self>) -> Result<(), NativeCallError> {
        autoreleasepool(|_| {
            let info = NSProcessInfo::processInfo();
            // SAFETY: the token came from `beginActivityWithOptions:reason:`, and is given back once.
            let () = unsafe { msg_send![&*info, endActivity: &*self.0] };
        });
        Ok(())
    }
}

/// `kIOPMAssertionTypeNoIdleSleep` keeps the computer on and lets the screen go off. None when it is refused.
///
/// It waits for another process, so call it where blocking is fine.
pub(super) fn prevent_idle_sleep() -> Option<IOPMAssertionID> {
    let kind = CFString::from_static_str("NoIdleSleepAssertion");
    let name = CFString::from_static_str(STAY_AWAKE_REASON);
    let mut assertion: IOPMAssertionID = 0;
    // SAFETY: both strings outlive the call, and `assertion` receives the id.
    let result = unsafe {
        IOPMAssertionCreateWithName(
            Some(&kind),
            kIOPMAssertionLevelOn,
            Some(&name),
            &raw mut assertion,
        )
    };
    if result != kIOReturnSuccess {
        tracing::warn!("[STAY-AWAKE] IOPMAssertionCreateWithName: {result}");
        return None;
    }
    Some(assertion)
}

pub(super) fn allow_idle_sleep(assertion: IOPMAssertionID) {
    let result = IOPMAssertionRelease(assertion);
    if result != kIOReturnSuccess {
        tracing::warn!("[STAY-AWAKE] IOPMAssertionRelease: {result}");
    }
}
