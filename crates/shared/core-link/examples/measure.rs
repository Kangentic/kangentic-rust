//! How long a key takes through the link, idle and under a flood, between two processes.
//!
//! `cargo run --release -p kangentic-core-link --example measure`
//!
//! It starts itself again as the process that holds the terminals. Its terminals are made up: they print
//! back what is typed and flood when asked, so the numbers are the link's alone. That process ends when
//! asked, or by itself after two minutes.
#![expect(clippy::unwrap_used, clippy::panic, reason = "a measuring program")]

use std::path::Path;
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

use kangentic_core_link::{
    JoinFrom, OutputLimits, Request, Role, Services, TerminalEvent, TerminalId, TerminalInput,
    TerminalView, Window, claim, find_or_start, start_detached,
};
use kangentic_run_guard::RunGuard;
use serde::{Deserialize, Serialize};
use tokio::sync::Notify;

const FLOOD: usize = 100 * 1024 * 1024;
/// What one read of a busy terminal gives.
const PIECE: usize = 32 * 1024;
const FLOODS: u32 = 100;
const KEYS: usize = 3000;
/// Between keys, so that each one finds the link at rest.
const BETWEEN_KEYS: Duration = Duration::from_millis(1);

#[derive(Serialize, Deserialize)]
struct Open;
impl Request for Open {
    const NAME: &'static str = "open";
    /// One that prints back its input, and one that floods. The first also prints back what is typed
    /// into the second, so that both times are a whole round trip.
    type Answer = (TerminalId, TerminalId);
}

#[derive(Serialize, Deserialize)]
struct Flood;
impl Request for Flood {
    const NAME: &'static str = "flood";
    type Answer = ();
}

#[derive(Serialize, Deserialize)]
struct Nothing;
impl Request for Nothing {
    const NAME: &'static str = "nothing";
    type Answer = ();
}

#[derive(Serialize, Deserialize)]
struct End;
impl Request for End {
    const NAME: &'static str = "end";
    type Answer = ();
}

#[tokio::main]
async fn main() {
    if let Some(folder) = std::env::args_os().nth(1) {
        return hold_terminals(Path::new(&folder)).await;
    }
    let folder = tempfile::tempdir().unwrap();
    let guard = RunGuard::new(folder.path()).unwrap();

    let started = Instant::now();
    let data_folder = folder.path().to_path_buf();
    let window = find_or_start(
        &guard,
        Role::Terminals,
        Duration::from_secs(20),
        move || {
            let program = std::env::current_exe()?;
            let process = start_detached(Command::new(program).arg(data_folder))?;
            println!("free of this process's job: {}", process.free_of_job);
            Ok(())
        },
    )
    .await
    .unwrap();
    println!("start the process and connect: {:.1?}", started.elapsed());

    let mut times = Vec::new();
    for _ in 0..200 {
        let started = Instant::now();
        drop(Window::connect(&guard, Role::Terminals).await.unwrap());
        times.push(started.elapsed());
    }
    report("connect to a running one", times);

    let mut times = Vec::new();
    for _ in 0..KEYS {
        let started = Instant::now();
        window.request(&Nothing).await.unwrap();
        times.push(started.elapsed());
    }
    report("a request and its answer", times);

    let (echoing, flooding) = window.request(&Open).await.unwrap();
    let (mut echo, keys) = window
        .join_terminal(echoing, JoinFrom::Oldest)
        .await
        .unwrap();
    let (mut flooded, flooded_keys) = window
        .join_terminal(flooding, JoinFrom::Oldest)
        .await
        .unwrap();

    let mut quiet = (Vec::new(), Vec::new());
    for _ in 0..KEYS {
        quiet.0.push(press(&keys, &mut echo).await);
        quiet.1.push(press(&flooded_keys, &mut echo).await);
    }
    report("a key and its echo, idle", quiet.0);
    report("a key into the other terminal, idle", quiet.1);

    let started = Instant::now();
    let drawing = tokio::spawn(async move {
        let mut read = 0;
        while read < FLOOD * FLOODS as usize {
            match flooded.next().await.unwrap() {
                TerminalEvent::Output { bytes, .. } => read += bytes.len(),
                other => panic!("{other:?}"),
            }
        }
        (started.elapsed(), flooded)
    });
    window.request(&Flood).await.unwrap();
    let mut busy = (Vec::new(), Vec::new());
    while !drawing.is_finished() {
        busy.0.push(press(&keys, &mut echo).await);
        busy.1.push(press(&flooded_keys, &mut echo).await);
    }
    let (took, flooded) = drawing.await.unwrap();
    report("a key and its echo, another terminal flooding", busy.0);
    report("a key into the flooding terminal", busy.1);
    let megabytes = f64::from(FLOODS) * 100.0;
    println!(
        "{megabytes} MB of output: {took:.2?}, {:.0} MB/s",
        megabytes / took.as_secs_f64()
    );

    let end = flooded.position();
    drop(flooded);
    let mut times = Vec::new();
    for _ in 0..100 {
        let started = Instant::now();
        let from = JoinFrom::Offset(end - 1024 * 1024);
        let (mut view, _keys) = window.join_terminal(flooding, from).await.unwrap();
        while view.position() < end {
            view.next().await.unwrap();
        }
        times.push(started.elapsed());
    }
    report("rejoin and read the last 1 MiB", times);
    let _ = window.request(&End).await;
}

