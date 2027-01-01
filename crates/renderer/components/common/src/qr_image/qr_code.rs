//! The dark and light modules of a QR code.
//!
//! The `qrcode` crate encodes and corrects. What is here is what it does in another way than the original's
//! package of the same name: how a text is cut into segments, and which mask it gets. The crate would also
//! write some letters outside ASCII as kanji, which a phone reads as another text.

use qrcode::bits::Bits;
use qrcode::canvas::{Canvas, MaskPattern};
use qrcode::ec::construct_codewords;
use qrcode::optimize::{Segment, total_encoded_len};
use qrcode::types::{Mode, QrError};
use qrcode::{Color, EcLevel, Version};
use thiserror::Error;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum QrCodeError {
    #[error("No input text")]
    NoText,
    #[error(transparent)]
    Encode(#[from] QrError),
}

/// The masks in the order the original tries them.
const MASKS: [MaskPattern; 8] = [
    MaskPattern::Checkerboard,
    MaskPattern::HorizontalLines,
    MaskPattern::VerticalLines,
    MaskPattern::DiagonalLines,
    MaskPattern::LargeCheckerboard,
    MaskPattern::Fields,
    MaskPattern::Diamonds,
    MaskPattern::Meadow,
];

/// The modules of the code, row by row, `true` for dark, and how many a row has.
///
/// Each of the masks gives a code that reads the same. The crate rates them a little differently.
pub fn modules(value: &str) -> Result<(Vec<bool>, u32), QrCodeError> {
    if value.is_empty() {
        return Err(QrCodeError::NoText);
    }
    let runs = runs(value.as_bytes());
    let estimated = version_for(&runs).unwrap_or(Version::Normal(40));
    let segments = segments(&runs, estimated);
    let version = version_for(&segments).ok_or(QrError::DataTooLong)?;
    let mut bits = Bits::new(version);
    bits.push_segments(value.as_bytes(), segments.into_iter())?;
    bits.push_terminator(EcLevel::M)?;
    let (data, correction) = construct_codewords(&bits.into_bytes(), version, EcLevel::M)?;
    let mut canvas = Canvas::new(version, EcLevel::M);
    canvas.draw_all_functional_patterns();
    canvas.draw_data(&data, &correction);
    let masked = MASKS.map(|mask| {
        let mut canvas = canvas.clone();
        canvas.apply_mask(mask);
        let colors = canvas.into_colors();
        colors
            .iter()
            .map(|color| *color == Color::Dark)
            .collect::<Vec<bool>>()
    });
    let width = version.width().unsigned_abs();
    let best = masked
        .into_iter()
        .min_by_key(|modules| penalty(modules, width.into()));
    Ok((best.unwrap_or_default(), width.into()))
}

/// The smallest code these segments fit in.
fn version_for(segments: &[Segment]) -> Option<Version> {
    let mut versions = (1..=40).map(Version::Normal);
    versions.find(|version| {
        let room = Bits::new(*version).max_len(EcLevel::M);
        room.is_ok_and(|room| total_encoded_len(segments, *version) <= room)
    })
}

/// The text cut where the kind of its letters changes: `getSegmentsFromString`.
fn runs(text: &[u8]) -> Vec<Segment> {
    let mode = |byte: &u8| match byte {
        b'0'..=b'9' => Mode::Numeric,
        b'A'..=b'Z' | b' ' | b'$' | b'%' | b'*' | b'+' | b'-' | b'.' | b'/' | b':' => {
            Mode::Alphanumeric
        }
        _ => Mode::Byte,
    };
    let mut begin = 0;
    let runs = text.chunk_by(|left, right| mode(left) == mode(right));
    runs.map(|run| {
        let end = begin + run.len();
        let mode = run.first().map_or(Mode::Byte, mode);
        Segment {
            mode,
            begin: std::mem::replace(&mut begin, end),
            end,
        }
    })
    .collect()
}

/// A run of the text written in one of the modes it can be written in.
struct Choice {
    segment: Segment,
    /// The bits of the best way that ends here, and the choice before it.
    cost: usize,
    before: Option<usize>,
    /// How many letters its segment has, for the price of going on in it. The original reads and writes
    /// this while it goes over the ways, so its price is not always the true one.
    last_count: usize,
}

/// Which mode each run gets, for the fewest bits: `buildGraph` and the shortest way through it.
fn segments(runs: &[Segment], version: Version) -> Vec<Segment> {
    let mut groups: Vec<Vec<Choice>> = Vec::new();
    for run in runs {
        let length = run.end - run.begin;
        let mut before = groups.last_mut();
        let modes = [Mode::Numeric, Mode::Alphanumeric, Mode::Byte];
        let group = modes
            .into_iter()
            .filter(|mode| *mode >= run.mode)
            .map(|mode| {
                let segment = Segment { mode, ..*run };
                let alone = segment.encoded_len(version);
                let ways = before
                    .iter_mut()
                    .flat_map(|group| group.iter_mut().enumerate());
                let ways = ways.map(|(index, choice)| {
                    let price = if choice.segment.mode == mode {
                        let count = choice.last_count;
                        choice.last_count += length;
                        mode.data_bits_count(count + length) - mode.data_bits_count(count)
                    } else {
                        choice.last_count = length;
                        alone
                    };
                    (choice.cost + price, choice.cost, index)
                });
                let best = ways.min();
                Choice {
                    segment,
                    cost: best.map_or(alone, |(cost, ..)| cost),
                    before: best.map(|(.., index)| index),
                    last_count: 0,
                }
            });
        let group = group.collect();
        groups.push(group);
    }
    let last = groups.last().into_iter().flatten().enumerate();
    let mut index = last
        .min_by_key(|(_, choice)| choice.cost)
        .map(|(index, _)| index);
    let mut chosen: Vec<Segment> = Vec::new();
    for group in groups.iter().rev() {
        let Some(choice) = index.and_then(|index| group.get(index)) else {
            break;
        };
        match chosen.last_mut() {
            Some(next) if next.mode == choice.segment.mode => next.begin = choice.segment.begin,
            _ => chosen.push(choice.segment),
        }
        index = choice.before;
    }
    chosen.reverse();
    chosen
}

/// How hard a code is to read: `getPenaltyN1` to `getPenaltyN4` of `qrcode/lib/core/mask-pattern.js`.
fn penalty(modules: &[bool], width: usize) -> usize {
    let rows: Vec<Vec<bool>> = modules.chunks(width).map(<[bool]>::to_vec).collect();
    let column = |column: usize| {
        rows.iter()
            .filter_map(|row| row.get(column).copied())
            .collect()
    };
    let columns: Vec<Vec<bool>> = (0..width).map(column).collect();
    let lines = || rows.iter().chain(&columns);
    let runs = lines().flat_map(|line| line.chunk_by(|left, right| left == right));
    let long_runs: usize = runs
        .filter(|run| run.len() >= 5)
        .map(|run| run.len() - 2)
        .sum();
    let blocks = rows
        .iter()
        .zip(rows.iter().skip(1))
        .flat_map(|(row, next)| row.windows(2).zip(next.windows(2)));
    let even_blocks = blocks
        .filter(|(row, next)| row == next && row.first() == row.last())
        .count();
    let finder = |line: &[bool]| {
        let bits = line
            .iter()
            .fold(0, |bits, is_dark| bits << 1 | u32::from(*is_dark));
        matches!(bits, 0x5d0 | 0x05d)
    };
    let finders = lines()
        .flat_map(|line| line.windows(11))
        .filter(|line| finder(line))
        .count();
    let dark = modules.iter().filter(|is_dark| **is_dark).count();
    let twentieths = (dark * 20).div_ceil(modules.len());
    long_runs + 3 * even_blocks + 40 * finders + 10 * twentieths.abs_diff(10)
}
