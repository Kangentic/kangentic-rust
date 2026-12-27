//! `CSI m`: the color and style codes.
//!
//! Follows `charAttributes` in `common/InputHandler.ts` and `common/buffer/AttributeData.ts` of xterm.js.
//! Copyright (c) 2014 The xterm.js authors. MIT License.

use super::line::{Attributes, Extended, bg_flag, color, fg_flag};
use super::parse::Parameters;

const UNDERLINE_STYLE_MASK: u32 = 0x1C00_0000;
const UNDERLINE_STYLE_SHIFT: u32 = 26;
const COLOR_MASK: u32 = color::MODE_MASK | color::RGB_MASK;
const UNDERLINE_DASHED: u32 = 5;

impl Extended {
    /// 0 none, 1 single, 2 double, 3 curly, 4 dotted, 5 dashed. A link always reads as dashed.
    #[must_use]
    pub const fn underline_style(&self) -> u32 {
        if self.link != 0 {
            UNDERLINE_DASHED
        } else {
            (self.underline & UNDERLINE_STYLE_MASK) >> UNDERLINE_STYLE_SHIFT
        }
    }

    /// The underline's color, packed as a cell's color is.
    #[must_use]
    pub const fn underline_color(&self) -> u32 {
        self.underline & COLOR_MASK
    }

    const fn set_underline_style(&mut self, style: u32) {
        self.underline = (self.underline & !UNDERLINE_STYLE_MASK)
            | ((style << UNDERLINE_STYLE_SHIFT) & UNDERLINE_STYLE_MASK);
    }

    const fn set_underline_color(&mut self, value: u32) {
        self.underline = (self.underline & !COLOR_MASK) | (value & COLOR_MASK);
    }
}

impl Attributes {
    /// Notes in `bg` whether the extended part holds anything.
    pub(super) const fn update_extended(&mut self) {
        if self.extended.underline_style() == 0 && self.extended.link == 0 {
            self.bg &= !bg_flag::HAS_EXTENDED;
        } else {
            self.bg |= bg_flag::HAS_EXTENDED;
        }
    }

    const fn reset_style(&mut self) {
        self.fg = 0;
        self.bg = 0;
        self.extended.set_underline_style(0);
        self.extended.set_underline_color(0);
        self.update_extended();
    }

    const fn set_underline(&mut self, style: u32) {
        let style = if style > 5 { 1 } else { style };
        self.extended.set_underline_style(style);
        if style == 0 {
            self.fg &= !fg_flag::UNDERLINE;
        } else {
            self.fg |= fg_flag::UNDERLINE;
        }
        self.update_extended();
    }

    pub(super) fn apply(&mut self, arguments: &Parameters) {
        let mut index = 0;
        while index < arguments.len() {
            let code = arguments.get(index);
            match code {
                0 => self.reset_style(),
                1 => self.fg |= fg_flag::BOLD,
                2 => self.bg |= bg_flag::DIM,
                3 => self.bg |= bg_flag::ITALIC,
                // A style with no digits, as in `4:`, is a single line too.
                4 => self.set_underline(
                    arguments
                        .parts(index)
                        .first()
                        .map_or(1, |style| u32::try_from(*style).unwrap_or(1)),
                ),
                5 => self.fg |= fg_flag::BLINK,
                7 => self.fg |= fg_flag::INVERSE,
                8 => self.fg |= fg_flag::INVISIBLE,
                9 => self.fg |= fg_flag::STRIKETHROUGH,
                21 => self.set_underline(2),
                22 => {
                    self.fg &= !fg_flag::BOLD;
                    self.bg &= !bg_flag::DIM;
                }
                23 => self.bg &= !bg_flag::ITALIC,
                24 => self.set_underline(0),
                25 => self.fg &= !fg_flag::BLINK,
                27 => self.fg &= !fg_flag::INVERSE,
                28 => self.fg &= !fg_flag::INVISIBLE,
                29 => self.fg &= !fg_flag::STRIKETHROUGH,
                30..=37 => self.fg = palette_16(self.fg, code - 30),
                39 => self.fg &= !COLOR_MASK,
                40..=47 => self.bg = palette_16(self.bg, code - 40),
                49 => self.bg &= !COLOR_MASK,
                38 | 48 | 58 => index += self.set_color(arguments, index),
                53 => self.bg |= bg_flag::OVERLINE,
                55 => self.bg &= !bg_flag::OVERLINE,
                59 => {
                    self.extended.set_underline_color(u32::MAX);
                    self.update_extended();
                }
                90..=97 => self.fg = palette_16(self.fg, (code - 90) | 8),
                100..=107 => self.bg = palette_16(self.bg, (code - 100) | 8),
                221 => self.fg &= !fg_flag::BOLD,
                222 => self.bg &= !bg_flag::DIM,
                _ => {}
            }
            index += 1;
        }
    }

    /// Reads `38;5;n`, `38;2;r;g;b` and their colon forms. Returns how many arguments it took beyond the
    /// first.
    fn set_color(&mut self, arguments: &Parameters, start: usize) -> usize {
        // The target, the kind, the color space, then up to three numbers.
        let mut found = [0_u32; 6];
        let mut space = 0;
        let mut advance = 0;
        loop {
            found[advance + space] = arguments.get(start + advance);
            let parts = arguments.parts(start + advance);
            if !parts.is_empty() {
                for (index, part) in parts.iter().enumerate() {
                    if found[1] == 5 {
                        space = 1;
                    }
                    let Some(slot) = found.get_mut(advance + index + 1 + space) else {
                        break;
                    };
                    // One with no digits is 0.
                    *slot = u32::try_from(*part).unwrap_or(0);
                }
                break;
            }
            if (found[1] == 5 && advance + space >= 2) || (found[1] == 2 && advance + space >= 5) {
                break;
            }
            if found[1] != 0 {
                space = 1;
            }
            advance += 1;
            if start + advance >= arguments.len() || advance + space >= found.len() {
                break;
            }
        }
        let numbers = [found[3], found[4], found[5]];
        match found[0] {
            38 => self.fg = with_color(self.fg, found[1], numbers),
            48 => self.bg = with_color(self.bg, found[1], numbers),
            _ => self.extended.set_underline_color(with_color(
                self.extended.underline_color(),
                found[1],
                numbers,
            )),
        }
        advance
    }
}

const fn palette_16(value: u32, index: u32) -> u32 {
    (value & !COLOR_MASK) | color::PALETTE_16 | index
}

const fn with_color(value: u32, kind: u32, [first, second, third]: [u32; 3]) -> u32 {
    match kind {
        2 => {
            (value & !color::RGB_MASK)
                | color::RGB
                | ((first & 0xFF) << 16)
                | ((second & 0xFF) << 8)
                | (third & 0xFF)
        }
        5 => (value & !COLOR_MASK) | color::PALETTE_256 | (first & 0xFF),
        _ => value,
    }
}
