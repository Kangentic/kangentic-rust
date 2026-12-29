//! What WebView2 reports about a page, turned into [`PaneEvent`]s and into questions for the app.
//!
//! A handler holds the pane's id and never the pane, because the page holds the handler.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::*;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, VIRTUAL_KEY, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
};
use windows::core::{BOOL, HSTRING, Interface, Result};

use super::browser::forget_browser;
use super::pane::{HeldPopup, LiveDownload, LivePane, WindowsPopup, close, live_pane};
use super::{LIVE, next_id, plain_path, text};
use crate::{
    CertificateAnswer, DialogAnswer, DialogKind, DialogRequest, DownloadRequest, KeyPress,
    NavigationError, NavigationRequest, PaneError, PaneEvent, PermissionKind, PermissionRequest,
    PopupRequest, ProcessFailure, ProcessFailureReason, ProcessKind, certificate_answer,
};

/// Hook a handler up to an event. It gets the pane and the event's arguments, and is skipped when either is
/// gone.
macro_rules! on {
    ($source:expr, $pane:expr, $add:ident, $handler:ident, $work:expr) => {{
        let id = $pane.id;
        let handler = $handler::create(Box::new(move |_, args| match (live_pane(id), args) {
            (Some(pane), Some(args)) => $work(&pane, args),
            _ => Ok(()),
        }));
        $source.$add(&handler, &mut 0)?;
    }};
}

/// The same for an event whose arguments say nothing, and are not always there.
macro_rules! on_signal {
    ($source:expr, $pane:expr, $add:ident, $handler:ident, $work:expr) => {{
        let id = $pane.id;
        let handler = $handler::create(Box::new(move |_, _| match live_pane(id) {
            Some(pane) => $work(&pane),
            None => Ok(()),
        }));
        $source.$add(&handler, &mut 0)?;
    }};
}

pub(super) fn listen(pane: &Rc<LivePane>) -> Result<()> {
    let (view, controller) = (&pane.view, &pane.controller);
    // SAFETY: this is the page's thread, and WebView2 keeps its own reference to each handler. The handlers
    // run on this thread too.
    unsafe {
        on!(
            view,
            pane,
            add_NavigationStarting,
            NavigationStartingEventHandler,
            navigation_starting
        );
        on!(
            view,
            pane,
            add_ContentLoading,
            ContentLoadingEventHandler,
            content_loading
        );
        on!(
            view,
            pane,
            add_SourceChanged,
            SourceChangedEventHandler,
            source_changed
        );
        on!(
            view,
            pane,
            add_NavigationCompleted,
            NavigationCompletedEventHandler,
            navigation_completed
        );
        on!(
            view,
            pane,
            add_NewWindowRequested,
            NewWindowRequestedEventHandler,
            new_window_requested
        );
        on!(
            view,
            pane,
            add_PermissionRequested,
            PermissionRequestedEventHandler,
            permission_requested
        );
        on!(
            view,
            pane,
            add_ProcessFailed,
            ProcessFailedEventHandler,
            process_failed
        );
        on!(
            view,
            pane,
            add_ScriptDialogOpening,
            ScriptDialogOpeningEventHandler,
            dialog_opening
        );
        on_signal!(
            view,
            pane,
            add_HistoryChanged,
            HistoryChangedEventHandler,
            history_changed
        );
        on_signal!(
            view,
            pane,
            add_DocumentTitleChanged,
            DocumentTitleChangedEventHandler,
            title_changed
        );
        on_signal!(
            view,
            pane,
            add_WindowCloseRequested,
            WindowCloseRequestedEventHandler,
            |pane: &LivePane| tell(pane, PaneEvent::CloseRequested)
        );
        on!(
            view.cast::<ICoreWebView2_2>()?,
            pane,
            add_DOMContentLoaded,
            DOMContentLoadedEventHandler,
            |pane: &LivePane, _| tell(pane, PaneEvent::DomReady)
        );
        on!(
            view.cast::<ICoreWebView2_4>()?,
            pane,
            add_DownloadStarting,
            DownloadStartingEventHandler,
            download_starting
        );
        // A link such as `mailto:` would otherwise ask the user in a box of its own.
        on!(
            view.cast::<ICoreWebView2_18>()?,
            pane,
            add_LaunchingExternalUriScheme,
            LaunchingExternalUriSchemeEventHandler,
            |_: &LivePane, args: ICoreWebView2LaunchingExternalUriSchemeEventArgs| args
                .SetCancel(true)
        );
        // Electron refuses a server's sign-in box when the app does not ask for the event, and the original
        // does not. WebView2 then ends an empty page with `SignInRequired`, and loads what the server sent
        // with its refusal as a navigation of its own.
        on!(
            view.cast::<ICoreWebView2_10>()?,
            pane,
            add_BasicAuthenticationRequested,
            BasicAuthenticationRequestedEventHandler,
            |_: &LivePane, args: ICoreWebView2BasicAuthenticationRequestedEventArgs| args
                .SetCancel(true)
        );
        on!(
            view.cast::<ICoreWebView2_5>()?,
            pane,
            add_ClientCertificateRequested,
            ClientCertificateRequestedEventHandler,
            certificate_requested
        );
        // The original denies a page the screen. An older WebView2 cannot ask, and shows its own picker.
        if let Ok(view) = view.cast::<ICoreWebView2_27>() {
            on!(
                view,
                pane,
                add_ScreenCaptureStarting,
                ScreenCaptureStartingEventHandler,
                |_: &LivePane, args: ICoreWebView2ScreenCaptureStartingEventArgs| args
                    .SetCancel(true)
            );
        }
        on!(
            controller,
            pane,
            add_AcceleratorKeyPressed,
            AcceleratorKeyPressedEventHandler,
            key_pressed
        );
        on_signal!(
            controller,
            pane,
            add_ZoomFactorChanged,
            ZoomFactorChangedEventHandler,
            zoom_changed
        );
        on_signal!(
            controller,
            pane,
            add_GotFocus,
            FocusChangedEventHandler,
            |pane: &LivePane| tell(pane, PaneEvent::Focused)
        );
        on_signal!(
            controller,
            pane,
            add_LostFocus,
            FocusChangedEventHandler,
            |pane: &LivePane| tell(pane, PaneEvent::Blurred)
        );
        on!(
            controller,
            pane,
            add_MoveFocusRequested,
            MoveFocusRequestedEventHandler,
            tabbed_out
        );
    }
    Ok(())
}

