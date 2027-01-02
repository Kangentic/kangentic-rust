//! Does what the core asks of the window's program (`window-link`): dialogs, the clipboard, notices, other
//! programs, and the windows themselves.

#[cfg(target_os = "linux")]
mod gtk_message_box;
#[cfg(windows)]
mod message_box;
mod system;

use kangentic_core::stop_core;
pub use system::let_another_program_come_to_the_front;

use std::io::Cursor;
use std::process::Command;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use arboard::{Clipboard, ImageData};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use global_hotkey::GlobalHotKeyManager;
use global_hotkey::hotkey::HotKey;
use image::{ImageFormat, RgbaImage};
use kangentic_core_link::Topic;
use rfd::AsyncFileDialog;
#[cfg(target_os = "macos")]
use rfd::{AsyncMessageDialog, MessageButtons, MessageDialogResult, MessageLevel};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tauri::window::{ProgressBarState, ProgressBarStatus};
use tokio::sync::oneshot;

#[cfg(all(windows, feature = "devtools"))]
pub use self::system::{end_menu, is_in_front};

use crate::command::{LIKE_A_PERSON, WAITING_WINDOW};
use crate::place::original_program;
use crate::window::displays::{desks, place_of_window, put_at};
use crate::window::pages::{Pages, color};
use crate::window::shell::{
    AppHandle, Manager, State, Theme, UserAttentionType, Webview, WebviewWindow,
};
use kangentic_window_link::{
    KeepOneReady, OpenAsks, PickPath, ShownMessage, Standing, WindowAct, WindowAnswer, WindowAsk,
    WindowAsks, WindowCall,
};

type Error = Box<dyn std::error::Error + Send + Sync>;
type Done = Result<Value, Error>;

/// The program that a new start opens. A version in the home folder is opened by its package, which picks the version.
fn program_to_open() -> std::io::Result<std::path::PathBuf> {
    let program = original_program()?;
    #[cfg(target_os = "linux")]
    if let Some(package) = crate::window::home_versions()
        .and_then(|root| kangentic_updates::home::package_of(&program, &root))
    {
        return Ok(package);
    }
    Ok(program)
}

/// `setProgressBar(progress)`
fn bar_of(progress: f64) -> ProgressBarState {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "it is from 0 to 1 here"
    )]
    let percent = || (progress * 100.0) as u64;
    let (status, progress) = match progress {
        gone if gone < 0.0 => (ProgressBarStatus::None, None),
        unknown if unknown > 1.0 => (ProgressBarStatus::Indeterminate, None),
        _ => (ProgressBarStatus::Normal, Some(percent())),
    };
    ProgressBarState {
        status: Some(status),
        progress,
    }
}

/// What the text of an update holds.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
enum Heard {
    Whole { state: OpenAsks },
    Change { change: WindowAsk },
}

#[derive(Default)]
struct Seen {
    /// The core that asked last.
    run: String,
    /// The last question that was taken up.
    last: u64,
}

/// Kept, because on Linux what was copied is gone with it.
#[derive(Default)]
pub struct KeptClipboard(Mutex<Option<Clipboard>>);

impl KeptClipboard {
    fn with<T>(
        &self,
        work: impl FnOnce(&mut Clipboard) -> Result<T, arboard::Error>,
    ) -> Result<T, arboard::Error> {
        let mut kept = held(&self.0);
        let clipboard = match kept.take() {
            Some(clipboard) => clipboard,
            None => Clipboard::new()?,
        };
        work(kept.insert(clipboard))
    }

    /// The files that were copied. None when something else was.
    pub fn files(&self) -> Vec<std::path::PathBuf> {
        self.with(|clipboard| clipboard.get().file_list())
            .unwrap_or_default()
    }

    /// Empty when something else was copied, as in a page of Chromium.
    #[cfg(webkit)]
    pub fn read_text(&self) -> String {
        self.with(Clipboard::get_text).unwrap_or_default()
    }

    #[cfg(webkit)]
    pub fn write_text(&self, text: String) -> Result<(), arboard::Error> {
        self.with(|clipboard| clipboard.set_text(text))
    }

