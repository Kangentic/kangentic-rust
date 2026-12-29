//! Colors as the shaders take them: red, green and blue from 0 to 1, in linear light.
//!
//! Follows `Color.js` and `ColorManagement.js` of three.js.
//! Copyright (c) 2010-2026 three.js authors. MIT License.

pub type Linear = [f64; 3];

/// What three.js shows for a color that it cannot read.
pub const WHITE: Linear = [1.0; 3];

/// A CSS color in one of the two forms a canvas writes its `fillStyle` in: `#rrggbb`, or `rgba(1, 2, 3, 0.5)`,
/// whose last part is ignored. `None` for any other. three.js also reads `#rgb`, percents, `hsl()` and names.
#[must_use]
pub fn from_css(css: &str) -> Option<Linear> {
    let bytes = if let Some(hex) = css.strip_prefix('#') {
        // The number's own reader would take a sign too.
        let is_hex = hex.len() == 6 && hex.bytes().all(|byte| byte.is_ascii_hexdigit());
        let value = u32::from_str_radix(hex, 16).ok().filter(|_| is_hex)?;
        [value >> 16, value >> 8 & 255, value & 255]
    } else {
        let (parts, _) = css
            .strip_prefix("rgba(")
            .or_else(|| css.strip_prefix("rgb("))?
            .split_once(')')?;
        let mut parts = parts.split(',').map(str::trim);
        let bytes = [
            byte(parts.next()?)?,
            byte(parts.next()?)?,
            byte(parts.next()?)?,
        ];
        if !parts.next().is_none_or(is_number) || parts.next().is_some() {
            return None;
        }
        bytes
    };
    Some(bytes.map(|byte| to_linear(f64::from(byte) / 255.0)))
}

fn is_digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit())
}

/// `1`, `0.5` or `.5`.
fn is_number(text: &str) -> bool {
    match text.split_once('.') {
        None => is_digits(text),
        Some((whole, rest)) => (whole.is_empty() || is_digits(whole)) && is_digits(rest),
    }
}

/// Whatever is larger than 255 counts as that, however long it is.
fn byte(text: &str) -> Option<u32> {
    is_digits(text).then(|| text.parse::<u32>().map_or(255, |value| value.min(255)))
}

fn to_linear(part: f64) -> f64 {
    if part < 0.04045 {
        part * 0.077_399_380_8
    } else {
        (part * 0.947_867_298_6 + 0.052_132_701_4).powf(2.4)
    }
}

/// `hue`, `saturation` and `lightness` go from 0 to 1, and a hue outside of that goes around. As in three.js the
/// result counts as linear light already, so it is brighter than the same CSS color.
#[must_use]
pub fn from_hsl(hue: f64, saturation: f64, lightness: f64) -> Linear {
    let hue = hue.rem_euclid(1.0);
    let saturation = saturation.clamp(0.0, 1.0);
    let lightness = lightness.clamp(0.0, 1.0);
    if saturation == 0.0 {
        return [lightness; 3];
    }
    let high = if lightness <= 0.5 {
        lightness * (1.0 + saturation)
    } else {
        lightness + saturation - lightness * saturation
    };
    let low = 2.0 * lightness - high;
    [hue + 1.0 / 3.0, hue, hue - 1.0 / 3.0].map(|at| part_of_hue(low, high, at))
}

fn part_of_hue(low: f64, high: f64, mut at: f64) -> f64 {
    if at < 0.0 {
        at += 1.0;
    }
    if at > 1.0 {
        at -= 1.0;
    }
    if at < 1.0 / 6.0 {
        low + (high - low) * 6.0 * at
    } else if at < 1.0 / 2.0 {
        high
    } else if at < 2.0 / 3.0 {
        low + (high - low) * 6.0 * (2.0 / 3.0 - at)
    } else {
        low
    }
}