fn tell(pane: &LivePane, event: PaneEvent) -> Result<()> {
    pane.tell(event);
    Ok(())
}

fn tabbed_out(pane: &LivePane, args: ICoreWebView2MoveFocusRequestedEventArgs) -> Result<()> {
    let mut reason = COREWEBVIEW2_MOVE_FOCUS_REASON_NEXT;
    // SAFETY: this is the page's thread, and `reason` outlives the call. Unanswered, WebView2 looks for another window
    // to give the keyboard to.
    unsafe {
        args.Reason(&mut reason)?;
        args.SetHandled(true)?;
    }
    let backward = reason == COREWEBVIEW2_MOVE_FOCUS_REASON_PREVIOUS;
    tell(pane, PaneEvent::TabbedOut { backward })
}

/// A yes or no WebView2 hands over through an out argument.
pub(super) fn flag(read: impl FnOnce(*mut BOOL) -> Result<()>) -> Result<bool> {
    let mut value = BOOL(0);
    read(&mut value)?;
    Ok(value.as_bool())
}

fn address(pane: &LivePane) -> Result<String> {
    // SAFETY: this is the page's thread, and `text` gives a place for the answer.
    text(|value| unsafe { pane.view.Source(value) })
}

fn navigation_starting(
    pane: &LivePane,
    args: ICoreWebView2NavigationStartingEventArgs,
) -> Result<()> {
    let mut id = 0;
    // SAFETY: the arguments are alive until this returns, and `id` outlives the call.
    let request = unsafe {
        args.NavigationId(&mut id)?;
        NavigationRequest {
            url: text(|value| args.Uri(value))?,
            is_user_initiated: flag(|value| args.IsUserInitiated(value))?,
            is_redirect: flag(|value| args.IsRedirected(value))?,
        }
    };
    if !pane.client.navigation(&request) {
        // SAFETY: as above.
        return unsafe { args.SetCancel(true) };
    }
    pane.loading.set(Some(id));
    tell(pane, PaneEvent::NavigationStarted { url: request.url })
}

