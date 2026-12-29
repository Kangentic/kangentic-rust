//! Between a hex color and its hue, saturation and brightness, with `react-colorful`'s answers. A text that is no
//! color gives numbers that are none, as it does there.

use kangentic_shared_domain::js;

/// The hue goes to 360, the saturation and the brightness to 100, and the opacity to 1.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hsva {
    pub hue: f64,
    pub saturation: f64,
    pub brightness: f64,
    pub opacity: f64,
}

/// Each to 255, and the opacity to 1.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Rgba([f64; 4]);

/// `parseInt(text, 16)`
fn parse_hex(text: impl Iterator<Item = char>) -> f64 {
    let text: String = text.collect();
    let text = js::trim_start(&text);
    let (sign, text) = match text.strip_prefix('-') {
        Some(rest) => (-1.0, rest),
        None => (1.0, text.strip_prefix('+').unwrap_or(text)),
    };
    let after_prefix = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X"));
    let digits = after_prefix.unwrap_or(text).chars();
    let digits = digits.map_while(|digit| digit.to_digit(16));
    let value = digits.fold(None, |value: Option<f64>, digit| {
        Some(value.unwrap_or_default() * 16.0 + f64::from(digit))
    });
    value.map_or(f64::NAN, |value| sign * value)
}

fn hex_to_rgba(hex: &str) -> Rgba {
    // The library counts and cuts in units of UTF-16. Half of a letter is no digit.
    let units = hex.strip_prefix('#').unwrap_or(hex).encode_utf16();
    let digits: Vec<char> = units
        .map(|unit| char::from_u32(u32::from(unit)).unwrap_or(char::REPLACEMENT_CHARACTER))
        .collect();
    let is_short = digits.len() < 6;
    let part = |index: usize| {
        if is_short {
            let digit = digits.get(index).copied();
            parse_hex(digit.into_iter().chain(digit))
        } else {
            parse_hex(digits.iter().skip(index * 2).take(2).copied())
        }
    };
    let opacity = if matches!(digits.len(), 4 | 8) {
        part(3) / 255.0
    } else {
        1.0
    };
    Rgba([part(0), part(1), part(2), opacity])
}

#[must_use]
pub fn hex_to_hsva(hex: &str) -> Hsva {
    let Rgba([red, green, blue, opacity]) = hex_to_rgba(hex);
    let parts = [red, green, blue];
    // `Math.max` gives no number when one of them is none. `f64::max` leaves that one out.
    if parts.iter().any(|part| part.is_nan()) {
        return Hsva {
            hue: 0.0,
            saturation: 0.0,
            brightness: f64::NAN,
            opacity,
        };
    }
    let most = parts.into_iter().fold(f64::MIN, f64::max);
    let spread = most - parts.into_iter().fold(f64::MAX, f64::min);
    let sixth = if spread <= 0.0 {
        0.0
    } else if most <= red {
        (green - blue) / spread
    } else if most <= green {
        2.0 + (blue - red) / spread
    } else {
        4.0 + (red - green) / spread
    };
    Hsva {
        hue: 60.0 * if sixth < 0.0 { sixth + 6.0 } else { sixth },
        // Below zero for a text such as `#-1-2-3`, which `parseInt` reads.
        saturation: if most == 0.0 {
            0.0
        } else {
            spread / most * 100.0
        },
        brightness: most / 255.0 * 100.0,
        opacity,
    }
}

/// The hex color, with no opacity.
#[must_use]
pub fn hsva_to_hex(color: Hsva) -> String {
    let sixth = color.hue / 360.0 * 6.0;
    let (saturation, brightness) = (color.saturation / 100.0, color.brightness / 100.0);
    let whole = sixth.floor();
    let part = sixth - whole;
    let least = brightness * (1.0 - saturation);
    let falls = brightness * (1.0 - part * saturation);
    let rises = brightness * (1.0 - (1.0 - sixth + whole) * saturation);
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a hue is from 0 to 360"
    )]
    let parts = match whole as u32 % 6 {
        0 => [brightness, rises, least],
        1 => [falls, brightness, least],
        2 => [least, brightness, rises],
        3 => [least, falls, brightness],
        4 => [rises, least, brightness],
        _ => [brightness, least, falls],
    };
    let digits = parts.map(|part| {
        let value = js::round(255.0 * part);
        if value.is_nan() {
            return "NaN".to_owned();
        }
        #[expect(clippy::cast_possible_truncation, reason = "a part is far below 2^31")]
        let value = value as i32;
        let sign = if value < 0 { "-" } else { "" };
        format!("{:0>2}", format!("{sign}{:x}", value.unsigned_abs()))
    });
    format!("#{}", digits.concat())
}

/// The color for a style.
#[must_use]
pub fn hsva_to_hsl_text(color: Hsva) -> String {
    let doubled = (200.0 - color.saturation) * color.brightness / 100.0;
    let saturation = if doubled > 0.0 && doubled < 200.0 {
        let room = if doubled <= 100.0 {
            doubled
        } else {
            200.0 - doubled
        };
        color.saturation * color.brightness / 100.0 / room * 100.0
    } else {
        0.0
    };
    let (hue, saturation) = (js::round(color.hue), js::round(saturation));
    let lightness = js::round(doubled / 2.0);
    format!("hsl({hue}, {saturation}%, {lightness}%)")
}

/// Whether two texts are one color: `#ABC` is `#aabbcc`.
#[must_use]
pub fn is_same_hex(one: &str, other: &str) -> bool {
    one.to_lowercase() == other.to_lowercase() || hex_to_rgba(one) == hex_to_rgba(other)
}