    /// The bytes of a PNG or a JPEG file.
    pub fn write_picture(&self, file: &[u8]) -> Result<(), Error> {
        let picture = image::load_from_memory(file)?.into_rgba8();
        let (width, height) = (picture.width() as usize, picture.height() as usize);
        let picture = ImageData {
            width,
            height,
            bytes: picture.into_raw().into(),
        };
        Ok(self.with(|clipboard| clipboard.set_image(picture))?)
    }
}

struct WindowCalls {
    app: AppHandle,
    pages: Arc<Pages>,
    seen: Mutex<Seen>,
    /// Whose notices they are.
    app_id: &'static str,
    /// Asks each core for the next window.
    next: Option<KeepOneReady>,
}

/// Starts to answer the core, for as long as this program runs.
pub fn answer_the_core(
    window: &WebviewWindow,
    pages: &Arc<Pages>,
    app_id: &'static str,
    next: Option<KeepOneReady>,
) {
    let calls = Arc::new(WindowCalls {
        app: window.app_handle().clone(),
        pages: Arc::clone(pages),
        seen: Mutex::default(),
        app_id,
        next,
    });
    let (of_events, own) = (Arc::clone(pages), window.clone());
    window.on_window_event(move |event| of_events.say_event(None, &own, event));
    let hear = Box::new(move |update: String| calls.hear(&update));
    pages
        .main
        .core
        .follow_always(WindowAsks::NAME.to_owned(), hear);
}

/// Nothing under these locks can be left half written, so a poisoned one is still good.
fn held<T>(lock: &Mutex<T>) -> MutexGuard<'_, T> {
    lock.lock().unwrap_or_else(PoisonError::into_inner)
}

impl WindowCalls {
    fn hear(self: &Arc<Self>, update: &str) {
        match serde_json::from_str(update) {
            Ok(Heard::Whole { state }) => {
                {
                    let mut seen = held(&self.seen);
                    if seen.run != state.run {
                        // The windows of a core that is gone mean nothing to this one.
                        self.pages.destroy_beside(&self.app);
                        if let Some(panes) = self.pages.panes.get() {
                            panes.core_gone();
                        }
                        *seen = Seen {
                            run: state.run,
                            last: 0,
                        };
                    }
                }
                if let Ok(window) = self.window(None) {
                    self.pages.say_how_it_stands(None, &window);
                }
                if let Some(next) = &self.next {
                    self.pages.say(next);
                }
                for ask in state.waiting {
                    self.take_up(ask);
                }
            }
            Ok(Heard::Change { change }) => self.take_up(change),
            Err(error) => eprintln!("kangentic-app: cannot read what the core asks: {error}"),
        }
    }

