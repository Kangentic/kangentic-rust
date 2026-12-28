//! The colors a terminal draws with.
//!
//! Follows `common/Color.ts` and `browser/services/ThemeService.ts` of xterm.js.
//! Copyright (c) 2019 The xterm.js authors. MIT License.

use std::fmt;

use crate::model::color_code::{ColorRequest, Rgb, report, slot};
use kangentic_shared_domain::js::round;

/// `0xRRGGBBAA`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Color(pub u32);

impl Color {
    #[must_use]
    pub const fn from_rgb([red, green, blue]: Rgb) -> Self {
        Self(u32::from_be_bytes([red, green, blue, 0xFF]))
    }

    /// The low 24 bits hold red, green and blue, as a cell packs them.
    #[must_use]
    pub const fn from_packed(value: u32) -> Self {
        Self((value << 8) | 0xFF)
    }

    #[must_use]
    pub const fn packed(self) -> u32 {
        self.0 >> 8
    }

    #[must_use]
    pub const fn channels(self) -> [u8; 4] {
        self.0.to_be_bytes()
    }

    #[must_use]
    pub const fn is_opaque(self) -> bool {
        self.0 & 0xFF == 0xFF
    }

    #[must_use]
    pub const fn opaque(self) -> Self {
        Self(self.0 | 0xFF)
    }

    #[must_use]
    pub fn with_opacity(self, opacity: f64) -> Self {
        Self((self.0 & 0xFFFF_FF00) | (round(opacity * 255.0) as u32 & 0xFF))
    }

    #[must_use]
    pub fn faded(self, factor: f64) -> Self {
        self.with_opacity(f64::from(self.0 & 0xFF) * factor / 255.0)
    }

    /// `top` over this color. The result is opaque.
    #[must_use]
    pub fn under(self, top: Self) -> Self {
        if top.is_opaque() {
            return top;
        }
        let [_, _, _, alpha] = top.channels();
        let opacity = f64::from(alpha) / 255.0;
        let mut mixed = [0xFF; 4];
        for (index, channel) in mixed.iter_mut().enumerate().take(3) {
            let below = f64::from(self.channels()[index]);
            let above = f64::from(top.channels()[index]);
            *channel = (below + round((above - below) * opacity)) as u8;
        }
        Self(u32::from_be_bytes(mixed))
    }

    /// Reads `#rgb`, `#rgba`, `#rrggbb`, `#rrggbbaa`, `rgb(r, g, b)` and `rgba(r, g, b, a)`. xterm asks the
    /// browser about every other form, so the page has to do that.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        if let Some(digits) = text.strip_prefix('#') {
            if !digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                return None;
            }
            let value = u32::from_str_radix(digits, 16).ok()?;
            let doubled = |shift: u32| ((value >> shift) & 0xF) * 0x11;
            return match digits.len() {
                3 => Some(Self(
                    (doubled(8) << 24) | (doubled(4) << 16) | (doubled(0) << 8) | 0xFF,
                )),
                4 => Some(Self(
                    (doubled(12) << 24) | (doubled(8) << 16) | (doubled(4) << 8) | doubled(0),
                )),
                6 => Some(Self((value << 8) | 0xFF)),
                8 => Some(Self(value)),
                _ => None,
            };
        }
        let inner = text
            .strip_prefix("rgba(")
            .or_else(|| text.strip_prefix("rgb("))?
            .strip_suffix(')')?;
        let parts: Vec<&str> = inner.split(',').map(str::trim).collect();
        let channel = |index: usize| parts.get(index)?.parse::<u8>().ok();
        let alpha = match parts.len() {
            3 => 1.0,
            4 => parts[3].parse::<f64>().ok()?,
            _ => return None,
        };
        Some(Self::from_rgb([channel(0)?, channel(1)?, channel(2)?]).with_opacity(alpha))
    }
}

/// The form a page takes: `#rrggbb`, or `#rrggbbaa` when some of what is below shows through.
impl fmt::Display for Color {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.is_opaque() {
            write!(formatter, "#{:06x}", self.packed())
        } else {
            write!(formatter, "#{:08x}", self.0)
        }
    }
}

/// The colors in the settings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Theme {
    pub foreground: Color,
    pub background: Color,
    pub cursor: Color,
    /// The text under a block cursor.
    pub cursor_accent: Color,
    pub selection: Color,
    /// None is the same as `selection`.
    pub selection_inactive: Option<Color>,
    pub selection_foreground: Option<Color>,
    /// The first 16 of the palette.
    pub palette: [Color; 16],
}

