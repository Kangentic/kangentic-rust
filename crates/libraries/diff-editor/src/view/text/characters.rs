//! What the editor asks of a character. Parts of `base/common/strings.js`. A character is a UTF-16 unit.

pub(crate) const SPACE: u16 = 0x20;
pub(crate) const TAB: u16 = 9;

pub(crate) fn is_blank(unit: u16) -> bool {
    unit == SPACE || unit == TAB
}

/// `\s`
pub(crate) fn is_space(unit: u16) -> bool {
    let is_white = |letter: char| letter.is_whitespace() && unit != 0x85;
    unit == 0xFEFF || char::from_u32(u32::from(unit)).is_some_and(is_white)
}

/// The same for a letter, as `trim` asks.
pub(crate) fn is_space_letter(letter: char) -> bool {
    u16::try_from(letter).is_ok_and(is_space)
}

/// `firstNonWhitespaceIndex`, which knows spaces and tabs only.
pub(crate) fn first_not_blank(text: &[u16]) -> Option<usize> {
    text.iter().position(|unit| !is_blank(*unit))
}

pub(crate) fn last_not_blank(text: &[u16]) -> Option<usize> {
    text.iter().rposition(|unit| !is_blank(*unit))
}

pub(crate) fn is_high_surrogate(unit: u16) -> bool {
    (0xD800..=0xDBFF).contains(&unit)
}

/// One that takes the place of two others.
pub(crate) fn is_full_width(unit: u16) -> bool {
    matches!(unit, 0x2E80..=0xD7AF | 0xF900..=0xFAFF | 0xFF01..=0xFF5E | 0xFFE0..=0xFFE6)
}

pub(crate) fn is_basic_ascii(text: &[u16]) -> bool {
    text.iter()
        .all(|unit| matches!(unit, 9 | 10 | 13 | 0x20..=0x7E))
}

/// Whether a character is written from right to left: Hebrew, Arabic and the like.
pub(crate) fn has_right_to_left(text: &[u16]) -> bool {
    char::decode_utf16(text.iter().copied())
        .flatten()
        .any(|character| {
            matches!(
                u32::from(character),
                0x05BE | 0x05C0 | 0x05C3 | 0x05C6 | 0x05D0..=0x05F4 | 0x0608 | 0x060B | 0x060D
                | 0x061B..=0x064A | 0x066D..=0x066F | 0x0671..=0x06D5 | 0x06E5 | 0x06E6 | 0x06EE | 0x06EF
                | 0x06FA..=0x0710 | 0x0712..=0x072F | 0x074D..=0x07A5 | 0x07B1..=0x07EA | 0x07F4 | 0x07F5
                | 0x07FA | 0x07FE..=0x0815 | 0x081A | 0x0824 | 0x0828 | 0x0830..=0x0858 | 0x085E..=0x088E
                | 0x08A0..=0x08C9 | 0x200F | 0xFB1D | 0xFB1F..=0xFB28 | 0xFB2A..=0xFD3D | 0xFD50..=0xFDC7
                | 0xFDF0..=0xFDFC | 0xFE70..=0xFEFC
                | 0x10800..=0x1091B | 0x10920..=0x10A00 | 0x10A10..=0x10A35 | 0x10A40..=0x10AE4
                | 0x10AEB..=0x10B35 | 0x10B40..=0x10D23 | 0x10E80..=0x10EA9 | 0x10EAD..=0x10F45
                | 0x10F51..=0x10F81 | 0x10F86..=0x10FF6
                | 0x1E800..=0x1E8CF | 0x1E900..=0x1E943 | 0x1E94B..=0x1EEBB
            )
        })
}

/// A character that is not seen, and that the editor shows a sign for.
pub(crate) fn is_control(unit: u16) -> bool {
    matches!(
        unit,
        0..=8 | 10..=31 | 127 | 0x202A..=0x202E | 0x2066..=0x2069 | 0x200E | 0x200F | 0x061C
    )
}