    /// Does what has to keep its order at once, and goes on with the rest beside it.
    fn take_up(self: &Arc<Self>, ask: WindowAsk) {
        {
            let mut seen = held(&self.seen);
            if ask.id <= seen.last {
                return;
            }
            seen.last = ask.id;
        }
        let WindowAsk { id, call } = ask;
        let calls = Arc::clone(self);
        match call {
            WindowCall::Pane(asked) => {
                let panes = self
                    .pages
                    .panes
                    .get()
                    .ok_or_else(|| "this window has no panes".into());
                let taken = panes.map(|panes| panes.take(asked));
                self.answer(id, taken.and_then(json));
            }
            WindowCall::WriteText(text) => self.answer(id, self.write_text(text)),
            WindowCall::OnWindow { page, act } => self.answer(id, self.act(page, act)),
            WindowCall::OpenWindow(new) => {
                let run = held(&self.seen).run.clone();
                let made = self.pages.open(&self.app, run, new);
                self.answer(id, made.and_then(json));
            }
            WindowCall::SetTitle { page, title } => {
                self.change(id, page, |window| Ok(window.set_title(&title)?))
            }
            WindowCall::SetBackground { page, color: name } => self.change(id, page, |window| {
                Ok(window.set_background_color(Some(color(&name)))?)
            }),
            WindowCall::SetPlace { page, place } => {
                self.change(id, page, |window| Ok(put_at(window, place)?));
            }
            WindowCall::SetProgress { page, progress } => {
                let window = self.window(page);
                let drawn =
                    window.and_then(|window| Ok(window.set_progress_bar(bar_of(progress))?));
                self.answer(id, drawn.and_then(json));
            }
            WindowCall::Displays => {
                let desks = desks(&self.app).map_err(Error::from);
                self.answer(id, desks.and_then(json));
            }
            WindowCall::SetBadge(count) => self.answer(id, self.set_badge(count)),
            WindowCall::SetOverlay(overlay) => {
                self.answer(id, self.set_overlay(overlay.picture.as_deref()));
            }
            WindowCall::ReadPicture => self.beside(id, move || calls.read_picture()),
            WindowCall::WritePicture(png) => self.beside(id, move || calls.write_picture(&png)),
            WindowCall::OpenPath(path) => self.beside(id, move || {
                let failed = opener::open(path).err();
                json(failed.map(|error| error.to_string()).unwrap_or_default())
            }),
            WindowCall::RevealPath(path) => self.beside(id, move || json(opener::reveal(path)?)),
            WindowCall::OpenLink(url) => self.beside(id, move || json(opener::open(url)?)),
            WindowCall::StartAgain => {
                self.answer(id, json(()));
                self.pages
                    .main
                    .runtime
                    .spawn(async move { calls.start_again().await });
            }
            WindowCall::SessionEnds => {
                self.answer(id, json(()));
                self.pages.main.core.end();
            }
            #[cfg(feature = "devtools")]
            WindowCall::CloseMenu => {
                self.answer(id, crate::window::menu::close_open_menu().and_then(json))
            }
            waits => {
                self.pages.main.runtime.spawn(async move {
                    let done = calls.wait_for(waits).await;
                    calls.answer(id, done);
                });
            }
        }
    }

    /// Runs what may take a while on a thread of its own.
    fn beside(self: &Arc<Self>, id: u64, work: impl FnOnce() -> Done + Send + 'static) {
        let calls = Arc::clone(self);
        self.pages
            .main
            .runtime
            .spawn_blocking(move || calls.answer(id, work()));
    }

    async fn wait_for(&self, call: WindowCall) -> Done {
        match call {
            WindowCall::PickPath(pick) => json(self.pick(pick).await?),
            WindowCall::ShowMessage(message) => {
                let window = self.window(message.page)?;
                json(show_message(&self.app, window, message).await?)
            }
            WindowCall::ShowNotice(notice) => json(system::show_notice(notice, self.app_id).await?),
            WindowCall::TryKeys(keys) => json(on_main(&self.app, move || try_keys(&keys)).await??),
            WindowCall::RunScript { page, script } => self.run_script(page, script).await,
            WindowCall::Capture { page, place } => {
                let jpeg = system::capture(&self.window(page)?, place).await?;
                json(jpeg)
            }
            other => Err(format!("{other:?} is done at once").into()),
        }
    }

    fn answer(&self, id: u64, done: Done) {
        let answer = done.map_err(|error| error.to_string());
        self.pages.say(&WindowAnswer { id, answer });
    }

    /// Changes a window beside the main one.
    fn change(&self, id: u64, page: u32, change: impl FnOnce(&WebviewWindow) -> Result<(), Error>) {
        let changed = self.window(Some(page)).and_then(|window| change(&window));
        self.answer(id, changed.and_then(json));
    }

    fn window(&self, page: Option<u32>) -> Result<WebviewWindow, Error> {
        self.pages.window(&self.app, page)
    }

    async fn pick(&self, pick: PickPath) -> Result<Vec<String>, Error> {
        let window = self.window(None)?;
        // macOS makes a dialog on that thread alone.
        let choosing = on_main(&self.app, move || choose(&window, pick)).await?;
        let chosen = choosing.await;
        Ok(chosen
            .map(|file| file.path().to_string_lossy().into_owned())
            .into_iter()
            .collect())
    }

