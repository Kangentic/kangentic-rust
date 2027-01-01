//! Dark or light text on a color the user picked, whichever has more contrast.

use kangentic_shared_domain::js;

const DARK_TEXT: &str = "#18181b";
const LIGHT_TEXT: &str = "#ffffff";

fn channel(value: u8) -> f64 {
    let scaled = f64::from(value) / 255.0;
    if scaled <= 0.03928 {
        scaled / 12.92
    } else {
        ((scaled + 0.055) / 1.055).powf(2.4)
    }
}

fn relative_luminance([red, green, blue]: [u8; 3]) -> f64 {
    0.2126 * channel(red) + 0.7152 * channel(green) + 0.0722 * channel(blue)
}

fn contrast_ratio(first: f64, second: f64) -> f64 {
    (first.max(second) + 0.05) / (first.min(second) + 0.05)
}

/// Reads `#abc` and `#aabbcc`, with or without the `#`.
fn parse_hex(hex: &str) -> Option<[u8; 3]> {
    let hex = js::trim(hex);
    let digits = hex.strip_prefix('#').unwrap_or(hex);
    let is_long = digits.len() == 6;
    if !(is_long || digits.len() == 3) || !digits.bytes().all(|digit| digit.is_ascii_hexdigit()) {
        return None;
    }
    let value = u32::from_str_radix(digits, 16).ok()?;
    if is_long {
        let [_, red, green, blue] = value.to_be_bytes();
        return Some([red, green, blue]);
    }
    let [_, _, red, green_and_blue] = value.to_be_bytes();
    Some([red, green_and_blue >> 4, green_and_blue & 15].map(|digit| digit * 17))
}

/// Whether dark text reads better on this color. True for a text that is no color.
#[must_use]
pub fn prefers_dark_text(fill_hex: &str) -> bool {
    let Some(channels) = parse_hex(fill_hex) else {
        return true;
    };
    let fill = relative_luminance(channels);
    contrast_ratio(fill, relative_luminance([24, 24, 27])) >= contrast_ratio(fill, 1.0)
}

/// The text color to put on this color.
#[must_use]
pub fn readable_text_on(fill_hex: &str) -> &'static str {
    if prefers_dark_text(fill_hex) {
        DARK_TEXT
    } else {
        LIGHT_TEXT
    }
}