fn content_loading(pane: &LivePane, args: ICoreWebView2ContentLoadingEventArgs) -> Result<()> {
    // SAFETY: the arguments are alive until this returns.
    let is_error_page = flag(|value| unsafe { args.IsErrorPage(value) })?;
    let url = address(pane)?;
    tell(pane, PaneEvent::NavigationCommitted { url, is_error_page })
}

fn source_changed(pane: &LivePane, args: ICoreWebView2SourceChangedEventArgs) -> Result<()> {
    // SAFETY: the arguments are alive until this returns.
    if flag(|value| unsafe { args.IsNewDocument(value) })? {
        return Ok(());
    }
    let url = address(pane)?;
    tell(pane, PaneEvent::AddressChanged { url })
}

fn navigation_completed(
    pane: &LivePane,
    args: ICoreWebView2NavigationCompletedEventArgs,
) -> Result<()> {
    let mut status = COREWEBVIEW2_WEB_ERROR_STATUS::default();
    let mut http_status = 0;
    let mut id = 0;
    // SAFETY: the arguments are alive until this returns, and every out argument is a local.
    let is_success = unsafe {
        args.NavigationId(&mut id)?;
        args.WebErrorStatus(&mut status)?;
        args.cast::<ICoreWebView2NavigationCompletedEventArgs2>()?
            .HttpStatusCode(&mut http_status)?;
        flag(|value| args.IsSuccess(value))?
    };
    // A page the server sent with a 404 is no success to the browser. It did load.
    let has_loaded =
        is_success || (http_status != 0 && status == COREWEBVIEW2_WEB_ERROR_STATUS_UNKNOWN);
    let error = (!has_loaded).then(|| navigation_error(status));
    let url = address(pane)?;
    if pane.loading.get() == Some(id) {
        pane.loading.set(None);
    }
    let still_loading = pane.loading.get().is_some();
    tell(
        pane,
        PaneEvent::NavigationFinished {
            url,
            error,
            still_loading,
        },
    )
}

/// WebView2 shows its box for a request nobody handled. Handled with nothing selected, the page goes on without a
/// certificate.
fn certificate_requested(
    pane: &LivePane,
    args: ICoreWebView2ClientCertificateRequestedEventArgs,
) -> Result<()> {
    let (mut count, mut port) = (0, 0);
    // SAFETY: the arguments are alive until this returns, and both numbers outlive the calls.
    let host = unsafe {
        // First, so that a call that fails shows no box.
        args.SetHandled(true)?;
        args.MutuallyTrustedCertificates()?.Count(&mut count)?;
        args.Port(&mut port)?;
        text(|value| args.Host(value))?
    };
    let request = PermissionRequest::certificate_box(&host, port);
    match certificate_answer(count > 0, || pane.client.permission(&request)) {
        // SAFETY: as above.
        CertificateAnswer::Ask => unsafe { args.SetHandled(false) },
        CertificateAnswer::GoOnWithout => Ok(()),
    }
}

fn navigation_error(status: COREWEBVIEW2_WEB_ERROR_STATUS) -> NavigationError {
    match status {
        COREWEBVIEW2_WEB_ERROR_STATUS_OPERATION_CANCELED => NavigationError::Canceled,
        COREWEBVIEW2_WEB_ERROR_STATUS_HOST_NAME_NOT_RESOLVED => NavigationError::HostNotFound,
        COREWEBVIEW2_WEB_ERROR_STATUS_CANNOT_CONNECT
        | COREWEBVIEW2_WEB_ERROR_STATUS_SERVER_UNREACHABLE => NavigationError::CannotConnect,
        COREWEBVIEW2_WEB_ERROR_STATUS_CONNECTION_ABORTED
        | COREWEBVIEW2_WEB_ERROR_STATUS_CONNECTION_RESET
        | COREWEBVIEW2_WEB_ERROR_STATUS_DISCONNECTED => NavigationError::ConnectionLost,
        COREWEBVIEW2_WEB_ERROR_STATUS_TIMEOUT => NavigationError::TimedOut,
        COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_COMMON_NAME_IS_INCORRECT
        | COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_EXPIRED
        | COREWEBVIEW2_WEB_ERROR_STATUS_CLIENT_CERTIFICATE_CONTAINS_ERRORS
        | COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_REVOKED
        | COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_IS_INVALID => NavigationError::BadCertificate,
        COREWEBVIEW2_WEB_ERROR_STATUS_VALID_AUTHENTICATION_CREDENTIALS_REQUIRED
        | COREWEBVIEW2_WEB_ERROR_STATUS_VALID_PROXY_AUTHENTICATION_REQUIRED => {
            NavigationError::SignInRequired
        }
        _ => NavigationError::Other,
    }
}

