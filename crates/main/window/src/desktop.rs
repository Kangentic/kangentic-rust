//! The desktop, as the parts of the app ask for it: its dialogs, the clipboard, the notices, links and files that open
//! in other programs, and the main window. All of it is done by the window's program (`link.rs`).

use std::cell::RefCell;
use std::io::Cursor;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use futures_util::future::LocalBoxFuture;
use image::imageops::FilterType;
use image::{DynamicImage, ImageFormat, ImageReader};
use kangentic_ipc_handlers::accounts::KeyFilePicker;
use kangentic_ipc_handlers::notifications::app_badge_display::BadgeWindow;
use kangentic_ipc_handlers::notifications::badge_overlay_image::{DrawingPage, OverlayImage};
use kangentic_ipc_session_handlers::system::clipboard::ClipboardText;
use kangentic_ipc_session_handlers::system::dialogs::{Choice, OpenDialog, OpenDialogs};
use kangentic_ipc_session_handlers::system::notifications::{
    DesktopNotice, DesktopNotices, NoticeEvent,
};
use kangentic_ipc_session_handlers::system::settings::GlobalShortcuts;
use kangentic_ipc_session_handlers::system::shell::ExternalLinks;
use kangentic_ipc_session_handlers::system::windows::{AppWindow, PagePicture, Pages};
use kangentic_ipc_task_lifecycle::app::Failure;
use kangentic_ipc_task_lifecycle::files::clipboard_image::{Clipboard, ClipboardEntry, Picture};
use kangentic_ipc_task_lifecycle::files::open_path::SystemShell;
use kangentic_pop_out::MessageTarget;
use kangentic_shared_types::{WindowCaptureRegionRect, ipc};
use serde_json::Value;
use tokio::sync::mpsc::UnboundedReceiver;

use super::link::{News, WindowError, WindowLink};
use crate::pushes::Pushes;
use kangentic_app_link::messages::MAIN_PAGE;
use kangentic_window_link::{
    Happened, NoticeEnd, Overlay, PickPath, Place, ProcessGone, ShownNotice, Standing, SystemEvent,
    WindowAct, WindowCall, WindowHappened, WindowStands,
};

const PNG: &str = "image/png";

type Heard = Rc<dyn Fn()>;
/// Hears what happens to each window. None is the main one.
type HearsWindows = Rc<dyn Fn(Option<u32>, Happened)>;
type HearsCrashes = Rc<dyn Fn(&ProcessGone)>;
type HearsFocus = Rc<dyn Fn(bool)>;
type HearsTheSystem = Rc<dyn Fn(SystemEvent)>;
type WaitsForFocus = (Option<u32>, Box<dyn FnOnce()>);

#[derive(Default)]
struct Listeners {
    /// Each runs once, when its window has the focus next.
    once: Vec<WaitsForFocus>,
    /// These run each time the main window gets the focus.
    returns: Vec<Heard>,
    /// These hear all that happens to a window.
    happened: Vec<HearsWindows>,
    /// These hear of a page or a graphics process that has crashed.
    crashed: Vec<HearsCrashes>,
    /// These hear what the system told the window's program.
    system: Vec<HearsTheSystem>,
    /// These run each time a main window is there after none was.
    opened: Vec<Heard>,
    is_open: bool,
    /// Who has the focus.
    focused: Option<Option<u32>>,
    /// These hear that a window got or lost it.
    focus: Vec<HearsFocus>,
}

impl Listeners {
    /// A window that is gone has no focus, and what waited for that went with it.
    fn closed(&mut self, page: Option<u32>) {
        if page.is_none() {
            self.is_open = false;
        }
        self.focused.take_if(|focused| *focused == page);
        self.once.retain(|(waits_for, _)| *waits_for != page);
    }
}

/// The numbers that stand for `webContents.id`. A copy is the same ones.
#[derive(Debug, Clone, Default)]
pub struct PageNumbers {
    /// The last that was given.
    last: Arc<AtomicU32>,
    /// The main window's.
    pub main: Arc<AtomicU32>,
}