/// Type one key, and wait until the echoing terminal prints it.
async fn press(keys: &TerminalInput, echo: &mut TerminalView) -> Duration {
    tokio::time::sleep(BETWEEN_KEYS).await;
    let pressed = Instant::now();
    keys.send(b"k").await.unwrap();
    match echo.next().await.unwrap() {
        TerminalEvent::Output { bytes, .. } => assert_eq!(bytes, b"k"),
        other => panic!("{other:?}"),
    }
    pressed.elapsed()
}

fn report(what: &str, mut times: Vec<Duration>) {
    times.sort();
    let at = |hundredths: usize| times[(times.len() - 1) * hundredths / 100];
    println!(
        "{what}: {:.3?} in the middle, {:.3?} at 99%, {:.3?} at worst, {} times",
        at(50),
        at(99),
        at(100),
        times.len()
    );
}

async fn hold_terminals(folder: &Path) {
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(120));
        std::process::exit(3);
    });
    let claim = claim(&RunGuard::new(folder).unwrap(), Role::Terminals).unwrap();
    let echoing = claim.terminals().open(OutputLimits::default());
    // A window that comes back finds its last MiB in this one.
    let flooding = claim.terminals().open(OutputLimits {
        settled: 1024 * 1024,
        ..OutputLimits::default()
    });
    let ids = (echoing.id, flooding.id);
    for mut input in [echoing.input, flooding.input] {
        let echo = Arc::clone(&echoing.output);
        tokio::spawn(async move {
            while let Some(keys) = input.recv().await {
                echo.append(&keys);
            }
        });
    }

    let mut services = Services::new();
    services
        .answer(move |_, Open| async move { Ok(ids) })
        .unwrap();
    services.answer(|_, Nothing| async { Ok(()) }).unwrap();
    let flood = flooding.output;
    services
        .answer(move |_, Flood| {
            let flood = Arc::clone(&flood);
            tokio::spawn(async move {
                for _ in 0..FLOOD * FLOODS as usize / PIECE {
                    flood.append(&[b'x'; PIECE]);
                    flood.room().await;
                }
            });
            async { Ok(()) }
        })
        .unwrap();
    let stop = Arc::new(Notify::new());
    let stopping = Arc::clone(&stop);
    services
        .answer(move |_, End| {
            stopping.notify_one();
            async { Ok(()) }
        })
        .unwrap();
    claim.serve(services, stop.notified()).await;
}