fn history_changed(pane: &LivePane) -> Result<()> {
    // SAFETY: this is the page's thread.
    let event = unsafe {
        PaneEvent::HistoryChanged {
            can_go_back: flag(|value| pane.view.CanGoBack(value))?,
            can_go_forward: flag(|value| pane.view.CanGoForward(value))?,
        }
    };
    tell(pane, event)
}

fn title_changed(pane: &LivePane) -> Result<()> {
    // SAFETY: this is the page's thread.
    let title = text(|value| unsafe { pane.view.DocumentTitle(value) })?;
    tell(pane, PaneEvent::TitleChanged { title })
}

/// Tell the app when the zoom is another one than it last heard.
pub(super) fn zoom_changed(pane: &LivePane) -> Result<()> {
    let mut factor = 1.0;
    // SAFETY: this is the page's thread, and `factor` outlives the call.
    unsafe { pane.controller.ZoomFactor(&mut factor) }?;
    if factor == pane.zoom() {
        return Ok(());
    }
    tell(pane, PaneEvent::ZoomChanged { factor })
}

fn new_window_requested(
    pane: &LivePane,
    args: ICoreWebView2NewWindowRequestedEventArgs,
) -> Result<()> {
    // SAFETY: the arguments are alive until this returns, and from here on as long as the deferral is.
    let (url, is_user_initiated, size, deferral) = unsafe {
        let features = args.WindowFeatures()?;
        let size = if flag(|value| features.HasSize(value))? {
            let (mut width, mut height) = (0, 0);
            features.Width(&mut width)?;
            features.Height(&mut height)?;
            Some((width, height))
        } else {
            None
        };
        (
            text(|value| args.Uri(value))?,
            flag(|value| args.IsUserInitiated(value))?,
            size,
            args.GetDeferral()?,
        )
    };
    let id = next_id();
    let popup = HeldPopup {
        opener: pane.id,
        args,
        deferral,
    };
    LIVE.with(|live| live.popups.borrow_mut().insert(id, popup));
    let opener = WindowsPopup {
        id,
        system: pane.system,
        home: pane.home.clone(),
        thread: Arc::clone(&pane.thread),
        profile: pane.profile.clone(),
    };
    pane.client.popup(PopupRequest::new(
        url,
        is_user_initiated,
        size,
        Box::new(opener),
    ));
    Ok(())
}

fn dialog_opening(pane: &LivePane, args: ICoreWebView2ScriptDialogOpeningEventArgs) -> Result<()> {
    let mut kind = COREWEBVIEW2_SCRIPT_DIALOG_KIND::default();
    // SAFETY: the arguments are alive until this returns, and `kind` outlives the call.
    let request = unsafe {
        args.Kind(&mut kind)?;
        DialogRequest {
            url: text(|value| args.Uri(value))?,
            kind: match kind {
                COREWEBVIEW2_SCRIPT_DIALOG_KIND_ALERT => DialogKind::Alert,
                COREWEBVIEW2_SCRIPT_DIALOG_KIND_PROMPT => DialogKind::Prompt,
                COREWEBVIEW2_SCRIPT_DIALOG_KIND_BEFOREUNLOAD => DialogKind::BeforeUnload,
                _ => DialogKind::Confirm,
            },
            message: text(|value| args.Message(value))?,
            default_text: text(|value| args.DefaultText(value))?,
        }
    };
    match pane.client.dialog(&request) {
        DialogAnswer::Dismiss => Ok(()),
        // SAFETY: as above, and the text outlives the call.
        DialogAnswer::Accept { text } => unsafe {
            args.SetResultText(&HSTRING::from(text))?;
            args.Accept()
        },
    }
}

