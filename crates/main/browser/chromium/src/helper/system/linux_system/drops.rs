//! What somebody drags over the app from another program (XDND).
//!
//! Such a program talks to the outer window, which is the app's, and knows nothing of Chromium's windows inside. X11 lets a
//! window name another one that hears these words in its place. That one is here. It hands each word to the page under
//! the mouse, and the page's answers back.

use std::cell::RefCell;

use x11rb::connection::Connection as _;
use x11rb::protocol::xproto::{
    Atom, AtomEnum, ClientMessageEvent, ConnectionExt as _, CreateWindowAux, EventMask, PropMode,
    Window, WindowClass,
};
use x11rb::rust_connection::{ReplyOrIdError, RustConnection};
use x11rb::wrapper::ConnectionExt as _;
use x11rb::{COPY_FROM_PARENT, NONE};

x11rb::atom_manager! {
    Names: NamesCookie {
        XdndActionList,
        XdndAware,
        XdndDrop,
        XdndEnter,
        XdndFinished,
        XdndLeave,
        XdndPosition,
        XdndProxy,
        XdndStatus,
        XdndTypeList,
    }
}

/// The version of these words that Chromium speaks.
const VERSION: u32 = 5;

type Data = [u32; 5];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Word {
    /// From the other program.
    Enter,
    Position,
    Leave,
    Drop,
    /// From the page.
    Status,
    Finished,
}

impl Word {
    const ALL: [Self; 6] = [
        Self::Enter,
        Self::Position,
        Self::Leave,
        Self::Drop,
        Self::Status,
        Self::Finished,
    ];

    const fn atom(self, names: &Names) -> Atom {
        match self {
            Self::Enter => names.XdndEnter,
            Self::Position => names.XdndPosition,
            Self::Leave => names.XdndLeave,
            Self::Drop => names.XdndDrop,
            Self::Status => names.XdndStatus,
            Self::Finished => names.XdndFinished,
        }
    }
}

/// A word, and the window it goes to.
#[derive(Debug, PartialEq, Eq)]
struct Said {
    to: Window,
    word: Word,
    data: Data,
}

struct Drag {
    /// The window of the other program that hears the answers.
    source: Window,
    /// The window it believes it talks to.
    named: Window,
    /// Its first word, for each page the mouse comes to.
    enter: Data,
    page: Option<Window>,
}

/// One drag at a time, as there is one mouse. The first number of a word is who says it, so each is changed on its way.
#[derive(Default)]
struct Drops(Option<Drag>);

impl Drops {
    /// What to say after a word. `door` is our own window, and `page_at` finds the page at a point of the screen.
    fn heard(
        &mut self,
        door: Window,
        (word, named, data): (Word, Window, Data),
        page_at: impl FnOnce(Window, u32) -> Option<Window>,
    ) -> Vec<Said> {
        let from = |who: Window| {
            let mut data = data;
            data[0] = who;
            data
        };
        let left = |page| Said {
            to: page,
            word: Word::Leave,
            data: [door, 0, 0, 0, 0],
        };
        if word == Word::Enter {
            // A program that ended in the middle of its drag never said that it left.
            let before = self.0.replace(Drag {
                source: data[0],
                named,
                enter: from(door),
                page: None,
            });
            let before = before.and_then(|drag| drag.page);
            return before.map(left).into_iter().collect();
        }
        let Some(drag) = &mut self.0 else {
            return Vec::new();
        };
        let refused = |word| Said {
            to: drag.source,
            word,
            data: [drag.named, 0, 0, 0, 0],
        };
        match word {
            Word::Enter => Vec::new(),
            Word::Position => {
                let mut said = Vec::new();
                let page = page_at(drag.named, data[2]);
                if page != drag.page {
                    said.extend(drag.page.map(left));
                    said.extend(page.map(|to| Said {
                        to,
                        word: Word::Enter,
                        data: drag.enter,
                    }));
                    drag.page = page;
                }
                said.push(page.map_or(refused(Word::Status), |to| Said {
                    to,
                    word,
                    data: from(door),
                }));
                said
            }
            Word::Leave | Word::Drop => {
                let said = match drag.page {
                    Some(to) => Some(Said {
                        to,
                        word,
                        data: from(door),
                    }),
                    None => (word == Word::Drop).then(|| refused(Word::Finished)),
                };
                // After a drop the page still has to say that it has everything.
                if word == Word::Leave || drag.page.is_none() {
                    self.0 = None;
                }
                said.into_iter().collect()
            }
            // One of a page that the mouse has left means nothing any more.
            Word::Status | Word::Finished if drag.page != Some(data[0]) => Vec::new(),
            Word::Status | Word::Finished => {
                let said = Said {
                    to: drag.source,
                    word,
                    data: from(drag.named),
                };
                if word == Word::Finished {
                    self.0 = None;
                }
                vec![said]
            }
        }
    }
}