    /// The core ends and its databases are closed before the next one looks for them.
    async fn start_again(&self) {
        // From here on this window looks for no core, and so it starts none.
        self.pages.main.core.end();
        if let Err(error) = stop_core(&self.pages.main.guard).await {
            eprintln!("kangentic-app: {error}");
        }
        // A window that has waited runs from the core's program and has a word of its own. Only one that was opened as a
        // person does it leaves another one waiting, and for a person that word changes nothing.
        let started = program_to_open().and_then(|program| {
            let mut again = Command::new(program);
            again.args(std::env::args_os().skip(1).map(|argument| {
                if argument == WAITING_WINDOW {
                    LIKE_A_PERSON.into()
                } else {
                    argument
                }
            }));
            again.spawn()
        });
        if let Err(error) = started {
            eprintln!("kangentic-app: cannot start again: {error}");
        }
        self.app.exit(0);
    }

    fn write_text(&self, text: String) -> Done {
        self.clipboard()
            .with(|clipboard| clipboard.set_text(text))?;
        json(())
    }

    fn write_picture(&self, png: &str) -> Done {
        self.clipboard().write_picture(&STANDARD.decode(png)?)?;
        json(())
    }

    fn read_picture(&self) -> Done {
        let picture = match self.clipboard().with(Clipboard::get_image) {
            Ok(picture) => picture,
            Err(arboard::Error::ContentNotAvailable) => return Ok(Value::Null),
            Err(error) => return Err(error.into()),
        };
        let (width, height) = (
            u32::try_from(picture.width)?,
            u32::try_from(picture.height)?,
        );
        let picture = RgbaImage::from_raw(width, height, picture.bytes.into_owned())
            .ok_or("the clipboard's picture has too few pixels")?;
        let mut png = Cursor::new(Vec::new());
        picture.write_to(&mut png, ImageFormat::Png)?;
        json(STANDARD.encode(png.into_inner()))
    }

    fn clipboard(&self) -> State<'_, KeptClipboard> {
        self.app.state()
    }

    fn act(&self, page: Option<u32>, act: WindowAct) -> Done {
        // Only the core asks for it of the main window, when the app quits. The program would stay in the Dock, and it does
        // so without a window too.
        #[cfg(target_os = "macos")]
        if page.is_none() && act == WindowAct::Destroy {
            if let Ok(window) = self.window(page) {
                window.destroy()?;
            }
            self.app.exit(0);
            return json(());
        }
        let window = self.window(page)?;
        if let Some(page) = page
            && self.pages.act_beside(&window, page, act)?
        {
            return json(());
        }
        let is_unfocused = self.pages.is_unfocused(&self.app);
        match act {
            WindowAct::Minimize => window.minimize(),
            WindowAct::Maximize => window.maximize(),
            WindowAct::Unmaximize => window.unmaximize(),
            // The program in front keeps the keyboard, here and in the next two.
            WindowAct::Restore if is_unfocused => quietly(&window, |window| window.unminimize()),
            WindowAct::Show if is_unfocused => quietly(&window, |window| window.show()),
            WindowAct::Focus if is_unfocused => Ok(()),
            WindowAct::Restore => window.unminimize(),
            WindowAct::Show | WindowAct::ShowInactive | WindowAct::ShowMinimized => window.show(),
            WindowAct::Focus => window.set_focus(),
            WindowAct::Close => window.close(),
            WindowAct::Destroy => window.destroy(),
            WindowAct::Reload => window.reload(),
            WindowAct::Flash => window.request_user_attention(Some(UserAttentionType::Critical)),
            WindowAct::StopFlashing => window.request_user_attention(None),
            WindowAct::LeaveFullScreen => window.set_fullscreen(false),
            WindowAct::FocusPage => AsRef::<Webview>::as_ref(&window).set_focus(),
        }?;
        json(())
    }

    fn set_badge(&self, count: u32) -> Done {
        let count = (count > 0).then(|| i64::from(count));
        self.window(None)?.set_badge_count(count)?;
        json(true)
    }

    #[cfg(windows)]
    fn set_overlay(&self, picture: Option<&str>) -> Done {
        let icon = picture.map(|address| {
            let (_, png) = address.split_once(',').ok_or("the badge is no picture")?;
            let picture = image::load_from_memory(&STANDARD.decode(png)?)?.into_rgba8();
            let (width, height) = picture.dimensions();
            Ok::<_, Error>(tauri::image::Image::new_owned(
                picture.into_raw(),
                width,
                height,
            ))
        });
        self.window(None)?.set_overlay_icon(icon.transpose()?)?;
        json(())
    }

    #[cfg(not(windows))]
    fn set_overlay(&self, _picture: Option<&str>) -> Done {
        Err("only the taskbar of Windows shows a picture".into())
    }

    /// What the script gives, or what its promise ends with.
    #[cfg(own_browser)]
    async fn run_script(&self, page: Option<u32>, script: String) -> Done {
        crate::window::own_browser::run_script(&self.window(page)?, script).await
    }

    /// What the script gives, or what its promise ends with.
    #[cfg(webkit)]
    async fn run_script(&self, page: Option<u32>, script: String) -> Done {
        let window = self.window(page)?;
        let (tell, told) = oneshot::channel();
        let tell = Mutex::new(Some(tell));
        window.eval_with_callback(script, move |answer| {
            if let Some(tell) = held(&tell).take() {
                // Fails only when the core waits no longer.
                let _ = tell.send(answer);
            }
        })?;
        Ok(serde_json::from_str(&told.await?)?)
    }
}