fn permission_requested(
    pane: &LivePane,
    args: ICoreWebView2PermissionRequestedEventArgs,
) -> Result<()> {
    let mut kind = COREWEBVIEW2_PERMISSION_KIND::default();
    // SAFETY: the arguments are alive until this returns, and `kind` outlives the call.
    let request = unsafe {
        args.PermissionKind(&mut kind)?;
        PermissionRequest {
            url: text(|value| args.Uri(value))?,
            kind: permission_kind(kind),
        }
    };
    let state = if pane.client.permission(&request) {
        COREWEBVIEW2_PERMISSION_STATE_ALLOW
    } else {
        COREWEBVIEW2_PERMISSION_STATE_DENY
    };
    // SAFETY: as above.
    unsafe {
        args.SetState(state)?;
        // Asked every time, so a changed answer in the app takes hold.
        args.cast::<ICoreWebView2PermissionRequestedEventArgs3>()?
            .SetSavesInProfile(false)
    }
}

fn permission_kind(kind: COREWEBVIEW2_PERMISSION_KIND) -> PermissionKind {
    match kind {
        COREWEBVIEW2_PERMISSION_KIND_MICROPHONE => PermissionKind::Microphone,
        COREWEBVIEW2_PERMISSION_KIND_CAMERA => PermissionKind::Camera,
        COREWEBVIEW2_PERMISSION_KIND_GEOLOCATION => PermissionKind::Geolocation,
        COREWEBVIEW2_PERMISSION_KIND_NOTIFICATIONS => PermissionKind::Notifications,
        COREWEBVIEW2_PERMISSION_KIND_OTHER_SENSORS => PermissionKind::OtherSensors,
        COREWEBVIEW2_PERMISSION_KIND_CLIPBOARD_READ => PermissionKind::ClipboardRead,
        COREWEBVIEW2_PERMISSION_KIND_MULTIPLE_AUTOMATIC_DOWNLOADS => {
            PermissionKind::MultipleDownloads
        }
        COREWEBVIEW2_PERMISSION_KIND_FILE_READ_WRITE => PermissionKind::FileAccess,
        COREWEBVIEW2_PERMISSION_KIND_AUTOPLAY => PermissionKind::Autoplay,
        COREWEBVIEW2_PERMISSION_KIND_LOCAL_FONTS => PermissionKind::LocalFonts,
        COREWEBVIEW2_PERMISSION_KIND_MIDI_SYSTEM_EXCLUSIVE_MESSAGES => PermissionKind::Midi,
        COREWEBVIEW2_PERMISSION_KIND_WINDOW_MANAGEMENT => PermissionKind::WindowManagement,
        _ => PermissionKind::Unknown,
    }
}

fn key_pressed(pane: &LivePane, args: ICoreWebView2AcceleratorKeyPressedEventArgs) -> Result<()> {
    let mut kind = COREWEBVIEW2_KEY_EVENT_KIND::default();
    let mut virtual_key = 0;
    let mut status = COREWEBVIEW2_PHYSICAL_KEY_STATUS::default();
    // SAFETY: the arguments are alive until this returns, and every out argument is a local.
    unsafe {
        args.KeyEventKind(&mut kind)?;
        args.VirtualKey(&mut virtual_key)?;
        args.PhysicalKeyStatus(&mut status)?;
    }
    let is_press = kind == COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN
        || kind == COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN;
    if !is_press {
        return Ok(());
    }
    let key = KeyPress {
        virtual_key,
        control: is_down(VK_CONTROL),
        shift: is_down(VK_SHIFT),
        alt: is_down(VK_MENU),
        meta: is_down(VK_LWIN) || is_down(VK_RWIN),
        is_repeat: status.WasKeyDown.as_bool(),
    };
    if pane.client.key(&key) {
        // SAFETY: the arguments are alive until this returns.
        unsafe { args.SetHandled(true) }?;
    }
    Ok(())
}

fn is_down(key: VIRTUAL_KEY) -> bool {
    // SAFETY: the call only reads this thread's keyboard state. The top bit says the key is down.
    unsafe { GetKeyState(i32::from(key.0)) < 0 }
}