struct Door {
    display: &'static RustConnection,
    root: Window,
    names: Names,
    window: Window,
    drops: Drops,
}

thread_local! {
    static DOOR: RefCell<Option<Door>> = const { RefCell::new(None) };
}

/// Stand before these windows, for as long as this program runs. Those of the window manager are none of the app's.
pub(super) fn stand_before(display: &'static RustConnection, windows: &[Window]) {
    DOOR.with_borrow_mut(|door| {
        if door.is_none() {
            *door = Door::new(display)
                .inspect_err(|error| {
                    eprintln!("kangentic-chromium: nothing can be dropped on the app: {error}");
                })
                .ok();
        }
        for window in windows {
            if let Some(door) = door.as_ref().filter(|door| door.is_of_a_program(*window)) {
                // A window that is gone is an error that needs nothing.
                let _ = door.show_at(*window);
            }
        }
    });
}

pub(super) fn heard(message: &ClientMessageEvent) {
    DOOR.with_borrow_mut(|door| {
        if let Some(door) = door {
            door.heard(message);
        }
    });
}

impl Door {
    fn new(display: &'static RustConnection) -> Result<Self, ReplyOrIdError> {
        let names = Names::new(display)?.reply()?;
        let window = display.generate_id()?;
        let root = display.setup().roots.first().map_or(NONE, |one| one.root);
        let looks = CreateWindowAux::new().override_redirect(1);
        let only_hears = WindowClass::INPUT_ONLY;
        display
            .create_window(
                0,
                window,
                root,
                -1,
                -1,
                1,
                1,
                0,
                only_hears,
                COPY_FROM_PARENT,
                &looks,
            )?
            .check()?;
        let door = Self {
            display,
            root,
            names,
            window,
            drops: Drops::default(),
        };
        // It has to name itself too. A name that some program left behind counts for nothing then.
        door.show_at(window)?;
        Ok(door)
    }

    fn show_at(&self, window: Window) -> Result<(), ReplyOrIdError> {
        let names = &self.names;
        for (name, kind, value) in [
            (names.XdndProxy, AtomEnum::WINDOW, self.window),
            (names.XdndAware, AtomEnum::ATOM, VERSION),
        ] {
            self.display
                .change_property32(PropMode::REPLACE, window, name, kind, &[value])?
                .check()?;
        }
        Ok(())
    }

    fn property(&self, window: Window, name: Atom) -> Vec<u32> {
        let asked = self
            .display
            .get_property(false, window, name, AtomEnum::ANY, 0, 1024);
        let answer = asked.ok().and_then(|answer| answer.reply().ok());
        let values = answer.as_ref().and_then(|answer| answer.value32());
        values.map(Iterator::collect).unwrap_or_default()
    }

    fn is_of_a_program(&self, window: Window) -> bool {
        let name = AtomEnum::WM_CLASS;
        let asked = self
            .display
            .get_property(false, window, name, AtomEnum::ANY, 0, 1);
        let answer = asked.ok().and_then(|answer| answer.reply().ok());
        answer.is_some_and(|answer| answer.value_len > 0)
    }

    /// The innermost window there that takes drops itself. The point is `x` and `y` in one number, as the word has it.
    fn page_at(&self, named: Window, point: u32) -> Option<Window> {
        let [x, y] = [point >> 16, point & 0xffff].map(|at| (at as u16).cast_signed());
        // A program that looks for the name itself says our own window.
        let mut at = if named == self.window {
            self.root
        } else {
            named
        };
        let mut found = None;
        loop {
            let asked = self.display.translate_coordinates(self.root, at, x, y);
            let inner = asked.ok()?.reply().ok()?.child;
            if inner == NONE {
                return found;
            }
            // Chromium's own window names itself, and the one around it names that one.
            let proxy = self.property(inner, self.names.XdndProxy);
            let is_aware = !self.property(inner, self.names.XdndAware).is_empty();
            if is_aware && proxy.first().is_none_or(|proxy| *proxy == inner) {
                found = Some(inner);
            }
            at = inner;
        }
    }

    /// The page looks these up at whoever talks to it.
    fn take_lists_of(&self, source: Window) {
        for name in [self.names.XdndTypeList, self.names.XdndActionList] {
            let list = self.property(source, name);
            let mode = PropMode::REPLACE;
            // It fails when our own window is gone, and then nothing is dropped here any more.
            let _ = self
                .display
                .change_property32(mode, self.window, name, AtomEnum::ATOM, &list)
                .map(|changed| changed.check());
        }
    }

