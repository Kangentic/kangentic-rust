//! The national and line drawing character sets a program can switch to.
//!
//! Follows `common/data/Charsets.ts` and `common/services/CharsetService.ts` of xterm.js.
//! Copyright (c) 2016 The xterm.js authors. MIT License.

/// Pairs of a plain character and what the set shows in its place.
type Charset = &'static [(char, char)];

const LINE_DRAWING: Charset = &[
    ('`', '\u{25c6}'),
    ('a', '\u{2592}'),
    ('b', '\u{2409}'),
    ('c', '\u{240c}'),
    ('d', '\u{240d}'),
    ('e', '\u{240a}'),
    ('f', '\u{b0}'),
    ('g', '\u{b1}'),
    ('h', '\u{2424}'),
    ('i', '\u{240b}'),
    ('j', '\u{2518}'),
    ('k', '\u{2510}'),
    ('l', '\u{250c}'),
    ('m', '\u{2514}'),
    ('n', '\u{253c}'),
    ('o', '\u{23ba}'),
    ('p', '\u{23bb}'),
    ('q', '\u{2500}'),
    ('r', '\u{23bc}'),
    ('s', '\u{23bd}'),
    ('t', '\u{251c}'),
    ('u', '\u{2524}'),
    ('v', '\u{2534}'),
    ('w', '\u{252c}'),
    ('x', '\u{2502}'),
    ('y', '\u{2264}'),
    ('z', '\u{2265}'),
    ('{', '\u{3c0}'),
    ('|', '\u{2260}'),
    ('}', '\u{a3}'),
    ('~', '\u{b7}'),
];

/// The set an escape code names. The outer `None` is a name xterm does not know, and the inner one is
/// plain ASCII.
fn named(flag: u8) -> Option<Option<Charset>> {
    let charset: Charset = match flag {
        b'0' => LINE_DRAWING,
        b'A' => &[('#', '£')],
        b'B' => return Some(None),
        // xterm writes the two letters "ij" and keeps the first.
        b'4' => &[
            ('#', '£'),
            ('@', '¾'),
            ('[', 'i'),
            ('\\', '½'),
            (']', '|'),
            ('{', '¨'),
            ('|', 'f'),
            ('}', '¼'),
            ('~', '´'),
        ],
        b'C' | b'5' => &[
            ('[', 'Ä'),
            ('\\', 'Ö'),
            (']', 'Å'),
            ('^', 'Ü'),
            ('`', 'é'),
            ('{', 'ä'),
            ('|', 'ö'),
            ('}', 'å'),
            ('~', 'ü'),
        ],
        b'R' => &[
            ('#', '£'),
            ('@', 'à'),
            ('[', '°'),
            ('\\', 'ç'),
            (']', '§'),
            ('{', 'é'),
            ('|', 'ù'),
            ('}', 'è'),
            ('~', '¨'),
        ],
        b'Q' => &[
            ('@', 'à'),
            ('[', 'â'),
            ('\\', 'ç'),
            (']', 'ê'),
            ('^', 'î'),
            ('`', 'ô'),
            ('{', 'é'),
            ('|', 'ù'),
            ('}', 'è'),
            ('~', 'û'),
        ],
        b'K' => &[
            ('@', '§'),
            ('[', 'Ä'),
            ('\\', 'Ö'),
            (']', 'Ü'),
            ('{', 'ä'),
            ('|', 'ö'),
            ('}', 'ü'),
            ('~', 'ß'),
        ],
        b'Y' => &[
            ('#', '£'),
            ('@', '§'),
            ('[', '°'),
            ('\\', 'ç'),
            (']', 'é'),
            ('`', 'ù'),
            ('{', 'à'),
            ('|', 'ò'),
            ('}', 'è'),
            ('~', 'ì'),
        ],
        b'E' | b'6' => &[
            ('@', 'Ä'),
            ('[', 'Æ'),
            ('\\', 'Ø'),
            (']', 'Å'),
            ('^', 'Ü'),
            ('`', 'ä'),
            ('{', 'æ'),
            ('|', 'ø'),
            ('}', 'å'),
            ('~', 'ü'),
        ],
        b'Z' => &[
            ('#', '£'),
            ('@', '§'),
            ('[', '¡'),
            ('\\', 'Ñ'),
            (']', '¿'),
            ('{', '°'),
            ('|', 'ñ'),
            ('}', 'ç'),
        ],
        b'H' | b'7' => &[
            ('@', 'É'),
            ('[', 'Ä'),
            ('\\', 'Ö'),
            (']', 'Å'),
            ('^', 'Ü'),
            ('`', 'é'),
            ('{', 'ä'),
            ('|', 'ö'),
            ('}', 'å'),
            ('~', 'ü'),
        ],
        b'=' => &[
            ('#', 'ù'),
            ('@', 'à'),
            ('[', 'é'),
            ('\\', 'ç'),
            (']', 'ê'),
            ('^', 'î'),
            ('_', 'è'),
            ('`', 'ô'),
            ('{', 'ä'),
            ('|', 'ö'),
            ('}', 'ü'),
            ('~', 'û'),
        ],
        _ => return None,
    };
    Some(Some(charset))
}

/// The four slots a program can load a set into, and the one in use.
#[derive(Clone, Debug, Default)]
pub(super) struct Charsets {
    slots: Vec<Option<Charset>>,
    level: usize,
    current: Option<Charset>,
}

impl Charsets {
    pub(super) fn is_plain(&self) -> bool {
        self.current.is_none()
    }

    pub(super) fn translate(&self, code: char) -> char {
        let replacement = self
            .current
            .and_then(|set| set.iter().find(|(from, _)| *from == code));
        replacement.map_or(code, |(_, to)| *to)
    }

    pub(super) fn use_level(&mut self, level: usize) {
        self.level = level;
        self.current = self.slots.get(level).copied().flatten();
    }

    fn load(&mut self, slot: usize, charset: Option<Charset>) {
        if self.slots.len() <= slot {
            self.slots.resize(slot + 1, None);
        }
        self.slots[slot] = charset;
        if self.level == slot {
            self.current = charset;
        }
    }

    /// `ESC ( 0` and its relatives. An unknown set or slot changes nothing.
    pub(super) fn select(&mut self, slot: u8, flag: u8) {
        let slot = match slot {
            b'(' => 0,
            b')' | b'-' => 1,
            b'*' | b'.' => 2,
            b'+' => 3,
            _ => return,
        };
        if let Some(charset) = named(flag) {
            self.load(slot, charset);
        }
    }

    pub(super) fn select_default(&mut self) {
        self.use_level(0);
        self.load(0, None);
    }

    pub(super) fn all_plain(&mut self) {
        (0..4).for_each(|slot| self.load(slot, None));
    }

    /// Takes back what a saved cursor kept. A slot loaded since then and not saved stays as it is.
    pub(super) fn restore(&mut self, saved: &Self) {
        for (slot, charset) in saved.slots.iter().enumerate() {
            self.load(slot, *charset);
        }
        self.use_level(saved.level);
    }
}
