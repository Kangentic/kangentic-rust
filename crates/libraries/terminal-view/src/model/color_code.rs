//! Colors a program names in an OSC code, and the form a color is reported back in.
//!
//! Follows `common/input/XParseColor.ts` of xterm.js.
//! Copyright (c) 2021 The xterm.js authors. MIT License.

pub type Rgb = [u8; 3];

/// Slots past the 256 of the palette.
pub mod slot {
    pub const FOREGROUND: u16 = 256;
    pub const BACKGROUND: u16 = 257;
    pub const CURSOR: u16 = 258;
}

/// What a program asked of the colors. The page holds the theme, so it answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColorRequest {
    Report(u16),
    Set(u16, Rgb),
    /// None puts the whole palette back.
    Restore(Option<u16>),
}

fn scaled(part: &str, digits: usize) -> Option<u8> {
    let value = u32::from_str_radix(part, 16).ok()?;
    let limit = (1_u32 << (4 * digits)) - 1;
    // Rounds a half up, as Math.round does.
    u8::try_from((value * 510 + limit) / (2 * limit)).ok()
}

fn is_hex(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// `rgb:ff/80/00` with one to four digits each, or `#f80` with three, six, nine or twelve.
#[must_use]
pub fn parse(text: &str) -> Option<Rgb> {
    let text = text.to_lowercase();
    if let Some(parts) = text.strip_prefix("rgb:") {
        let parts: Vec<&str> = parts.split('/').collect();
        let [red, green, blue] = parts.as_slice() else {
            return None;
        };
        let digits = red.len();
        if !(1..=4).contains(&digits)
            || [red, green, blue]
                .iter()
                .any(|part| part.len() != digits || !is_hex(part))
        {
            return None;
        }
        return Some([
            scaled(red, digits)?,
            scaled(green, digits)?,
            scaled(blue, digits)?,
        ]);
    }
    let digits = text.strip_prefix('#')?;
    if !is_hex(digits) || !matches!(digits.len(), 3 | 6 | 9 | 12) {
        return None;
    }
    let width = digits.len() / 3;
    let part = |index: usize| {
        let value =
            u32::from_str_radix(digits.get(width * index..width * (index + 1))?, 16).ok()?;
        let value = match width {
            1 => value << 4,
            2 => value,
            3 => value >> 4,
            _ => value >> 8,
        };
        u8::try_from(value).ok()
    };
    Some([part(0)?, part(1)?, part(2)?])
}

/// The 16 bit form a report uses.
#[must_use]
pub fn report([red, green, blue]: Rgb) -> String {
    format!("rgb:{red:02x}{red:02x}/{green:02x}{green:02x}/{blue:02x}{blue:02x}")
}