impl PageNumbers {
    pub fn next(&self) -> u32 {
        self.last.fetch_add(1, Ordering::Relaxed) + 1
    }
}

/// The way to the desktop. A copy is the same one.
#[derive(Clone)]
pub struct Desktop {
    pub link: WindowLink,
    pub pushes: Pushes,
    pub numbers: PageNumbers,
    listeners: Rc<RefCell<Listeners>>,
}

impl Desktop {
    pub fn new(link: WindowLink, pushes: Pushes, numbers: PageNumbers) -> Self {
        Self {
            link,
            pushes,
            numbers,
            listeners: Rc::default(),
        }
    }

    /// Hears how the windows stand, for as long as the core runs.
    pub async fn hear(self, mut news: UnboundedReceiver<News>) {
        while let Some(news) = news.recv().await {
            match news {
                News::Stands(WindowStands { page, now }) => self.stands(page, now),
                News::Happened(WindowHappened { page, what }) => self.happened(page, what),
                News::ProcessGone(gone) => {
                    let listeners = self.listeners.borrow().crashed.clone();
                    for heard in listeners {
                        heard(&gone);
                    }
                }
                News::System(event) => {
                    let listeners = self.listeners.borrow().system.clone();
                    for heard in listeners {
                        heard(event);
                    }
                }
            }
        }
    }

    /// `listener` hears all that happens to the windows, for as long as the core runs.
    pub fn on_happened(&self, listener: HearsWindows) {
        self.listeners.borrow_mut().happened.push(listener);
    }

    /// `listener` hears of each crash in a window, for as long as the core runs.
    pub fn on_crashed(&self, listener: HearsCrashes) {
        self.listeners.borrow_mut().crashed.push(listener);
    }

    /// `listener` hears what the system tells the window's program, for as long as the core runs.
    pub fn on_system(&self, listener: HearsTheSystem) {
        self.listeners.borrow_mut().system.push(listener);
    }

    /// `browser-window-focus` and `browser-window-blur`, for as long as the core runs.
    pub fn on_focus(&self, listener: HearsFocus) {
        self.listeners.borrow_mut().focus.push(listener);
    }

    fn focus_changed(&self, has_focus: bool) {
        let listeners = self.listeners.borrow().focus.clone();
        for heard in listeners {
            heard(has_focus);
        }
    }

    /// `listener` runs each time somebody opens the main window.
    pub fn on_opened(&self, listener: Heard) {
        self.listeners.borrow_mut().opened.push(listener);
    }

    pub fn happened(&self, page: Option<u32>, what: Happened) {
        match what {
            Happened::Blurred if page.is_none() => {
                self.send_to(MAIN_PAGE, ipc::TRANSCRIBE_WINDOW_BLUR, &[]);
            }
            Happened::Closed => self.listeners.borrow_mut().closed(page),
            _ => {}
        }
        // One of them can add another.
        let listeners = self.listeners.borrow().happened.clone();
        for heard in listeners {
            heard(page, what);
        }
    }

    /// `webContents.send`
    pub fn send_to(&self, page: u32, channel: &str, values: &[Value]) {
        self.pushes.send_to(page, channel, values);
    }

    /// The number of a window's page that opens now.
    pub fn next_page(&self) -> u32 {
        self.numbers.next()
    }

    pub fn main_page_id(&self) -> u32 {
        self.numbers.main.load(Ordering::Relaxed)
    }

    /// `BrowserWindow.getAllWindows()`, by the numbers of their pages.
    pub fn pages(&self) -> Vec<u32> {
        let main = Some(self.main_page_id()).filter(|page| *page != 0);
        main.into_iter().chain(self.link.pages_beside()).collect()
    }

    /// `webContents.fromId(page_id).send`
    pub fn send_to_page(&self, page_id: u32, channel: &str, values: &[Value]) {
        self.window_showing(page_id).send(channel, values);
    }

    /// `BrowserWindow.fromWebContents`
    pub fn window_showing(&self, page_id: u32) -> OneWindow {
        OneWindow {
            desktop: self.clone(),
            page: self.window_with(page_id),
        }
    }

