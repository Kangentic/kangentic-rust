//! Does what the core asks of the window's program (`window_messages.rs`): dialogs, the clipboard, notices, other
//! programs, and the windows themselves.

mod system;

use std::io::Cursor;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use arboard::{Clipboard, ImageData};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use global_hotkey::GlobalHotKeyManager;
use global_hotkey::hotkey::HotKey;
use image::{ImageFormat, RgbaImage};
use kangentic_core_link::{Request, Topic};
use rfd::AsyncFileDialog;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tauri::{AppHandle, Manager, UserAttentionType, WebviewWindow, WindowEvent};
use tokio::sync::oneshot;

use crate::window::{Behind, MAIN};
use crate::window_messages::{
    OpenAsks, PickPath, Place, Standing, WindowAct, WindowAnswer, WindowAsk, WindowAsks, WindowCall,
    WindowStands,
};

type Error = Box<dyn std::error::Error + Send + Sync>;
type Done = Result<Value, Error>;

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

struct WindowCalls {
    app: AppHandle,
    behind: Arc<Behind>,
    seen: Mutex<Seen>,
    /// Kept, because on Linux what was copied is gone with it.
    clipboard: Mutex<Option<Clipboard>>,
    /// Whose notices they are.
    app_id: &'static str,
}

/// Starts to answer the core, for as long as this program runs.
pub fn answer_the_core(window: &WebviewWindow, behind: &Arc<Behind>, app_id: &'static str) {
    let calls = Arc::new(WindowCalls {
        app: window.app_handle().clone(),
        behind: Arc::clone(behind),
        seen: Mutex::default(),
        clipboard: Mutex::default(),
        app_id,
    });
    let of_events = Arc::clone(&calls);
    window.on_window_event(move |event| {
        if matches!(
            event,
            WindowEvent::Focused(_) | WindowEvent::Moved(_) | WindowEvent::Resized(_)
        ) {
            of_events.say_how_it_stands();
        }
    });
    let hear = Box::new(move |update: String| calls.hear(&update));
    behind.core.follow_always(WindowAsks::NAME.to_owned(), hear);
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
                        *seen = Seen {
                            run: state.run,
                            last: 0,
                        };
                    }
                }
                self.say_how_it_stands();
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
            WindowCall::WriteText(text) => self.answer(id, self.write_text(text)),
            WindowCall::OnWindow { page, act } => self.answer(id, self.act(page, act)),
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
            waits => {
                self.behind.runtime.spawn(async move {
                    let done = calls.wait_for(waits).await;
                    calls.answer(id, done);
                });
            }
        }
    }

    /// Runs what may take a while on a thread of its own.
    fn beside(self: &Arc<Self>, id: u64, work: impl FnOnce() -> Done + Send + 'static) {
        let calls = Arc::clone(self);
        self.behind
            .runtime
            .spawn_blocking(move || calls.answer(id, work()));
    }

    async fn wait_for(&self, call: WindowCall) -> Done {
        match call {
            WindowCall::PickPath(pick) => json(self.pick(pick).await?),
            WindowCall::ShowNotice(notice) => json(system::show_notice(notice, self.app_id).await?),
            WindowCall::TryKeys(keys) => json(self.on_main(move || try_keys(&keys)).await??),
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
        self.say(&WindowAnswer { id, answer });
    }

    /// Tells the core. It is on its way when this returns.
    fn say<R: Request + Serialize>(&self, message: &R) {
        match serde_json::to_string(message) {
            // Its answer says nothing.
            Ok(params) => drop(self.behind.core.request(R::NAME.to_owned(), params)),
            Err(error) => eprintln!("kangentic-app: cannot tell the core {}: {error}", R::NAME),
        }
    }

    fn say_how_it_stands(&self) {
        let Ok(window) = self.window(None) else { return };
        match standing(&window) {
            Ok(now) => self.say(&WindowStands { page: None, now }),
            // It is closing.
            Err(error) => eprintln!("kangentic-app: the window does not say how it stands: {error}"),
        }
    }

    /// No other window is opened yet.
    fn window(&self, page: Option<u32>) -> Result<WebviewWindow, Error> {
        let window = page.is_none().then(|| self.app.get_webview_window(MAIN));
        window.flatten().ok_or_else(|| "that window is not open".into())
    }

    /// Runs something on the thread that has the windows.
    async fn on_main<T: Send + 'static>(
        &self,
        work: impl FnOnce() -> T + Send + 'static,
    ) -> Result<T, Error> {
        let (tell, told) = oneshot::channel();
        self.app.run_on_main_thread(move || drop(tell.send(work())))?;
        Ok(told.await?)
    }

    async fn pick(&self, pick: PickPath) -> Result<Vec<String>, Error> {
        let window = self.window(None)?;
        // macOS makes a dialog on that thread alone.
        let choosing = self.on_main(move || choose(&window, pick)).await?;
        let chosen = choosing.await;
        Ok(chosen
            .map(|file| file.path().to_string_lossy().into_owned())
            .into_iter()
            .collect())
    }

    fn write_text(&self, text: String) -> Done {
        self.with_clipboard(|clipboard| clipboard.set_text(text))?;
        json(())
    }

    fn write_picture(&self, png: &str) -> Done {
        let picture = image::load_from_memory(&STANDARD.decode(png)?)?.into_rgba8();
        let (width, height) = (picture.width() as usize, picture.height() as usize);
        let picture = ImageData {
            width,
            height,
            bytes: picture.into_raw().into(),
        };
        self.with_clipboard(|clipboard| clipboard.set_image(picture))?;
        json(())
    }

    fn read_picture(&self) -> Done {
        let picture = match self.with_clipboard(Clipboard::get_image) {
            Ok(picture) => picture,
            Err(arboard::Error::ContentNotAvailable) => return Ok(Value::Null),
            Err(error) => return Err(error.into()),
        };
        let (width, height) = (u32::try_from(picture.width)?, u32::try_from(picture.height)?);
        let picture = RgbaImage::from_raw(width, height, picture.bytes.into_owned())
            .ok_or("the clipboard's picture has too few pixels")?;
        let mut png = Cursor::new(Vec::new());
        picture.write_to(&mut png, ImageFormat::Png)?;
        json(STANDARD.encode(png.into_inner()))
    }

    fn with_clipboard<T>(
        &self,
        work: impl FnOnce(&mut Clipboard) -> Result<T, arboard::Error>,
    ) -> Result<T, arboard::Error> {
        let mut kept = held(&self.clipboard);
        let clipboard = match kept.take() {
            Some(clipboard) => clipboard,
            None => Clipboard::new()?,
        };
        work(kept.insert(clipboard))
    }

    fn act(&self, page: Option<u32>, act: WindowAct) -> Done {
        let window = self.window(page)?;
        match act {
            WindowAct::Minimize => window.minimize(),
            WindowAct::Maximize => window.maximize(),
            WindowAct::Unmaximize => window.unmaximize(),
            WindowAct::Restore => window.unminimize(),
            WindowAct::Show => window.show(),
            WindowAct::Focus => window.set_focus(),
            WindowAct::Close => window.close(),
            WindowAct::Flash => window.request_user_attention(Some(UserAttentionType::Critical)),
            WindowAct::StopFlashing => window.request_user_attention(None),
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
            Ok::<_, Error>(tauri::image::Image::new_owned(picture.into_raw(), width, height))
        });
        self.window(None)?.set_overlay_icon(icon.transpose()?)?;
        json(())
    }

    #[cfg(not(windows))]
    fn set_overlay(&self, _picture: Option<&str>) -> Done {
        Err("only the taskbar of Windows shows a picture".into())
    }

    /// What the script gives, or what its promise ends with.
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

fn json(value: impl Serialize) -> Done {
    Ok(serde_json::to_value(value)?)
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

/// Takes the keys and gives them back. Whether they were free.
fn try_keys(keys: &str) -> Result<bool, Error> {
    let keys: HotKey = keys.parse()?;
    let manager = GlobalHotKeyManager::new()?;
    match manager.register(keys) {
        Ok(()) => {
            manager.unregister(keys)?;
            Ok(true)
        }
        Err(global_hotkey::Error::AlreadyRegistered(_)) => Ok(false),
        Err(error) => Err(error.into()),
    }
}

fn standing(window: &WebviewWindow) -> tauri::Result<Standing> {
    let scale = window.scale_factor()?;
    let place = window.outer_position()?.to_logical::<f64>(scale);
    let size = window.outer_size()?.to_logical::<f64>(scale);
    Ok(Standing {
        focused: window.is_focused()?,
        minimized: window.is_minimized()?,
        maximized: window.is_maximized()?,
        bounds: Place {
            x: place.x,
            y: place.y,
            width: size.width,
            height: size.height,
        },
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
