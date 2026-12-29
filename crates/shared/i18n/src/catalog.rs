//! The texts themselves, as the build script laid them out, and how a message is found in them.

use std::cmp::Ordering;
use std::sync::OnceLock;

use miniz_oxide::inflate::decompress_to_vec_with_limit;

use crate::text::{Text, Value};
use crate::{Locale, language};

include!(concat!(env!("OUT_DIR"), "/catalog.rs"));

/// One column of the catalog: every row's text in one string, and where each row ends.
pub(crate) struct Table {
    text: &'static str,
    ends: &'static [u32],
}

impl Table {
    pub(crate) fn row(&self, index: usize) -> &'static str {
        let (start, end) = self.bounds(index);
        &self.text[start..end]
    }

    const fn bounds(&self, index: usize) -> (usize, usize) {
        let start = if index == 0 {
            0
        } else {
            self.ends[index - 1] as usize
        };
        (start, self.ends[index] as usize)
    }

    /// How row `index` sorts against `text`. By hand, because a constant cannot call `cmp`.
    const fn compare(&self, index: usize, text: &str) -> Ordering {
        let (start, end) = self.bounds(index);
        compare_part(self.text.as_bytes(), start, end, text.as_bytes())
    }
}

/// The texts of a language, unpacked.
struct Unpacked {
    text: String,
    ends: Vec<u32>,
}

/// One language is shown at a time, so the others stay packed. That takes 2.3 MB off a page that can switch.
static UNPACKED: [OnceLock<Unpacked>; Locale::COUNT] = [const { OnceLock::new() }; Locale::COUNT];

#[expect(
    clippy::expect_used,
    reason = "the build script packed the texts, and the tests read every one"
)]
fn unpack(packed: &[u8], length: usize) -> Unpacked {
    let bytes = decompress_to_vec_with_limit(packed, length).expect("the texts unpack");
    split(String::from_utf8(bytes).expect("the texts are text"))
}

fn split(text: String) -> Unpacked {
    // Each row ends with a zero, which `row` leaves out.
    let ends = text
        .match_indices('\0')
        .map(|(end, _)| end as u32)
        .collect();
    Unpacked { text, ends }
}

/// Takes the texts of a language this program was built without (the feature `texts-apart`), as
/// `examples/write-texts.rs` wrote them. Until then that language shows English. False when they are not one text for
/// each message.
#[must_use]
pub fn give_texts(locale: Locale, texts: String) -> bool {
    keep(&UNPACKED[locale as usize], texts)
}

fn keep(unpacked: &OnceLock<Unpacked>, texts: String) -> bool {
    let texts = split(texts);
    if texts.ends.len() != MESSAGES.ends.len() {
        return false;
    }
    // Who gives them twice gives the same ones.
    unpacked.get_or_init(|| texts);
    true
}

/// The text of message `index` in one language.
fn translated(locale: Locale, index: usize) -> &'static str {
    text_of(PACKED[locale as usize], &UNPACKED[locale as usize], index)
}

/// The text in the language with these packed texts, or with none and those it was given. English until it has any.
fn text_of(
    packed: Option<(&[u8], usize)>,
    unpacked: &'static OnceLock<Unpacked>,
    index: usize,
) -> &'static str {
    let known = match packed {
        Some((packed, length)) => Some(unpacked.get_or_init(|| unpack(packed, length))),
        None => unpacked.get(),
    };
    let Some(Unpacked { text, ends }) = known else {
        return MESSAGES.row(index);
    };
    let start = index
        .checked_sub(1)
        .map_or(0, |before| ends[before] as usize + 1);
    &text[start..ends[index] as usize]
}

/// How `row[start..end]` sorts against `text`.
const fn compare_part(row: &[u8], start: usize, end: usize, text: &[u8]) -> Ordering {
    let mut at = 0;
    loop {
        match (start + at < end, at < text.len()) {
            (false, false) => return Ordering::Equal,
            (false, true) => return Ordering::Less,
            (true, false) => return Ordering::Greater,
            (true, true) => {}
        }
        if row[start + at] < text[at] {
            return Ordering::Less;
        }
        if row[start + at] > text[at] {
            return Ordering::Greater;
        }
        at += 1;
    }
}

/// A message in a language that this program was built without: before its texts are given, and after.
#[cfg(test)]
pub(crate) fn before_and_after(message: Message, texts: &str) -> [&'static str; 2] {
    static GIVEN: OnceLock<Unpacked> = OnceLock::new();
    let show = || text_of(None, &GIVEN, message.0.into());
    let before = show();
    assert!(!keep(&GIVEN, "one text\0".to_owned()));
    assert_eq!(show(), before);
    assert!(keep(&GIVEN, texts.to_owned()));
    assert!(keep(&GIVEN, texts.to_owned()));
    [before, show()]
}