fn download_starting(pane: &LivePane, args: ICoreWebView2DownloadStartingEventArgs) -> Result<()> {
    let mut size = 0;
    // SAFETY: the arguments are alive until this returns, and `size` outlives the call.
    let (download, request) = unsafe {
        // WebView2's own bubble would open over the page.
        args.SetHandled(true)?;
        let download = args.DownloadOperation()?;
        download.TotalBytesToReceive(&mut size)?;
        let suggested = text(|value| args.ResultFilePath(value))?;
        let request = DownloadRequest {
            url: text(|value| download.Uri(value))?,
            file_name: Path::new(&suggested)
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            mime_type: text(|value| download.MimeType(value))?,
            total: known_size(size),
        };
        (download, request)
    };
    let Some(path) = pane.client.download(&request) else {
        // SAFETY: as above.
        return unsafe { args.SetCancel(true) };
    };
    // SAFETY: as above, and the path outlives the call.
    let saved = unsafe { args.SetResultFilePath(&HSTRING::from(plain_path(&path).as_path())) }
        .and_then(|()| follow_download(pane, download, path.clone()));
    if saved.is_err() {
        // It would otherwise go on unseen, to the browser's own folder.
        // SAFETY: as above.
        let canceled = unsafe { args.SetCancel(true) };
        pane.tell(PaneEvent::DownloadFinished {
            path,
            completed: false,
        });
        canceled?;
    }
    saved
}

fn known_size(size: i64) -> Option<u64> {
    u64::try_from(size).ok().filter(|size| *size > 0)
}

fn follow_download(
    pane: &LivePane,
    operation: ICoreWebView2DownloadOperation,
    path: PathBuf,
) -> Result<()> {
    let (pane_id, download_id) = (pane.id, next_id());
    let progress_path = path.clone();
    let progress = BytesReceivedChangedEventHandler::create(Box::new(move |download, _| {
        let (Some(pane), Some(download)) = (live_pane(pane_id), download) else {
            return Ok(());
        };
        let (mut received, mut total) = (0, 0);
        // SAFETY: this is the page's thread, and both numbers outlive the calls.
        unsafe {
            download.BytesReceived(&mut received)?;
            download.TotalBytesToReceive(&mut total)?;
        }
        tell(
            &pane,
            PaneEvent::DownloadProgress {
                path: progress_path.clone(),
                received: u64::try_from(received).unwrap_or_default(),
                total: known_size(total),
            },
        )
    }));
    let finished = StateChangedEventHandler::create(Box::new(move |download, _| {
        let (Some(pane), Some(download)) = (live_pane(pane_id), download) else {
            return Ok(());
        };
        let mut state = COREWEBVIEW2_DOWNLOAD_STATE::default();
        // SAFETY: this is the page's thread, and `state` outlives the call.
        unsafe { download.State(&mut state) }?;
        if state == COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS {
            return Ok(());
        }
        let ended = pane.downloads.borrow_mut().remove(&download_id);
        let Some(ended) = ended else { return Ok(()) };
        tell(
            &pane,
            PaneEvent::DownloadFinished {
                path: ended.path,
                completed: state == COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED,
            },
        )
    }));
    // SAFETY: this is the page's thread, and WebView2 keeps its own reference to each handler.
    unsafe {
        operation.add_BytesReceivedChanged(&progress, &mut 0)?;
        operation.add_StateChanged(&finished, &mut 0)?;
    }
    pane.downloads
        .borrow_mut()
        .insert(download_id, LiveDownload { operation, path });
    Ok(())
}