    /// How the window of this page stands. None when no window has it.
    pub fn standing_of(&self, page_id: u32) -> Option<Standing> {
        self.link.standing(self.window_with(page_id))
    }

    fn main_window_is_there(&self) {
        let opened = {
            let mut listeners = self.listeners.borrow_mut();
            if std::mem::replace(&mut listeners.is_open, true) {
                return;
            }
            listeners.opened.clone()
        };
        for heard in opened {
            heard();
        }
    }

    fn stands(&self, page: Option<u32>, now: Standing) {
        if page.is_none() {
            self.main_window_is_there();
        }
        let (once, returns) = {
            let mut listeners = self.listeners.borrow_mut();
            if !now.focused {
                let lost = listeners.focused.take_if(|focused| *focused == page);
                drop(listeners);
                if lost.is_some() {
                    self.focus_changed(false);
                }
                return;
            }
            if listeners.focused.replace(page) == Some(page) {
                return;
            }
            let once = listeners
                .once
                .extract_if(.., |(waits_for, _)| *waits_for == page);
            let once: Vec<_> = once.collect();
            let returns = if page.is_none() {
                listeners.returns.clone()
            } else {
                Vec::new()
            };
            (once, returns)
        };
        self.focus_changed(true);
        for (_, then) in once {
            then();
        }
        for heard in returns {
            heard();
        }
    }

    /// How the window's program names the window of this page.
    fn window_with(&self, page_id: u32) -> Option<u32> {
        (page_id != self.main_page_id()).then_some(page_id)
    }

    pub fn main_window(&self) -> OneWindow {
        OneWindow {
            desktop: self.clone(),
            page: None,
        }
    }
}

/// One window of the app. Without a number it is the main one.
#[derive(Clone)]
pub struct OneWindow {
    desktop: Desktop,
    page: Option<u32>,
}

impl OneWindow {
    fn act(&self, act: WindowAct) {
        let page = self.page;
        self.desktop.link.tell(WindowCall::OnWindow { page, act });
    }

    fn standing(&self) -> Standing {
        self.desktop.link.standing(self.page).unwrap_or_default()
    }
}

impl MessageTarget for OneWindow {
    fn is_destroyed(&self) -> bool {
        self.desktop.link.standing(self.page).is_none()
    }

    fn send(&self, channel: &str, values: &[Value]) {
        let page = self.page.unwrap_or(MAIN_PAGE);
        self.desktop.send_to(page, channel, values);
    }
}

impl AppWindow for OneWindow {
    fn minimize(&self) {
        self.act(WindowAct::Minimize);
    }

    fn maximize(&self) {
        self.act(WindowAct::Maximize);
    }

    fn unmaximize(&self) {
        self.act(WindowAct::Unmaximize);
    }

    fn restore(&self) {
        self.act(WindowAct::Restore);
    }

    fn show(&self) {
        self.act(WindowAct::Show);
    }

    fn focus(&self) {
        self.act(WindowAct::Focus);
    }

    fn close(&self) {
        self.act(WindowAct::Close);
    }

    fn flash(&self, flashes: bool) {
        self.act(if flashes {
            WindowAct::Flash
        } else {
            WindowAct::StopFlashing
        });
    }

    fn is_maximized(&self) -> bool {
        self.standing().maximized
    }

    fn is_minimized(&self) -> bool {
        self.standing().minimized
    }

    fn is_focused(&self) -> bool {
        self.standing().focused
    }

    fn once_focused(&self, then: Box<dyn FnOnce()>) {
        self.desktop
            .listeners
            .borrow_mut()
            .once
            .push((self.page, then));
    }
}

impl DrawingPage for OneWindow {
    fn draw(&self, script: String) -> LocalBoxFuture<'static, Result<OverlayImage, Failure>> {
        let page = self.page;
        let drawn = self
            .desktop
            .link
            .ask::<[String; 2]>(WindowCall::RunScript { page, script });
        Box::pin(async move {
            let [standard, double] = drawn.await?;
            Ok(OverlayImage { standard, double })
        })
    }
}