/// How many messages the app has.
#[cfg(test)]
pub(crate) fn message_count() -> usize {
    MESSAGES.ends.len()
}

/// One text of the app, in no language yet. Make one with [`msg!`](crate::msg), for example in a
/// constant list, and show it where it is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Message(u16);

impl Message {
    /// The message with exactly this English, and this context where it has one (`""` for none).
    #[must_use]
    pub const fn find(english: &str, context: &str) -> Option<Self> {
        Self::search(english, Some(context))
    }

    /// Without a context, any message with this English.
    const fn search(english: &str, context: Option<&str>) -> Option<Self> {
        let mut low = 0;
        let mut high = MESSAGES.ends.len();
        while low < high {
            let middle = low + (high - low) / 2;
            let order = match (MESSAGES.compare(middle, english), context) {
                (Ordering::Equal, Some(context)) => CONTEXTS.compare(middle, context),
                (order, _) => order,
            };
            match order {
                Ordering::Equal => return Some(Self(middle as u16)),
                Ordering::Less => low = middle + 1,
                Ordering::Greater => high = middle,
            }
        }
        None
    }

    /// The message Lingui gives this id. The id is a hash of the English and the context.
    #[must_use]
    pub fn from_id(id: &str) -> Option<Self> {
        (0..MESSAGES.ends.len())
            .find(|index| IDS.row(*index) == id)
            .map(|index| Self(index as u16))
    }

    #[must_use]
    pub fn id(self) -> &'static str {
        IDS.row(self.0.into())
    }

    /// The names of its placeholders, sorted.
    pub fn placeholders(self) -> impl Iterator<Item = &'static str> {
        PLACEHOLDERS
            .row(self.0.into())
            .split(',')
            .filter(|name| !name.is_empty())
    }

    /// In the language the app runs in.
    #[must_use]
    pub fn show(self) -> String {
        self.in_language(language())
    }

    /// In English, for a text an agent reads or a log keeps.
    #[must_use]
    pub fn english(self) -> String {
        self.in_language(Locale::En)
    }

    #[must_use]
    pub fn in_language(self, locale: Locale) -> String {
        self.with([]).in_language(locale)
    }

    /// The message with its values, for a message that comes from a list. The names are not checked
    /// here. Where the English stands in the call, use [`text!`](crate::text!), which does.
    #[must_use]
    pub fn with<const COUNT: usize>(self, values: [(&'static str, Value); COUNT]) -> Text {
        Text::new(self, values.into())
    }

    /// The untranslated pattern in one language.
    pub(crate) fn pattern(self, locale: Locale) -> &'static str {
        translated(locale, self.0.into())
    }

    /// For the macros: `find`, or a build that stops because the English is unknown or has another context.
    #[doc(hidden)]
    #[must_use]
    #[expect(
        clippy::panic,
        reason = "only constants call it, so it panics in the compiler"
    )]
    pub const fn must_find(
        english: &str,
        context: &str,
        unknown: &str,
        other_context: &str,
    ) -> Self {
        match (Self::find(english, context), Self::search(english, None)) {
            (Some(message), _) => message,
            (None, Some(_)) => panic!("{}", other_context),
            (None, None) => panic!("{}", unknown),
        }
    }

    /// For the macros: stops the build on `problem` unless `names` are exactly the placeholders.
    #[doc(hidden)]
    #[expect(
        clippy::panic,
        reason = "only constants call it, so it panics in the compiler"
    )]
    pub const fn must_take(self, names: &[&str], problem: &str) {
        let (start, end) = PLACEHOLDERS.bounds(self.0 as usize);
        let row = PLACEHOLDERS.text.as_bytes();
        let mut wanted = 0;
        let mut at = start;
        while at < end {
            let name_start = at;
            while at < end && row[at] != b',' {
                at += 1;
            }
            let mut given = 0;
            let mut index = 0;
            while index < names.len() {
                if matches!(
                    compare_part(row, name_start, at, names[index].as_bytes()),
                    Ordering::Equal
                ) {
                    given += 1;
                }
                index += 1;
            }
            if given != 1 {
                panic!("{}", problem);
            }
            wanted += 1;
            at += 1;
        }
        if wanted != names.len() {
            panic!("{}", problem);
        }
    }
}