fn process_failed(pane: &LivePane, args: ICoreWebView2ProcessFailedEventArgs) -> Result<()> {
    let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND::default();
    let mut reason = COREWEBVIEW2_PROCESS_FAILED_REASON::default();
    let mut exit_code = 0;
    // SAFETY: the arguments are alive until this returns, and every out argument is a local.
    unsafe {
        args.ProcessFailedKind(&mut kind)?;
        let details = args.cast::<ICoreWebView2ProcessFailedEventArgs2>()?;
        details.Reason(&mut reason)?;
        details.ExitCode(&mut exit_code)?;
    }
    let failure = ProcessFailure {
        kind: match kind {
            COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED => ProcessKind::Browser,
            COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED
            | COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_UNRESPONSIVE => ProcessKind::Page,
            COREWEBVIEW2_PROCESS_FAILED_KIND_FRAME_RENDER_PROCESS_EXITED => ProcessKind::Frame,
            COREWEBVIEW2_PROCESS_FAILED_KIND_GPU_PROCESS_EXITED => ProcessKind::Gpu,
            COREWEBVIEW2_PROCESS_FAILED_KIND_UTILITY_PROCESS_EXITED => ProcessKind::Utility,
            _ => ProcessKind::Other,
        },
        reason: match reason {
            COREWEBVIEW2_PROCESS_FAILED_REASON_UNRESPONSIVE => ProcessFailureReason::Unresponsive,
            COREWEBVIEW2_PROCESS_FAILED_REASON_TERMINATED => ProcessFailureReason::Terminated,
            COREWEBVIEW2_PROCESS_FAILED_REASON_CRASHED => ProcessFailureReason::Crashed,
            COREWEBVIEW2_PROCESS_FAILED_REASON_LAUNCH_FAILED => ProcessFailureReason::LaunchFailed,
            COREWEBVIEW2_PROCESS_FAILED_REASON_OUT_OF_MEMORY => ProcessFailureReason::OutOfMemory,
            COREWEBVIEW2_PROCESS_FAILED_REASON_PROFILE_DELETED => {
                ProcessFailureReason::ProfileDeleted
            }
            _ => ProcessFailureReason::Unexpected,
        },
        exit_code: (kind != COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_UNRESPONSIVE)
            .then_some(exit_code),
    };
    let has_ended = failure.reason != ProcessFailureReason::Unresponsive;
    let kind = failure.kind;
    if kind == ProcessKind::Page && has_ended {
        pane.loading.set(None);
    }
    pane.tell(PaneEvent::ProcessFailed(failure));
    match kind {
        ProcessKind::Browser => {
            forget_browser(pane.system, pane.generation);
            close(pane.id, &PaneError::BrowserCrashed);
        }
        ProcessKind::Page if has_ended => pane.fail_waiting(&PaneError::PageCrashed),
        _ => {}
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The numbers are those of WebView2's own pages.
    #[test]
    fn why_a_page_did_not_load_is_told_by_its_number() {
        use NavigationError::{
            BadCertificate, Canceled, CannotConnect, ConnectionLost, HostNotFound, Other,
            SignInRequired, TimedOut,
        };
        let errors: Vec<_> = (0..20)
            .map(|status| navigation_error(COREWEBVIEW2_WEB_ERROR_STATUS(status)))
            .collect();
        assert_eq!(errors[0], Other);
        assert_eq!(errors[1..=5], [BadCertificate; 5]);
        assert_eq!(errors[6..=8], [CannotConnect, TimedOut, Other]);
        assert_eq!(errors[9..=11], [ConnectionLost; 3]);
        assert_eq!(errors[12..=14], [CannotConnect, HostNotFound, Canceled]);
        assert_eq!(
            errors[15..=18],
            [Other, Other, SignInRequired, SignInRequired]
        );
        assert_eq!(errors[19], Other, "one of a later version");
    }

    /// WebView2 says -1 when the server did not say, and a bar of nothing is no bar.
    #[test]
    fn a_size_that_the_server_did_not_say_is_none() {
        assert_eq!([-1, 0, 7].map(known_size), [None, None, Some(7)]);
    }

    /// The policy lets a page start sound and save more than one file. No other right may get one of these two names.
    #[test]
    fn a_right_that_webview2_asks_for_keeps_its_meaning() {
        let is_let_through = |kind: &COREWEBVIEW2_PERMISSION_KIND| {
            let kind = permission_kind(*kind);
            matches!(
                kind,
                PermissionKind::Autoplay | PermissionKind::MultipleDownloads
            )
        };
        // WebView2 numbers them from 0. The last ones here are of a later version.
        let let_through: Vec<_> = (0..40)
            .map(COREWEBVIEW2_PERMISSION_KIND)
            .filter(is_let_through)
            .collect();
        assert_eq!(
            let_through,
            [
                COREWEBVIEW2_PERMISSION_KIND_MULTIPLE_AUTOMATIC_DOWNLOADS,
                COREWEBVIEW2_PERMISSION_KIND_AUTOPLAY,
            ]
        );
        assert_eq!(
            permission_kind(COREWEBVIEW2_PERMISSION_KIND_CLIPBOARD_READ),
            PermissionKind::ClipboardRead
        );
    }
}