impl BadgeWindow for OneWindow {
    /// The main window has none, and one that is opened again is the same one here: how it stands is told anew, and
    /// with the focus the picture goes back.
    fn id(&self) -> u32 {
        self.page.unwrap_or_default()
    }

    fn is_destroyed(&self) -> bool {
        MessageTarget::is_destroyed(self)
    }

    fn set_overlay(&self, image: Option<&OverlayImage>, description: &str) {
        // Windows gets the larger one and makes it smaller itself.
        self.desktop.link.tell(WindowCall::SetOverlay(Overlay {
            picture: image.map(|image| image.double.clone()),
            description: description.to_owned(),
        }));
    }

    fn on_return(&self, listener: Rc<dyn Fn()>) {
        self.desktop.listeners.borrow_mut().returns.push(listener);
    }
}

impl Pages for Desktop {
    fn main_window(&self) -> Rc<dyn AppWindow> {
        Rc::new(Self::main_window(self))
    }

    fn window_of(&self, page_id: u32) -> Option<Rc<dyn AppWindow>> {
        let page = self.window_with(page_id);
        self.link.standing(page)?;
        let desktop = self.clone();
        Some(Rc::new(OneWindow { desktop, page }))
    }

    /// The window's program takes the picture in the pixels of the page, whatever its zoom.
    fn zoom(&self, _page_id: u32) -> f64 {
        1.0
    }

    fn capture(
        &self,
        page_id: u32,
        place: WindowCaptureRegionRect,
    ) -> LocalBoxFuture<'static, Result<Rc<dyn PagePicture>, Failure>> {
        let page = self.window_with(page_id);
        let place = Place {
            x: place.x.get(),
            y: place.y.get(),
            width: place.width.get(),
            height: place.height.get(),
        };
        let taken = self
            .link
            .ask::<Option<String>>(WindowCall::Capture { page, place });
        Box::pin(async move {
            let jpeg = taken.await?.map(|jpeg| STANDARD.decode(jpeg)).transpose()?;
            let picture: Rc<dyn PagePicture> = Rc::new(JpegOfPage(jpeg.unwrap_or_default()));
            Ok(picture)
        })
    }
}

/// It comes as a JPEG of the one quality that is ever asked for.
struct JpegOfPage(Vec<u8>);

impl PagePicture for JpegOfPage {
    fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    fn to_jpeg(&self, _quality: u8) -> Vec<u8> {
        self.0.clone()
    }
}

impl OpenDialogs for Desktop {
    /// `button_label` and `message` do not reach the system: the library has no way to say them.
    fn show(&self, dialog: OpenDialog) -> LocalBoxFuture<'static, Result<Vec<String>, Failure>> {
        let chosen = self.link.ask(WindowCall::PickPath(PickPath {
            folder: !matches!(dialog.choice, Choice::File),
            title: dialog.title,
            start: dialog.default_path,
            filter: dialog.filter.map(|filter| (filter.name, filter.extensions)),
        }));
        Box::pin(async move { Ok(chosen.await?) })
    }
}

impl ClipboardText for Desktop {
    fn write_text(&self, text: &str) -> LocalBoxFuture<'static, Result<(), Failure>> {
        let written = self.link.ask(WindowCall::WriteText(text.to_owned()));
        Box::pin(async move { Ok(written.await?) })
    }
}

impl Clipboard for Desktop {
    fn read(&self) -> LocalBoxFuture<'_, Result<Vec<Rc<dyn ClipboardEntry>>, Failure>> {
        let read = self.link.ask::<Option<String>>(WindowCall::ReadPicture);
        Box::pin(async move {
            let Some(png) = read.await? else {
                return Ok(Vec::new());
            };
            let entry: Rc<dyn ClipboardEntry> = Rc::new(PngEntry(STANDARD.decode(png)?));
            Ok(vec![entry])
        })
    }

    fn write_png(&self, png: Vec<u8>) -> LocalBoxFuture<'_, Result<(), Failure>> {
        let written = self
            .link
            .ask(WindowCall::WritePicture(STANDARD.encode(png)));
        Box::pin(async move { Ok(written.await?) })
    }

    fn decode(&self, bytes: &[u8]) -> Rc<dyn Picture> {
        let read = ImageReader::new(Cursor::new(bytes)).with_guessed_format();
        let picture = read.ok().and_then(|reader| reader.decode().ok());
        Rc::new(DecodedPicture(picture))
    }
}