const WHITE: Color = Color(0xFFFF_FFFF);
const BLACK: Color = Color(0x0000_00FF);

impl Default for Theme {
    fn default() -> Self {
        Self {
            foreground: WHITE,
            background: BLACK,
            cursor: WHITE,
            cursor_accent: BLACK,
            selection: Color(0xFFFF_FF4D),
            selection_inactive: None,
            selection_foreground: None,
            palette: [
                0x2E_3436, 0xCC_0000, 0x4E_9A06, 0xC4_A000, 0x34_65A4, 0x75_507B, 0x06_989A,
                0xD3_D7CF, 0x55_5753, 0xEF_2929, 0x8A_E234, 0xFC_E94F, 0x72_9FCF, 0xAD_7FA8,
                0x34_E2E2, 0xEE_EEEC,
            ]
            .map(Color::from_packed),
        }
    }
}

/// The colors in use: the theme, and what a program changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Colors {
    pub foreground: Color,
    pub background: Color,
    pub cursor: Color,
    pub cursor_accent: Color,
    pub selection: Color,
    pub selection_inactive: Color,
    pub selection_foreground: Option<Color>,
    /// The scrollbar's slider at rest, under the mouse, and held.
    pub slider: [Color; 3],
    pub palette: [Color; 256],
}

impl From<&Theme> for Colors {
    fn from(theme: &Theme) -> Self {
        let Theme {
            foreground,
            background,
            ..
        } = *theme;
        Self {
            foreground,
            background,
            cursor: background.under(theme.cursor),
            cursor_accent: background.under(theme.cursor_accent),
            selection: background.under(theme.selection),
            selection_inactive: background
                .under(theme.selection_inactive.unwrap_or(theme.selection)),
            selection_foreground: theme.selection_foreground,
            slider: [0.2, 0.4, 0.5].map(|opacity| foreground.with_opacity(opacity)),
            palette: std::array::from_fn(|index| {
                theme
                    .palette
                    .get(index)
                    .copied()
                    .unwrap_or_else(|| fixed(index as u32))
            }),
        }
    }
}

/// The palette past the first 16: a cube of 216 colors, then 24 grays.
const fn fixed(index: u32) -> Color {
    const STEPS: [u32; 6] = [0, 0x5F, 0x87, 0xAF, 0xD7, 0xFF];
    if index < 232 {
        let index = (index - 16) as usize;
        Color::from_packed(
            (STEPS[index / 36] << 16) | (STEPS[index / 6 % 6] << 8) | STEPS[index % 6],
        )
    } else {
        Color::from_packed((8 + (index - 232) * 10) * 0x01_0101)
    }
}

impl Colors {
    fn at(&mut self, index: u16) -> Option<&mut Color> {
        match index {
            slot::FOREGROUND => Some(&mut self.foreground),
            slot::BACKGROUND => Some(&mut self.background),
            slot::CURSOR => Some(&mut self.cursor),
            _ => self.palette.get_mut(usize::from(index)),
        }
    }

    /// Does what a program asked of the colors, and returns what to answer it. As in xterm, a changed
    /// background leaves the selection's color as it was, and a changed foreground the scrollbar's.
    pub fn apply(&mut self, theme: &Theme, requests: &[ColorRequest]) -> Vec<String> {
        let original = Self::from(theme);
        let mut replies = Vec::new();
        for request in requests {
            match *request {
                ColorRequest::Report(index) => {
                    let Some(color) = self.at(index) else {
                        continue;
                    };
                    let [red, green, blue, _] = color.channels();
                    let name = match index {
                        slot::FOREGROUND => "10".to_owned(),
                        slot::BACKGROUND => "11".to_owned(),
                        slot::CURSOR => "12".to_owned(),
                        _ => format!("4;{index}"),
                    };
                    replies.push(format!("\x1b]{name};{}\x1b\\", report([red, green, blue])));
                }
                ColorRequest::Set(index, rgb) => {
                    if let Some(color) = self.at(index) {
                        *color = Color::from_rgb(rgb);
                    }
                }
                ColorRequest::Restore(None) => self.palette = original.palette,
                ColorRequest::Restore(Some(index)) => {
                    let before = original.clone().at(index).copied();
                    if let (Some(color), Some(before)) = (self.at(index), before) {
                        *color = before;
                    }
                }
            }
        }
        replies
    }
}
