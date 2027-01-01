//! Giving a page back to its user.
//!
//! A pane has one connection to its page, and that goes on for the pane itself when the driver leaves it.
//! So the browser resets nothing by itself, and each thing the driver switched on is switched off here.

use serde_json::json;

use crate::driver::PageDriver;
use crate::session::{Session, SessionState};
use crate::throttle::{FULL_CPU_RATE, cpu_params, network_params, no_frames_params};

impl PageDriver {
    /// Switches off what this connection switched on, and disconnects. What the page said goes with it: its
    /// lines, its requests and its dialogs.
    ///
    /// All of it goes out inside this call. The user's press is the call, and the click after it is what asks
    /// for a passkey.
    pub fn let_go(&self) {
        self.disconnect(|session| session.switch_off(&mut session.lock()));
    }
}

impl Session {
    /// Only what is on, so a page that was only watched gets nothing it could notice.
    fn switch_off(&self, state: &mut SessionState) {
        if !state.request_hold_rules.is_empty() {
            self.release_holds(state);
            self.send("", "Fetch.disable", None);
        }
        if state.network_conditions.is_some() {
            let params = network_params(None);
            self.send("", "Network.emulateNetworkConditions", Some(params));
        }
        if state.cpu_is_slowed() {
            let params = cpu_params(FULL_CPU_RATE);
            self.send("", "Emulation.setCPUThrottlingRate", Some(params));
        }
        if state.frame_auto_attach || state.throttle_in_force() {
            self.let_frames_go(state);
        }
        if state.authenticator.is_some() {
            // One still on its way went out before this, or ends with the connection.
            self.send("", "WebAuthn.disable", None);
        }
        if state.focus_emulated {
            let params = json!({ "enabled": false });
            self.send("", "Emulation.setFocusEmulationEnabled", Some(params));
        }
        if state.device_metrics.is_some() {
            self.send("", "Emulation.clearDeviceMetricsOverride", None);
        }
        // `Page` stays on, because the pane hears of its documents and dialogs through it. `CSS` needs `DOM`.
        for domain in ["CSS", "DOM", "Console", "Network", "Runtime"] {
            self.send("", &format!("{domain}.disable"), None);
        }
    }

    /// What a frame had goes with its session. A frame inside a frame belongs to that one and goes with it.
    fn let_frames_go(&self, state: &mut SessionState) {
        self.send("", "Target.setAutoAttach", Some(no_frames_params()));
        for (frame, parent) in std::mem::take(&mut state.frame_sessions) {
            // One that was announced just now still waits for its setup, and nobody is left to do it.
            self.send(&frame, "Runtime.runIfWaitingForDebugger", Some(json!({})));
            if parent.is_empty() {
                let params = json!({ "sessionId": frame });
                self.send("", "Target.detachFromTarget", Some(params));
            }
        }
    }
}
