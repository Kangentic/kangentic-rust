//! Real files of each format in a pane: do picture and sound arrive, and does moving to another place work. Run by hand:
//!
//! ```text
//! node scripts/port-chromium/media.mjs <folder>
//! cargo build -p kangentic-chromium-pane --features engine
//! cargo run -p kangentic-chromium-pane --features engine --example chromium_media_check -- <folder> [<folder for pictures>]
//! ```
//!
//! The page does the asking and prints one line for each file. A file passes when it plays, or lacks just what `expected`
//! says that Chromium lacks. With a folder for pictures each file is also shown as a person sees it: in a page, and with
//! its address opened by itself.
//!
//! With the word `serve` after the folder no window opens. The program says its address and waits until its input ends, so
//! another browser can open the same page: `scripts/port-chromium/media-electron.cjs` does.
//!
//! No tone comes out of the speakers: the page turns it off behind the place where it measures it.
//!
//! What it showed: this Chromium plays no H.264, H.265 or AAC. Electron plays H.264 and AAC, and of H.265 it
//! played the sound alone where no graphics card decodes it.

#[path = "../shared/app_window.rs"]
mod app_window;
mod files;

use std::error::Error;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use kangentic_browser_pane::{
    DialogAnswer, DialogRequest, DownloadRequest, KeyPress, NavigationRequest, Pane, PaneClient,
    PaneEvent, PaneSetup, PermissionRequest, Place, PopupRequest, ProfileName, Rect,
};
use kangentic_chromium_pane::{chromium_panes_with, end_with_app};
use kangentic_run_guard::RunGuard;
use serde_json::{Value, json};
use tauri::test::{mock_context, noop_assets};
use tauri::webview::PageLoadEvent;
use tauri::{Manager, RunEvent, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

use app_window::{AppThread, handle_of, helper_program};

type Outcome<T = ()> = Result<T, Box<dyn Error + Send + Sync>>;

const LIMIT: Duration = Duration::from_secs(20);
/// All files. One that hangs gives up by itself after a few of the page's own limits.
const ALL: Duration = Duration::from_secs(240);

fn main() -> ExitCode {
    match run() {
        Ok(0) => ExitCode::SUCCESS,
        Ok(_) => ExitCode::FAILURE,
        Err(error) => {
            println!("could not start: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Outcome<i32> {
    let mut words = std::env::args().skip(1);
    let folder = PathBuf::from(words.next().ok_or("name the folder with the files")?);
    let names = files::names(&folder)?;
    let address = files::serve(folder)?;
    let pictures = words.next();
    if pictures.as_deref() == Some("serve") {
        println!("{address}");
        std::io::copy(&mut std::io::stdin(), &mut std::io::sink())?;
        return Ok(0);
    }
    let asked = Asked {
        address,
        names,
        pictures: pictures.map(PathBuf::from),
    };
    let own = tempfile::tempdir()?;
    let data = RunGuard::new(own.path())?.data_dir().to_owned();
    let app = tauri::Builder::default()
        .setup(move |app| {
            let has_started = AtomicBool::new(false);
            // The page itself, which does nothing until it is asked. An empty one never says that it has loaded.
            WebviewWindowBuilder::new(app, "main", WebviewUrl::External(asked.address.parse()?))
                .title("Media check, closes itself")
                .inner_size(640.0, 420.0)
                .position(40.0, 40.0)
                .focused(false)
                // Not even a click brings it to the front.
                .focusable(false)
                .data_directory(data.join("app"))
                .on_page_load(move |window, load| {
                    if load.event() == PageLoadEvent::Finished
                        && !has_started.swap(true, Ordering::SeqCst)
                    {
                        let (asked, data) = (asked.clone(), data.clone());
                        thread::spawn(move || {
                            let failed = check(&window, &asked, &data).unwrap_or_else(|error| {
                                println!("FAILED  stopped early: {error}");
                                1
                            });
                            println!(
                                "{}",
                                if failed == 0 {
                                    "every check passed"
                                } else {
                                    "a check failed"
                                }
                            );
                            window.app_handle().exit(i32::from(failed != 0));
                        });
                    }
                })
                .build()?;
            Ok(())
        })
        .build(mock_context(noop_assets()))?;
    Ok(app.run_return(|_, event| {
        if matches!(event, RunEvent::Exit) {
            end_with_app();
        }
    }))
}

#[derive(Clone)]
struct Asked {
    address: String,
    names: Vec<String>,
    pictures: Option<PathBuf>,
}

/// Whether the picture and the sound of a file arrive. The framework's project leaves H.264, H.265 and AAC out, and
/// Chromium itself no longer has Theora.
fn expected(name: &str) -> (bool, bool) {
    let has = |format| name.contains(format);
    let picture = !(has("h264") || has("h265") || has("theora"));
    (picture, !has("aac"))
}

fn check(window: &WebviewWindow, asked: &Asked, data: &Path) -> Outcome<usize> {
    let helper = helper_program()?;
    let thread = Arc::new(AppThread(window.app_handle().clone()));
    let panes = chromium_panes_with(thread, data.join("panes"), helper, false);
    let (says, said) = mpsc::channel();
    let setup = PaneSetup {
        place: Place {
            window: handle_of(window)?,
            bounds: Rect::new(20, 20, 400, 300),
            is_shown: true,
        },
        client: Arc::new(Client(says)),
        user_agent: None,
        start_scripts: Vec::new(),
        shows_dialogs: false,
    };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()?;
    let answers = runtime.block_on(async {
        let pane = tokio::time::timeout(LIMIT, panes.create(&ProfileName::from_jar("kng-media")?, setup)).await??;
        pane.navigate(&asked.address).await?;
        let first = said.recv_timeout(LIMIT)?;
        if first != LOADED {
            return Err(format!("the page did not load: {first}").into());
        }
        let all = json!({"expression": "checkAll()", "returnByValue": true, "awaitPromise": true, "userGesture": true});
        let answer: Value = tokio::time::timeout(ALL, pane.send(None, "Runtime.evaluate", all)).await??;
        if let Some(folder) = &asked.pictures {
            std::fs::create_dir_all(folder)?;
            for name in &asked.names {
                look(&*pane, &said, &asked.address, name, folder).await?;
            }
        }
        drop(pane);
        tokio::time::timeout(LIMIT, panes.shut_down()).await??;
        Ok::<_, Box<dyn Error + Send + Sync>>(answer["result"]["value"].clone())
    })?;
    let answers = answers.as_array().ok_or("the page gave no answers")?;
    let mut failed = 0;
    for name in &asked.names {
        if !answers.iter().any(|answer| answer["name"] == name.as_str()) {
            failed += 1;
            println!("FAILED  no answer for {name}");
        }
    }
    for answer in answers {
        let verdict = match answer["name"].as_str().map(expected) {
            None => "note  ",
            // A file with sound alone says nothing of a picture.
            Some((picture, sound))
                if answer["picture"]
                    .as_bool()
                    .is_none_or(|found| found == picture)
                    && answer["sound"].as_bool() == Some(sound) =>
            {
                "ok    "
            }
            Some(_) => {
                failed += 1;
                "FAILED"
            }
        };
        println!("{verdict}  {answer}");
    }
    // Without a file nothing was checked.
    Ok(if asked.names.is_empty() { 1 } else { failed })
}

/// Takes a picture of the file in a page, and of what comes when somebody opens its address.
async fn look(
    pane: &dyn Pane,
    said: &mpsc::Receiver<String>,
    address: &str,
    name: &str,
    folder: &Path,
) -> Outcome {
    for (path, picture) in [
        (format!("look/{name}"), format!("{name}.png")),
        (name.to_owned(), format!("{name}-opened.png")),
    ] {
        while said.try_recv().is_ok() {}
        pane.navigate(&format!("{address}{path}")).await?;
        let mut heard = vec![said.recv_timeout(LIMIT)?];
        // Long enough for a player to begin or to give up, and for a second word about a download.
        tokio::time::sleep(Duration::from_millis(1_500)).await;
        heard.extend(said.try_iter());
        println!("seen    {path}: {}", heard.join(", "));
        let shot = pane.send(None, "Page.captureScreenshot", json!({}));
        let shot: Value = tokio::time::timeout(LIMIT, shot).await??;
        let bytes = STANDARD.decode(shot["data"].as_str().unwrap_or_default())?;
        std::fs::write(folder.join(picture), bytes)?;
    }
    Ok(())
}

const LOADED: &str = "loaded";

/// Lets the page do nothing but load, and says in words what became of an address.
struct Client(mpsc::Sender<String>);

impl PaneClient for Client {
    fn event(&self, event: PaneEvent) {
        if let PaneEvent::NavigationFinished { error, .. } = event {
            let said = error.map_or(LOADED.to_owned(), |error| format!("not loaded: {error:?}"));
            let _ = self.0.send(said);
        }
    }
    fn navigation(&self, request: &NavigationRequest) -> bool {
        request.is_web_page()
    }
    fn popup(&self, _request: PopupRequest) {}
    fn permission(&self, _request: &PermissionRequest) -> bool {
        false
    }
    fn dialog(&self, _request: &DialogRequest) -> DialogAnswer {
        DialogAnswer::Dismiss
    }
    fn download(&self, request: &DownloadRequest) -> Option<PathBuf> {
        let _ = self.0.send(format!("download {}", request.file_name));
        None
    }
    fn key(&self, _key: &KeyPress) -> bool {
        false
    }
}
