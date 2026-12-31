//! `WKWebView`. Nobody has run this on a Mac.

use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{MainThreadMarker, sel};
use objc2_app_kit::{
    NSApplication, NSBitmapImageFileType, NSBitmapImageRep, NSFontManager, NSImage,
    NSImageCompressionFactor, NSPasteboard, NSPasteboardNameDrag, NSPasteboardTypeFileURL,
};
use objc2_foundation::{NSDictionary, NSError, NSNumber, NSPoint, NSRect, NSSize, NSURL};
use objc2_web_kit::{WKSnapshotConfiguration, WKWebView};
use tokio::sync::oneshot;

use super::JPEG_QUALITY;
use crate::window::shell::WebviewWindow;
use crate::window_messages::Place;

type Error = Box<dyn std::error::Error + Send + Sync>;

/// `webContents.paste()`. A script of the page may not paste, and the program around it may. What has the keyboard hears
/// it, as from Edit > Paste.
pub fn paste(page: &WebviewWindow) -> tauri::Result<()> {
    page.run_on_main_thread(|| {
        if let Some(main) = MainThreadMarker::new() {
            // SAFETY: `paste:` takes one sender, which may be none.
            unsafe {
                NSApplication::sharedApplication(main).sendAction_to_from(sel!(paste:), None, None)
            };
        }
    })
}

/// The family of every font of this computer.
pub async fn font_families(window: &WebviewWindow) -> Result<Vec<String>, Error> {
    let (tell, told) = oneshot::channel();
    window.run_on_main_thread(move || {
        if let Some(main) = MainThreadMarker::new() {
            let families = NSFontManager::sharedFontManager(main).availableFontFamilies();
            // Nobody waits any more when the window is gone.
            let _ = tell.send(families.iter().map(|family| family.to_string()).collect());
        }
    })?;
    Ok(told.await?)
}

/// The files of the last drag. The system keeps them after the drop.
pub fn dropped_files() -> Vec<PathBuf> {
    // SAFETY: both are names that AppKit has for as long as the program runs.
    let (drag, file) = unsafe { (NSPasteboardNameDrag, NSPasteboardTypeFileURL) };
    let items = NSPasteboard::pasteboardWithName(drag).pasteboardItems();
    let files = items.iter().flatten();
    files
        .filter_map(|item| {
            let address = item.stringForType(file)?;
            NSURL::URLWithString(&address)?.path()
        })
        .map(|path| PathBuf::from(path.to_string()))
        .collect()
}

/// The part of the page as a JPEG in base64, as sharp as it is on the screen.
pub async fn capture(window: &WebviewWindow, place: Place) -> Result<Option<String>, Error> {
    let (tell, told) = oneshot::channel();
    window.with_webview(move |webview| {
        let Some(main) = MainThreadMarker::new() else {
            return;
        };
        // SAFETY: Tauri gives the `WKWebView` of this window, which is alive while this runs on its thread.
        let view = unsafe { &*webview.inner().cast::<WKWebView>() };
        // SAFETY: this is the main thread, and the place is a plain rectangle.
        let asked = unsafe {
            let asked = WKSnapshotConfiguration::new(main);
            asked.setRect(NSRect::new(
                NSPoint::new(place.x, place.y),
                NSSize::new(place.width, place.height),
            ));
            asked
        };
        let tell = Mutex::new(Some(tell));
        let drawn = RcBlock::new(move |picture: *mut NSImage, error: *mut NSError| {
            // SAFETY: WebKit gives one of the two, and the other is null. Both live until this returns.
            let (picture, error) = unsafe { (picture.as_ref(), error.as_ref()) };
            let jpeg = picture.and_then(jpeg_of).ok_or_else(|| {
                error.map_or_else(
                    || "the page gave no picture".to_owned(),
                    |error| error.localizedDescription().to_string(),
                )
            });
            if let Some(tell) = tell.lock().unwrap_or_else(PoisonError::into_inner).take() {
                // Fails only when nobody waits any more.
                let _ = tell.send(jpeg);
            }
        });
        // SAFETY: WebKit keeps its own reference to the block, and calls it on this thread.
        unsafe { view.takeSnapshotWithConfiguration_completionHandler(Some(&asked), &drawn) };
    })?;
    Ok(Some(STANDARD.encode(told.await??)))
}

fn jpeg_of(picture: &NSImage) -> Option<Vec<u8>> {
    let pixels: Retained<NSBitmapImageRep> =
        NSBitmapImageRep::imageRepWithData(&*picture.TIFFRepresentation()?)?;
    let quality = NSNumber::new_f64(f64::from(JPEG_QUALITY) / 100.0);
    let quality: &AnyObject = &quality;
    // SAFETY: the name is one that AppKit has for as long as the program runs, and its value is a number from 0 to 1.
    let jpeg = unsafe {
        let properties = NSDictionary::from_slices(&[NSImageCompressionFactor], &[quality]);
        pixels.representationUsingType_properties(NSBitmapImageFileType::JPEG, &properties)
    };
    Some(jpeg?.to_vec())
}
