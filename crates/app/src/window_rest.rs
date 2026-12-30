//! Asks the browser to hold less memory while a window is minimized. Its page goes on as before: only `TrySuspend` stops
//! scripts, and nothing calls that.

use std::sync::atomic::{AtomicBool, Ordering};

use webview2_com::Microsoft::Web::WebView2::Win32::{
    COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL,
    ICoreWebView2_19, ICoreWebView2Controller,
};
use windows::core::{Interface as _, Result};

use crate::shell::{WebviewWindow, WindowEvent};

/// From now on, for as long as the window is there.
pub fn rest_while_minimized(window: &WebviewWindow) {
    let (own, rests) = (window.clone(), AtomicBool::new(false));
    window.on_window_event(move |event| {
        // Windows tells of both in this way, and of the second one before the window is drawn.
        if !matches!(event, WindowEvent::Resized(_)) {
            return;
        }
        // It fails only for one that is closing.
        let Ok(is_minimized) = own.is_minimized() else {
            return;
        };
        if rests.swap(is_minimized, Ordering::Relaxed) == is_minimized {
            return;
        }
        let told = own.with_webview(move |webview| {
            if let Err(error) = set_rest(&webview.controller(), is_minimized) {
                eprintln!(
                    "kangentic-app: the browser was not told how much memory to hold: {error}"
                );
            }
        });
        if let Err(error) = told {
            eprintln!("kangentic-app: a window has no web view to tell: {error}");
        }
    });
}

/// Call it on the thread of the web view.
pub fn set_rest(controller: &ICoreWebView2Controller, rests: bool) -> Result<()> {
    let level = if rests {
        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW
    } else {
        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL
    };
    // SAFETY: this is the web view's thread, and the controller is alive until this returns.
    unsafe {
        let view = controller.CoreWebView2()?.cast::<ICoreWebView2_19>()?;
        view.SetMemoryUsageTargetLevel(level)
    }
}