/// The clipboard's picture, which the window's program gives in one format.
struct PngEntry(Vec<u8>);

impl ClipboardEntry for PngEntry {
    fn types(&self) -> Vec<String> {
        vec![PNG.to_owned()]
    }

    fn bytes<'a>(
        &'a self,
        content_type: &'a str,
    ) -> LocalBoxFuture<'a, Result<Option<Vec<u8>>, Failure>> {
        let bytes = (content_type == PNG).then(|| self.0.clone());
        Box::pin(std::future::ready(Ok(bytes)))
    }
}

/// `NativeImage`. An empty one is `None`.
struct DecodedPicture(Option<DynamicImage>);

impl Picture for DecodedPicture {
    fn is_empty(&self) -> bool {
        self.0.is_none()
    }

    fn size(&self) -> (f64, f64) {
        self.0.as_ref().map_or((0.0, 0.0), |picture| {
            (f64::from(picture.width()), f64::from(picture.height()))
        })
    }

    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a cast of a float stops at the ends of the whole numbers, and a picture has fewer pixels"
    )]
    fn resized(&self, width: f64, height: f64) -> Rc<dyn Picture> {
        let (width, height) = ((width as u32).max(1), (height as u32).max(1));
        let picture = self.0.as_ref();
        Rc::new(Self(picture.map(|picture| {
            picture.resize_exact(width, height, FilterType::Lanczos3)
        })))
    }

    fn to_png(&self) -> Vec<u8> {
        let mut png = Cursor::new(Vec::new());
        let written = self
            .0
            .as_ref()
            .map(|picture| picture.write_to(&mut png, ImageFormat::Png));
        match written {
            Some(Ok(())) => png.into_inner(),
            _ => Vec::new(),
        }
    }
}

impl DesktopNotices for Desktop {
    /// Every system the app runs on has them. One that shows none says so for each notice.
    fn is_supported(&self) -> bool {
        true
    }

    fn show(&self, notice: DesktopNotice, heard: Rc<dyn Fn(NoticeEvent)>) {
        let ended = self
            .link
            .ask::<NoticeEnd>(WindowCall::ShowNotice(ShownNotice {
                title: notice.title,
                body: notice.body,
                silent: notice.silent,
                id: notice.id,
                group: notice.group_id,
            }));
        tokio::task::spawn_local(async move {
            match ended.await {
                Ok(NoticeEnd::Clicked) => heard(NoticeEvent::Clicked),
                Ok(NoticeEnd::Failed(why)) => heard(NoticeEvent::Failed(why)),
                // As an app that has quit shows none.
                Ok(NoticeEnd::Closed) | Err(WindowError::NoWindow) => {}
                Err(error) => heard(NoticeEvent::Failed(error.to_string())),
            }
        });
    }
}

fn unreadable_keys() -> Failure {
    "the system cannot read these keys".into()
}

impl GlobalShortcuts for Desktop {
    /// The app itself holds none. It only tries them.
    fn is_registered(&self, _accelerator: &str) -> bool {
        false
    }

    /// The window's program takes the keys and gives them back at once.
    fn register(&self, accelerator: &str) -> Result<bool, Failure> {
        let mut tried = self.try_each(&[accelerator.to_owned()]);
        tried.pop().unwrap_or_else(|| Err(unreadable_keys()))
    }

    fn unregister(&self, _accelerator: &str) {}

    fn try_each(&self, accelerators: &[String]) -> Vec<Result<bool, Failure>> {
        let asked = self
            .link
            .ask_now::<Vec<Option<bool>>>(WindowCall::TryKeys(accelerators.to_vec()));
        match asked {
            Ok(tried) => tried
                .into_iter()
                .map(|is_free| is_free.ok_or_else(unreadable_keys))
                .collect(),
            Err(error) => {
                let failure = error.to_string();
                accelerators
                    .iter()
                    .map(|_| Err(failure.clone().into()))
                    .collect()
            }
        }
    }
}

