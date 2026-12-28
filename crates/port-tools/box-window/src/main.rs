//! `box-window <kangentic-app>` starts the core of that program on the data folder in `KANGENTIC_DATA_DIR`, prints
//! the port of its WebSocket as `{"port": 1234}`, and serves until its input closes. The core goes on, and
//! `kangentic-app stop` ends it.
//!
//! A line `{"open": ..}` or `{"close": 3}` after that asks for a page of a further window (`windows.rs`), and a line
//! `3` on its input says that this page is closed. A line `{"tools": "ws://.."}` there names the DevTools of the main page,
//! for the tools for developers.
//!
//! It runs only in the test container.

use std::env;
use std::error::Error;
use std::io;
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::sync::Arc;
use std::time::Duration;

use kangentic_box_window::Windows;
use kangentic_core_link::{Role, find_or_start, start_detached};
use kangentic_run_guard::{RunGuard, TestBox};
use serde::Deserialize;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::net::TcpListener;
use tokio::sync::mpsc::unbounded_channel;

const DATA_DIR: &str = "KANGENTIC_DATA_DIR";

/// How long a core may take to answer after it was started.
const PATIENCE: Duration = Duration::from_secs(15);

/// The core tells windows of another build apart by this. No other window is ever open here.
const BUILD: &str = "box-window";

#[derive(Deserialize)]
struct Tools {
    tools: String,
}

#[tokio::main]
async fn main() -> ExitCode {
    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("box-window: {error}");
            ExitCode::FAILURE
        }
    }
}

async fn run() -> Result<(), Box<dyn Error>> {
    // Before anything else, so nothing starts and no folder is made on another computer.
    let test_box = TestBox::here()?;
    let app = env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .ok_or("name the program of the app")?;
    let data_dir = env::var_os(DATA_DIR).ok_or_else(|| format!("{DATA_DIR} is missing"))?;
    let guard = RunGuard::new(Path::new(&data_dir))?;

    let folder = guard.data_dir().to_path_buf();
    let start = move || start_core(test_box, &app, &folder);
    let window = Arc::new(find_or_start(&guard, Role::Core, PATIENCE, start).await?);

    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
    println!("{{\"port\": {}}}", listener.local_addr()?.port());
    let (tell, mut told) = unbounded_channel();
    let windows = Arc::new(Windows::new(guard, window, tell));
    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    let closed = async {
        while let Ok(Some(line)) = lines.next_line().await {
            if let Ok(page) = line.trim().parse() {
                windows.closed(page).await;
            } else if let Ok(Tools { tools }) = serde_json::from_str(&line) {
                windows.drive_main_page(tools);
            }
        }
    };
    let print = async {
        while let Some(line) = told.recv().await {
            println!("{line}");
        }
    };
    tokio::select! {
        () = kangentic_box_window::serve(listener, Arc::clone(&windows)) => {}
        () = print => {}
        () = closed => {}
    }
    Ok(())
}

fn start_core(_: TestBox, app: &Path, data_dir: &Path) -> io::Result<()> {
    std::fs::create_dir_all(data_dir)?;
    let mut command = Command::new(app);
    command
        .args(["core", BUILD])
        .current_dir(data_dir)
        .env(DATA_DIR, data_dir);
    start_detached(&mut command)?;
    Ok(())
}
