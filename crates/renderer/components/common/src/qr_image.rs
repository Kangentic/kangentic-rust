//! A text as a picture a phone can scan.

pub(super) mod qr_code;

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use dioxus::prelude::*;

use crate::qr_image::qr_code::{QrCodeError, modules};

/// Light modules around the code.
const MARGIN: u32 = 1;

/// The rows of the picture, `true` for dark. It is `width` pixels wide, or the least that shows the code.
///
/// The steps are those of `qrcode/lib/renderer/utils.js`, in the same numbers with a fraction. Where an edge
/// falls on a whole pixel they can come out a hair lower, and then a module is a pixel narrower.
pub fn qr_pixels(value: &str, width: u32) -> Result<Vec<Vec<bool>>, QrCodeError> {
    let (colors, modules) = modules(value)?;
    let with_margin = modules + 2 * MARGIN;
    let scale = if width >= 21 && width >= with_margin {
        f64::from(width) / f64::from(with_margin)
    } else {
        4.0
    };
    let margin = f64::from(MARGIN) * scale;
    let width = whole(f64::from(with_margin) * scale);
    // The module each pixel of a row or a column shows.
    let shown: Vec<Option<u32>> = (0..width)
        .map(|position| {
            let position = f64::from(position);
            let is_inside = position >= margin && position < f64::from(width) - margin;
            is_inside.then(|| whole((position - margin) / scale))
        })
        .collect();
    let is_dark =
        |(row, column): (u32, u32)| colors.get((row * modules + column) as usize) == Some(&true);
    let pixel = |row: Option<u32>, column: Option<u32>| row.zip(column).is_some_and(is_dark);
    let row = |row: &Option<u32>| shown.iter().map(|column| pixel(*row, *column)).collect();
    Ok(shown.iter().map(row).collect())
}

/// `Math.floor` of a number from 0 up.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a place in a small picture"
)]
const fn whole(number: f64) -> u32 {
    number as u32
}

/// The picture as a `data:` address of a bitmap with one bit a pixel.
fn data_url(rows: &[Vec<bool>]) -> Option<String> {
    /// The two headers and the two colors.
    const PIXELS_AT: u32 = 14 + 40 + 8;
    let width = u32::try_from(rows.len()).ok()?;
    // A row ends on a multiple of four bytes.
    let size = width.div_ceil(32) * 4 * width;
    let mut file = Vec::from(*b"BM");
    let mut number = |value: u32| file.extend(value.to_le_bytes());
    number(PIXELS_AT + size);
    number(0);
    number(PIXELS_AT);
    number(40);
    number(width);
    number(width);
    // One plane, and one bit a pixel.
    number(1 | 1 << 16);
    // Not compressed.
    number(0);
    number(size);
    number(0);
    number(0);
    number(2);
    number(0);
    // Light, then dark.
    number(0x00ff_ffff);
    number(0);
    for row in rows.iter().rev() {
        for word in row.chunks(32) {
            let bits = word.iter().enumerate();
            let bits = bits.fold(0, |bits, (place, is_dark)| {
                bits | u32::from(*is_dark) << (31 - place)
            });
            file.extend(bits.to_be_bytes());
        }
    }
    Some(format!(
        "data:image/bmp;base64,{}",
        BASE64_STANDARD.encode(file)
    ))
}

#[component]
pub fn QrImage(
    #[props(into)] value: String,
    #[props(into)] alt: String,
    #[props(default = 220)] size: u32,
    #[props(into)] test_id: Option<String>,
) -> Element {
    let source = use_memo(use_reactive!(|value, size| match qr_pixels(&value, size) {
        Ok(rows) => data_url(&rows),
        Err(error) => {
            // The original leaves the picture out too. The text can hold a key, so it is not written.
            tracing::warn!(%error, "[QrImage] encode failed");
            None
        }
    }));
    let Some(source) = source() else {
        return VNode::empty();
    };
    rsx! {
        img {
            src: source,
            alt,
            width: "{size}",
            height: "{size}",
            class: "rounded-md border border-edge",
            "data-testid": test_id,
        }
    }
}
