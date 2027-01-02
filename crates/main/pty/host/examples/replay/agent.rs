//! The agent of `scripts/port-bench/mock-terminal-agent.js`, without a process. It draws the same picture, redraws it ten
//! times a second while it is busy, and swaps the color of its block for each key.

use std::cell::{Cell, RefCell};
use std::io;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use kangentic_pty_host::core::terminal::{StartedTerminal, Terminal, TerminalExit, TerminalFeed};
use kangentic_remote_link::error::RemoteError;
use tokio::sync::{mpsc, oneshot};

use super::REDRAW;

/// `BLOCK_COLORS`
const COLORS: [&str; 2] = ["255;0;200", "0;255;120"];
/// `PORT_BENCH_FLOOD_BYTES`
const FLOOD: usize = 20 * 1024 * 1024;
const PIECE: usize = 64 * 1024;

/// Whether the agents work.
pub static IS_BUSY: AtomicBool = AtomicBool::new(true);
static STARTED: AtomicU32 = AtomicU32::new(0);

struct Screen {
    typed: String,
    color: usize,
    step: u64,
    columns: usize,
    rows: u64,
    /// How many are still to print.
    floods: usize,
}

impl Screen {
    fn block(&self) -> String {
        let row = |row: u8| {
            format!(
                "\x1b[{row};1H\x1b[48;2;{}m{:8}\x1b[0m",
                COLORS[self.color], ""
            )
        };
        let skipped = self.typed.len().saturating_sub(20);
        format!(
            "{}{}\x1b[1;11H> {:20}",
            row(1),
            row(2),
            &self.typed[skipped..]
        )
    }

    fn lines(&self) -> String {
        super::lines(self.step, self.columns, self.rows)
    }

    fn whole(&self) -> String {
        format!("\x1b[2J{}{}", self.block(), self.lines())
    }
}

enum Print {
    Text(String),
    Flood,
}

struct Agent {
    screen: Arc<Mutex<Screen>>,
    print: RefCell<Option<mpsc::UnboundedSender<Print>>>,
    exited: Cell<Option<oneshot::Sender<TerminalExit>>>,
}

impl Agent {
    fn print(&self, what: Print) {
        if let Some(print) = &*self.print.borrow() {
            let _ = print.send(what);
        }
    }
}

impl Terminal for Agent {
    fn pid(&self) -> u32 {
        // Nobody's: Windows gives out multiples of four.
        4_242_421
    }

    fn write(&self, data: &str) -> io::Result<()> {
        let came = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
        let mut screen = self.screen.lock().unwrap();
        if !data.is_empty() && data.bytes().all(|byte| byte == b'F') {
            // One after the other, so a flood can be as long as somebody needs.
            for _ in data.bytes() {
                screen.floods += 1;
                self.print(Print::Flood);
            }
            return Ok(());
        }
        if screen.floods > 0 {
            return Ok(());
        }
        let is_erase = matches!(data, "\x7f" | "\x08");
        if is_erase {
            screen.typed.pop();
        } else if !data.is_empty() && data.bytes().all(|byte| byte.is_ascii_lowercase()) {
            // Several keys can come together when the way is slow.
            screen.typed.push_str(data);
        } else {
            return Ok(());
        }
        screen.color = 1 - screen.color;
        self.print(Print::Text(screen.block()));
        println!("key {:.3}", came.as_secs_f64() * 1000.0);
        Ok(())
    }

    fn is_open(&self) -> bool {
        true
    }

    fn resize(&self, columns: u32, rows: u32) -> io::Result<()> {
        let mut screen = self.screen.lock().unwrap();
        let size = (columns as usize, u64::from(rows));
        // The clear of another picture would be where the next replay begins.
        if has_history() && size == (screen.columns, screen.rows) {
            return Ok(());
        }
        (screen.columns, screen.rows) = size;
        self.print(Print::Text(screen.whole()));
        Ok(())
    }

    fn kill(&self) -> Result<(), RemoteError> {
        self.print.borrow_mut().take();
        if let Some(exited) = self.exited.take() {
            let _ = exited.send(TerminalExit {
                code: 0,
                signal: None,
            });
        }
        Ok(())
    }

    fn release(&self) {}
}

/// Whether the agents print on the normal screen, as `--only history` of `played-output.mjs` asks for.
fn has_history() -> bool {
    std::env::var_os("PLAYED_HISTORY").is_some()
}

/// What waits is printed in its order. The screen is told when a flood is over.
async fn print_all(
    mut waiting: mpsc::UnboundedReceiver<Print>,
    output: mpsc::Sender<Vec<u8>>,
    screen: Arc<Mutex<Screen>>,
) {
    let line = format!(
        "{}\x1b[32m0123456789\x1b[0m\r\n",
        "the quick brown fox jumps over the lazy dog ".repeat(2)
    );
    let piece = line.repeat(PIECE.div_ceil(line.len())).into_bytes();
    while let Some(print) = waiting.recv().await {
        let text = match print {
            Print::Text(text) => text,
            Print::Flood => {
                let mut printed = 0;
                while printed < FLOOD {
                    if output.send(piece.clone()).await.is_err() {
                        return;
                    }
                    printed += piece.len();
                }
                let mut screen = screen.lock().unwrap();
                screen.floods -= 1;
                if screen.floods > 0 {
                    continue;
                }
                screen.color = 1 - screen.color;
                // A replay begins at the first clear, so with one here it would have none of the flood.
                if has_history() {
                    format!("{}{}", screen.block(), screen.lines())
                } else {
                    screen.whole()
                }
            }
        };
        if output.send(text.into_bytes()).await.is_err() {
            return;
        }
    }
}

pub fn start(columns: u32, rows: u32) -> StartedTerminal {
    let screen = Arc::new(Mutex::new(Screen {
        typed: String::new(),
        color: 0,
        step: 0,
        columns: columns as usize,
        rows: u64::from(rows),
        floods: 0,
    }));
    let (output, chunks) = mpsc::channel(8);
    let (print, waiting) = mpsc::unbounded_channel();
    let (exited, exit) = oneshot::channel();
    let (_, input_failed) = oneshot::channel();
    let takes_the_screen = if has_history() { "" } else { "\x1b[?1049h" };
    let _ = print.send(Print::Text(format!(
        "{takes_the_screen}\x1b[?25l{}",
        screen.lock().unwrap().whole()
    )));
    tokio::spawn(print_all(waiting, output, Arc::clone(&screen)));
    let (redrawn, redraws) = (Arc::clone(&screen), print.downgrade());
    // Not all agents at the same moment.
    let first =
        Duration::from_millis(u64::from(STARTED.fetch_add(1, Ordering::Relaxed)) * 37 % 100);
    tokio::spawn(async move {
        tokio::time::sleep(first).await;
        let mut ticks = tokio::time::interval(REDRAW);
        loop {
            ticks.tick().await;
            let Some(print) = redraws.upgrade() else {
                return;
            };
            let mut screen = redrawn.lock().unwrap();
            if IS_BUSY.load(Ordering::Relaxed) && screen.floods == 0 {
                screen.step += 1;
                let _ = print.send(Print::Text(screen.lines()));
            }
        }
    });
    StartedTerminal {
        terminal: Rc::new(Agent {
            screen,
            print: RefCell::new(Some(print)),
            exited: Cell::new(Some(exited)),
        }),
        feed: TerminalFeed {
            output: chunks,
            exited: exit,
            input_failed,
        },
    }
}