impl SystemShell for Desktop {
    fn open_path(&self, path: &str) -> LocalBoxFuture<'static, Result<String, Failure>> {
        let opened = self.link.ask(WindowCall::OpenPath(path.to_owned()));
        Box::pin(async move { Ok(opened.await?) })
    }

    fn show_item_in_folder(&self, path: &str) {
        self.link.tell(WindowCall::RevealPath(path.to_owned()));
    }
}

impl ExternalLinks for Desktop {
    fn open(&self, url: &str) -> LocalBoxFuture<'static, Result<(), Failure>> {
        let opened = self.link.ask(WindowCall::OpenLink(url.to_owned()));
        Box::pin(async move { Ok(opened.await?) })
    }
}

/// The library has no way to ask for hidden files (`showHiddenFiles`), which only macOS and Linux hide in a dialog.
impl KeyFilePicker for Desktop {
    fn pick(&self) -> LocalBoxFuture<'static, Result<Option<String>, Failure>> {
        let chosen = self.link.ask::<Vec<String>>(WindowCall::PickPath(PickPath {
            folder: false,
            title: None,
            start: None,
            filter: None,
        }));
        Box::pin(async move { Ok(chosen.await?.into_iter().next()) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn desktop() -> Desktop {
        Desktop::new(
            WindowLink::new(Arc::new(kangentic_browser_pane::UnavailablePanes)).0,
            Pushes::default(),
            PageNumbers::default(),
        )
    }

    #[test]
    fn a_picture_is_decoded_made_smaller_and_written() {
        let mut png = Cursor::new(Vec::new());
        DynamicImage::new_rgba8(40, 20)
            .write_to(&mut png, ImageFormat::Png)
            .unwrap();
        let picture = desktop().decode(&png.into_inner());
        assert_eq!(picture.size(), (40.0, 20.0));
        let small = desktop().decode(&picture.resized(10.0, 5.0).to_png());
        assert_eq!(small.size(), (10.0, 5.0));
        let none = desktop().decode(b"no picture");
        assert!(none.is_empty() && none.to_png().is_empty());
    }

    #[test]
    fn a_key_cannot_be_tried_without_a_window() {
        let failure = desktop().register("Ctrl+K").unwrap_err();
        assert_eq!(failure.to_string(), "no window is open");
    }

    #[test]
    fn a_window_that_gets_the_focus_is_heard_once() {
        let desktop = desktop();
        let heard = Rc::new(RefCell::new(String::new()));
        let (once, returns) = (Rc::clone(&heard), Rc::clone(&heard));
        let window = desktop.main_window();
        window.once_focused(Box::new(move || once.borrow_mut().push_str("once ")));
        BadgeWindow::on_return(
            &window,
            Rc::new(move || returns.borrow_mut().push_str("back ")),
        );
        let focused = |focused| Standing {
            focused,
            ..Standing::default()
        };
        for (page, now) in [
            (Some(2), focused(true)),
            (None, focused(false)),
            (None, focused(true)),
            // It moved.
            (None, focused(true)),
            (None, focused(false)),
            (None, focused(true)),
        ] {
            desktop.stands(page, now);
        }
        assert_eq!(*heard.borrow(), "once back back ");
    }

    #[test]
    fn a_main_window_that_comes_back_is_opened_again() {
        let desktop = desktop();
        let opened = Rc::new(std::cell::Cell::new(0));
        let counted = Rc::clone(&opened);
        desktop.on_opened(Rc::new(move || counted.set(counted.get() + 1)));
        let now = Standing::default();
        desktop.stands(Some(2), now);
        assert_eq!(opened.get(), 0);
        desktop.stands(None, now);
        desktop.stands(None, now);
        assert_eq!(opened.get(), 1);
        desktop.happened(Some(2), Happened::Closed);
        desktop.stands(None, now);
        assert_eq!(opened.get(), 1);
        desktop.happened(None, Happened::Closed);
        desktop.stands(None, now);
        assert_eq!(opened.get(), 2);
    }
}