    fn heard(&mut self, message: &ClientMessageEvent) {
        let known = Word::ALL
            .into_iter()
            .find(|word| word.atom(&self.names) == message.type_);
        let Some(word) = known.filter(|_| message.format == 32) else {
            return;
        };
        let data = message.data.as_data32();
        if word == Word::Enter {
            self.take_lists_of(data[0]);
        }
        let mut drops = std::mem::take(&mut self.drops);
        let said = drops.heard(self.window, (word, message.window, data), |named, point| {
            self.page_at(named, point)
        });
        self.drops = drops;
        for Said { to, word, data } in said {
            let message = ClientMessageEvent::new(32, to, word.atom(&self.names), data);
            // It fails when the page or the other program is gone, and with it the drag.
            let _ = self
                .display
                .send_event(false, to, EventMask::NO_EVENT, message)
                .map(|sent| sent.check());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DOOR: Window = 1;
    const APP: Window = 2;
    const SOURCE: Window = 3;
    const PAGE: Window = 4;
    const PANE: Window = 5;

    /// Says each word, with the page under the mouse at that time, and gives all that was said after it.
    fn play(words: &[(Word, Data, Option<Window>)]) -> Vec<Vec<(Window, Word, Data)>> {
        let mut drops = Drops::default();
        let one = |(word, data, page): &(Word, Data, Option<Window>)| {
            let said = drops.heard(DOOR, (*word, APP, *data), |named, _| {
                assert_eq!(named, APP);
                *page
            });
            let plain = |said: Said| (said.to, said.word, said.data);
            said.into_iter().map(plain).collect()
        };
        words.iter().map(one).collect()
    }

    const ENTER: (Word, Data, Option<Window>) = (Word::Enter, [SOURCE, 5, 7, 8, 9], None);

    fn moves(page: Option<Window>) -> (Word, Data, Option<Window>) {
        (Word::Position, [SOURCE, 0, 6, 10, 11], page)
    }

    #[test]
    fn a_page_hears_a_drop_from_us_and_the_program_hears_its_answers_from_the_window_it_knows() {
        let said = play(&[
            ENTER,
            moves(Some(PAGE)),
            (Word::Status, [PAGE, 1, 0, 0, 12], None),
            moves(Some(PAGE)),
            (Word::Drop, [SOURCE, 0, 13, 0, 0], None),
            (Word::Finished, [PAGE, 1, 12, 0, 0], None),
            // Nothing is dragged any more.
            moves(Some(PAGE)),
        ]);
        let moved = (PAGE, Word::Position, [DOOR, 0, 6, 10, 11]);
        assert_eq!(
            said,
            [
                vec![],
                vec![(PAGE, Word::Enter, [DOOR, 5, 7, 8, 9]), moved],
                vec![(SOURCE, Word::Status, [APP, 1, 0, 0, 12])],
                vec![moved],
                vec![(PAGE, Word::Drop, [DOOR, 0, 13, 0, 0])],
                vec![(SOURCE, Word::Finished, [APP, 1, 12, 0, 0])],
                vec![],
            ]
        );
    }

    #[test]
    fn the_page_the_mouse_leaves_hears_that_and_its_late_answer_counts_for_nothing() {
        let said = play(&[
            ENTER,
            moves(Some(PAGE)),
            moves(Some(PANE)),
            (Word::Status, [PAGE, 1, 0, 0, 12], None),
            (Word::Leave, [SOURCE, 0, 0, 0, 0], None),
            (Word::Status, [PANE, 1, 0, 0, 12], None),
        ]);
        assert_eq!(
            said[2],
            [
                (PAGE, Word::Leave, [DOOR, 0, 0, 0, 0]),
                (PANE, Word::Enter, [DOOR, 5, 7, 8, 9]),
                (PANE, Word::Position, [DOOR, 0, 6, 10, 11]),
            ]
        );
        assert_eq!(said[3], []);
        assert_eq!(said[4], [(PANE, Word::Leave, [DOOR, 0, 0, 0, 0])]);
        assert_eq!(said[5], []);
    }

    #[test]
    fn where_no_page_is_the_program_is_told_that_nobody_takes_it() {
        let said = play(&[
            ENTER,
            moves(None),
            (Word::Drop, [SOURCE, 0, 13, 0, 0], None),
            (Word::Leave, [SOURCE, 0, 0, 0, 0], None),
        ]);
        assert_eq!(said[1], [(SOURCE, Word::Status, [APP, 0, 0, 0, 0])]);
        assert_eq!(said[2], [(SOURCE, Word::Finished, [APP, 0, 0, 0, 0])]);
        assert_eq!(said[3], []);
    }

    #[test]
    fn a_drag_that_ended_without_a_word_leaves_its_page_when_the_next_one_begins() {
        let said = play(&[ENTER, moves(Some(PAGE)), ENTER, moves(None)]);
        assert_eq!(said[2], [(PAGE, Word::Leave, [DOOR, 0, 0, 0, 0])]);
        assert_eq!(said[3], [(SOURCE, Word::Status, [APP, 0, 0, 0, 0])]);
    }
}
