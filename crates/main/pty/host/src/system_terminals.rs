//! Real terminals, started the way node-pty 1.2.0-beta.19 starts them.
//!
//! `portable-pty` is not used, because it does other things on every system. On Windows it always asks for the
//! cursor, for the resize quirk and for win32 input, takes no ready command line, and hides the number of the
//! error a start failed with. Elsewhere it starts a program in the home folder when its own folder is missing,
//! adds `SHELL` to the environment, and types an end of file when its writer goes.
//!
//! What differs from node-pty:
//! - It keeps back input, a size and a kill until the first output on Windows. Here they go to the console at
//!   once, which holds input until the program reads it.
//! - On macOS it kills a program that it cannot wait for. Here such a program is waited for.

#[cfg(any(windows, test))]
mod command_line;
#[cfg(windows)]
mod conpty;
#[cfg(windows)]
mod console_library;
#[cfg(any(unix, test))]
mod exec_path;
#[cfg(any(windows, test))]
mod first_question;
#[cfg(unix)]
mod posix;

#[cfg(windows)]
use self::conpty::start_terminal;
#[cfg(windows)]
pub use self::console_library::use_newer_console;
#[cfg(target_os = "macos")]
pub use self::posix::spawned::{HELPER_ARGUMENT, become_program, use_terminal_helper};
#[cfg(unix)]
use self::posix::start_terminal;
use crate::core::terminal::{StartFailure, StartedTerminal, TerminalStart, TerminalStarter};

/// How many reads of a terminal wait for the core before its program is held up.
const READS_AHEAD: usize = 4;
/// The most one read takes, as in Node.
const READ_BYTES: usize = 64 * 1024;

/// Starts terminals on this computer. On macOS and Linux only on a thread that runs tokio tasks.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemTerminals;

impl TerminalStarter for SystemTerminals {
    fn start(&self, start: TerminalStart<'_>) -> Result<StartedTerminal, StartFailure> {
        start_terminal(&start)
    }
}

/// `cols || 80` and `rows || 24`
const fn size_or_default(columns: u32, rows: u32) -> (u32, u32) {
    (
        if columns == 0 { 80 } else { columns },
        if rows == 0 { 24 } else { rows },
    )
}

/// A size as the systems take it, cut to 16 bits as a cast in C cuts it.
fn cut_size(size: u32) -> u16 {
    u16::try_from(size & 0xffff).unwrap_or(u16::MAX)
}

/// What node-pty says of a size with nothing in it.
fn check_size(columns: u32, rows: u32) -> std::io::Result<()> {
    if columns == 0 || rows == 0 {
        return Err(std::io::Error::other(
            "resizing must be done using positive cols and rows",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As the sources of node-pty have it: `cols || 80`, a cast to `unsigned short`, and the words of `resize`.
    #[test]
    fn a_size_is_taken_as_node_pty_takes_it() {
        assert_eq!(size_or_default(0, 0), (80, 24));
        assert_eq!(size_or_default(132, 0), (132, 24));
        assert_eq!(size_or_default(0, 50), (80, 50));
        let cuts = [0, 1, 65_535, 65_536, 65_616, u32::MAX].map(cut_size);
        assert_eq!(cuts, [0, 1, 65_535, 0, 80, 65_535]);
        for (columns, rows) in [(0, 24), (80, 0), (0, 0)] {
            let error = check_size(columns, rows).unwrap_err();
            let words = "resizing must be done using positive cols and rows";
            assert_eq!(error.to_string(), words);
        }
        assert!(check_size(1, 1).is_ok());
    }
}
