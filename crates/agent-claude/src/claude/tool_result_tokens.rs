//! `tool-result-tokens.ts`: about how many tokens the result of a tool costs. Claude does not say.

use base64::Engine;
use base64::alphabet;
use base64::engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig};
use kangentic_shared_domain::js;
use kangentic_shared_types::Number;
use serde_json::Value;

use crate::json;

const IMAGE_PATCH_PIXELS: f64 = 28.0;
const IMAGE_LONG_EDGE_LIMIT: f64 = 2576.0;
/// What an image costs at most, and what one that cannot be read counts as.
pub const IMAGE_TOKEN_CAP: Number = Number::new(4784.0);
/// How far into an image its size is looked for: 64 KB, in characters of base64.
const IMAGE_HEAD_CHARACTERS: usize = (64_usize * 1024).div_ceil(3) * 4;

const LENIENT: GeneralPurpose = GeneralPurpose::new(
    &alphabet::STANDARD,
    GeneralPurposeConfig::new()
        .with_decode_allow_trailing_bits(true)
        .with_decode_padding_mode(DecodePaddingMode::RequireNone),
);

fn estimate_text_tokens(text: &str) -> f64 {
    js::length(text).div_ceil(4) as f64
}

/// The tokens of a `tool_result` block's `content`.
#[must_use]
pub fn estimate_tool_result_tokens(content: Option<&Value>) -> Number {
    let tokens_of_block = |block: &Value| {
        let Some(block) = block.as_object() else {
            return 0.0;
        };
        if json::text(block, "type") == Some("image") {
            estimate_image_tokens(block.get("source")).get()
        } else {
            json::text(block, "text").map_or(0.0, estimate_text_tokens)
        }
    };
    Number::new(match content {
        Some(Value::String(text)) => estimate_text_tokens(text),
        Some(Value::Array(blocks)) => blocks.iter().map(tokens_of_block).sum(),
        _ => 0.0,
    })
}

/// The tokens of an image, from its width and height.
#[must_use]
pub fn estimate_image_tokens(source: Option<&Value>) -> Number {
    let data = source.and_then(|source| source.as_object()?.get("data")?.as_str());
    let Some(size) = data.and_then(read_image_dimensions) else {
        return IMAGE_TOKEN_CAP;
    };
    let (width, height) = (f64::from(size.width), f64::from(size.height));
    let scale = (IMAGE_LONG_EDGE_LIMIT / width.max(height)).min(1.0);
    let patches = |edge: f64| (js::round(edge * scale) / IMAGE_PATCH_PIXELS).ceil();
    Number::new((patches(width) * patches(height)).min(IMAGE_TOKEN_CAP.get()))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct ImageDimensions {
    pub width: u32,
    pub height: u32,
}

impl ImageDimensions {
    fn valid(width: u32, height: u32) -> Option<Self> {
        (width > 0 && height > 0).then_some(Self { width, height })
    }
}

/// `Buffer.from(text, 'base64')`, which passes over what is no base64, takes the URL alphabet too, and ends at the
/// first `=`.
fn decode_base64(text: impl Iterator<Item = char>) -> Vec<u8> {
    let mut compact: String = text
        .take_while(|character| *character != '=')
        .filter_map(|character| match character {
            '-' => Some('+'),
            '_' => Some('/'),
            '+' | '/' => Some(character),
            _ => character.is_ascii_alphanumeric().then_some(character),
        })
        .collect();
    // One character alone is not a whole byte.
    if compact.len() % 4 == 1 {
        compact.pop();
    }
    LENIENT.decode(compact).unwrap_or_default()
}

fn big_endian_u32(bytes: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_be_bytes(*bytes.get(offset..)?.first_chunk()?))
}

fn big_endian_u16(bytes: &[u8], offset: usize) -> Option<u16> {
    Some(u16::from_be_bytes(*bytes.get(offset..)?.first_chunk()?))
}

fn little_endian_u16(bytes: &[u8], offset: usize) -> Option<u16> {
    Some(u16::from_le_bytes(*bytes.get(offset..)?.first_chunk()?))
}

/// The width and height a PNG, GIF or JPEG names in its first bytes.
#[must_use]
pub fn read_image_dimensions(base64: &str) -> Option<ImageDimensions> {
    let head_characters = js::length(base64).min(IMAGE_HEAD_CHARACTERS) / 4 * 4;
    let bytes = decode_base64(js::first_units(base64, head_characters).chars());
    if bytes.len() >= 24 && bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return ImageDimensions::valid(big_endian_u32(&bytes, 16)?, big_endian_u32(&bytes, 20)?);
    }
    if bytes.len() >= 10 && bytes.starts_with(b"GIF8") {
        let (width, height) = (little_endian_u16(&bytes, 6)?, little_endian_u16(&bytes, 8)?);
        return ImageDimensions::valid(width.into(), height.into());
    }
    if bytes.len() >= 4 && bytes.starts_with(&[0xff, 0xd8]) {
        return read_jpeg_dimensions(&bytes);
    }
    None
}

fn read_jpeg_dimensions(bytes: &[u8]) -> Option<ImageDimensions> {
    let mut offset = 2;
    while offset + 9 <= bytes.len() {
        if bytes[offset] != 0xff {
            return None;
        }
        let marker = bytes[offset + 1];
        if marker == 0xff {
            offset += 1;
            continue;
        }
        if matches!(marker, 0xc0..=0xcf) && !matches!(marker, 0xc4 | 0xc8 | 0xcc) {
            let (width, height) = (
                big_endian_u16(bytes, offset + 7)?,
                big_endian_u16(bytes, offset + 5)?,
            );
            return ImageDimensions::valid(width.into(), height.into());
        }
        offset += 2 + usize::from(big_endian_u16(bytes, offset + 2)?);
    }
    None
}