/// Runs something on the thread that has the windows.
async fn on_main<T: Send + 'static>(
    app: &AppHandle,
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, Error> {
    let (tell, told) = oneshot::channel();
    app.run_on_main_thread(move || drop(tell.send(work())))?;
    Ok(told.await?)
}

/// Shows it over this window, whatever page it names. Gives the button that was pressed.
#[cfg_attr(
    windows,
    expect(unused_variables, reason = "Windows shows it from any thread")
)]
pub async fn show_message(
    app: &AppHandle,
    window: WebviewWindow,
    message: ShownMessage,
) -> Result<usize, Error> {
    #[cfg(windows)]
    {
        let parent = window.hwnd()?.0 as isize;
        let showing =
            tokio::task::spawn_blocking(move || message_box::show(Some(parent), &message));
        Ok(showing.await??)
    }
    #[cfg(target_os = "linux")]
    {
        let (tell, told) = oneshot::channel();
        let over = window.clone();
        window.set_enabled(false)?;
        let pages = app.try_state::<Arc<Pages>>();
        let panes = pages.as_ref().and_then(|pages| pages.panes.get());
        if let Some(panes) = panes {
            panes.rest(window.label(), true);
        }
        let shown = app.run_on_main_thread(move || {
            if let Ok(over) = over.gtk_window() {
                gtk_message_box::show(&over, message, move |button| {
                    let _ = tell.send(button);
                });
            }
        });
        let pressed = told.await;
        if let Some(panes) = panes {
            panes.rest(window.label(), false);
        }
        // Fails only when the window is gone, and the box with it.
        let _ = window.set_enabled(true);
        shown?;
        Ok(pressed?)
    }
    #[cfg(target_os = "macos")]
    {
        let last = message.buttons.last().cloned();
        let showing = on_main(app, move || message_box(&window, message)).await?;
        Ok(match showing.await {
            // Escape presses the last one.
            MessageDialogResult::Cancel | MessageDialogResult::No => 1,
            MessageDialogResult::Custom(name) if Some(&name) == last.as_ref() => 1,
            _ => 0,
        })
    }
}

fn json(value: impl Serialize) -> Done {
    Ok(serde_json::to_value(value)?)
}

