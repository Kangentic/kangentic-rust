//! Reads what a session's terminal shows, for a screen that shows it somewhere else.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

/// One row of a terminal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalLine {
    /// The text of the columns asked for. Cells at the end that were never written are left out, and spaces
    /// that were written stay (`translateToString(true, 0, columns)`).
    pub text: String,
    /// Whether the row goes on from the one above.
    pub is_wrapped: bool,
}

/// The buffer a terminal shows now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TerminalBuffer {
    /// All rows, the ones scrolled away included.
    pub length: usize,
    /// The first row on the screen.
    pub viewport_row: usize,
    pub is_alternate: bool,
    pub cursor_row: usize,
    pub cursor_column: usize,
    pub scroll_top: Option<usize>,
    pub scroll_bottom: Option<usize>,
}

/// A terminal whose text can be read.
pub trait ReadableTerminal {
    fn columns(&self) -> usize;
    fn rows(&self) -> usize;
    /// `None` when the terminal is gone.
    fn buffer(&self) -> Option<TerminalBuffer>;
    /// A row of the buffer, cut to `columns`. A terminal that got narrower keeps wider rows.
    fn line(&self, row: usize, columns: usize) -> Option<TerminalLine>;
}

/// The rows on the screen, or `None` when the terminal is gone.
#[must_use]
pub fn read_viewport_lines(terminal: &(impl ReadableTerminal + ?Sized)) -> Option<Vec<String>> {
    let first = terminal.buffer()?.viewport_row;
    let columns = terminal.columns();
    let line = |row| {
        terminal
            .line(first + row, columns)
            .map_or_else(String::new, |line| line.text)
    };
    Some((0..terminal.rows()).map(line).collect())
}

/// What a terminal showed at one moment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalScrollbackCapture {
    pub visible_lines: Vec<String>,
    /// Whether the terminal was scrolled all the way down.
    pub at_bottom: bool,
}

/// Reads one terminal, or gives `None` when it cannot.
pub type TerminalCaptureReader = Rc<dyn Fn() -> Option<TerminalScrollbackCapture>>;

/// Who reads each session's terminal. The latest one counts.
#[derive(Default)]
pub struct TerminalCaptures {
    readers: RefCell<HashMap<String, TerminalCaptureReader>>,
}

impl TerminalCaptures {
    pub fn register(&self, session_id: &str, reader: TerminalCaptureReader) {
        // What a reader holds can come back here when it goes, so it goes after the borrow.
        let replaced = self
            .readers
            .borrow_mut()
            .insert(session_id.to_owned(), reader);
        drop(replaced);
    }

    /// Takes the session's reader away. With `reader`, only when it is still that one.
    pub fn unregister(&self, session_id: &str, reader: Option<&TerminalCaptureReader>) {
        let mut readers = self.readers.borrow_mut();
        let current = readers.get(session_id);
        let is_theirs =
            reader.is_none_or(|reader| current.is_some_and(|current| Rc::ptr_eq(current, reader)));
        let removed = is_theirs.then(|| readers.remove(session_id));
        drop(readers);
        drop(removed);
    }

    #[must_use]
    pub fn capture(&self, session_id: Option<&str>) -> Option<TerminalScrollbackCapture> {
        let session_id = session_id.filter(|id| !id.is_empty())?;
        let reader = self.readers.borrow().get(session_id).cloned()?;
        reader()
    }
}