#[cfg(target_os = "macos")]
fn message_box(
    window: &WebviewWindow,
    message: ShownMessage,
) -> std::pin::Pin<Box<dyn Future<Output = MessageDialogResult> + Send>> {
    let buttons = match <[String; 2]>::try_from(message.buttons) {
        Ok([yes, no]) => MessageButtons::OkCancelCustom(yes, no),
        Err(_) => MessageButtons::Ok,
    };
    let level = if message.is_error {
        MessageLevel::Error
    } else {
        MessageLevel::Warning
    };
    let shown = AsyncMessageDialog::new()
        .set_parent(window)
        .set_level(level)
        .set_title(message.title)
        .set_description(format!("{}\n\n{}", message.message, message.detail))
        .set_buttons(buttons);
    Box::pin(shown.show())
}

fn choose(
    window: &WebviewWindow,
    pick: PickPath,
) -> std::pin::Pin<Box<dyn Future<Output = Option<rfd::FileHandle>> + Send>> {
    let mut dialog = AsyncFileDialog::new().set_parent(window);
    if let Some(title) = pick.title {
        dialog = dialog.set_title(title);
    }
    if let Some(start) = pick.start {
        dialog = dialog.set_directory(start);
    }
    if let Some((name, endings)) = pick.filter {
        dialog = dialog.add_filter(name, &endings);
    }
    if pick.folder {
        Box::pin(dialog.pick_folder())
    } else {
        Box::pin(dialog.pick_file())
    }
}

/// Takes each of the keys and gives them back.
fn try_keys(keys: &[String]) -> Result<Vec<Option<bool>>, Error> {
    let manager = GlobalHotKeyManager::new()?;
    Ok(keys
        .iter()
        .map(|keys| try_key(&manager, keys).ok())
        .collect())
}

/// Whether they were free.
fn try_key(manager: &GlobalHotKeyManager, keys: &str) -> Result<bool, Error> {
    let keys: HotKey = keys.parse()?;
    match manager.register(keys) {
        Ok(()) => {
            manager.unregister(keys)?;
            Ok(true)
        }
        Err(global_hotkey::Error::AlreadyRegistered(_)) => Ok(false),
        Err(error) => Err(error.into()),
    }
}

pub fn standing(window: &WebviewWindow) -> tauri::Result<Standing> {
    let (content, scale) = (window.inner_size()?, window.scale_factor()?);
    Ok(Standing {
        focused: window.is_focused()?,
        minimized: window.is_minimized()?,
        maximized: window.is_maximized()?,
        bounds: place_of_window(window)?,
        dark: window.theme()? == Theme::Dark,
        scale,
        content: (
            f64::from(content.width) / scale,
            f64::from(content.height) / scale,
        ),
        full_screen: window.is_fullscreen()?,
    })
}

/// Shows a window, and the program in front keeps the keyboard.
pub fn show_without_focus(
    window: &WebviewWindow,
    maximize: bool,
    minimize: bool,
) -> tauri::Result<()> {
    quietly(window, move |window| {
        if maximize {
            window.maximize()?;
        }
        if minimize {
            window.minimize()?;
        }
        window.show()
    })
}

/// Does something that would give the window the keyboard, without that.
fn quietly(
    window: &WebviewWindow,
    act: impl FnOnce(&WebviewWindow) -> tauri::Result<()> + Send + 'static,
) -> tauri::Result<()> {
    let shown = window.clone();
    window.run_on_main_thread(move || {
        if let Err(error) = system::keeping_the_keyboard(&shown, || act(&shown)) {
            eprintln!("kangentic-app: a window was not shown: {error}");
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_the_link_passes_on() {
        let change = r#"{"change":{"revision":4,"change":{"id":7,"call":{"do":"readPicture"}}}}"#;
        let Heard::Change { change } = serde_json::from_str(change).unwrap() else {
            panic!("it is one question");
        };
        assert_eq!((change.id, change.call), (7, WindowCall::ReadPicture));
        let whole = r#"{"whole":{"revision":0,"state":{"run":"a","waiting":[]}}}"#;
        let whole = serde_json::from_str(whole).unwrap();
        assert!(matches!(whole, Heard::Whole { state } if state.run == "a"));
    }
}
