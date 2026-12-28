//! Finds where a run of plain text ends.

/// The first byte, in UTF-8, of U+0080 to U+00BF. Up to U+009F those are control codes.
const UPPER_CONTROL_LEAD: u8 = 0xC2;
const DELETE: u8 = 0x7F;

const STEP: usize = 8;
const LOW_BITS: u64 = every(0x7F);
const HIGH_BITS: u64 = every(0x80);

/// Eight times the same byte.
const fn every(byte: u8) -> u64 {
    u64::from_ne_bytes([byte; STEP])
}

/// The high bit of each byte that is zero, and no other bit.
const fn zeros(bytes: u64) -> u64 {
    !(((bytes & LOW_BITS) + LOW_BITS) | bytes) & HIGH_BITS
}

/// The high bit of each byte that is below 0x20, DEL, or may start an 8 bit control code.
const fn stops(bytes: u64) -> u64 {
    // Adding 0x60 to seven bits sets the eighth from 0x20 on, and never reaches the next byte.
    let controls = !(((bytes & LOW_BITS) + every(0x60)) | bytes) & HIGH_BITS;
    controls | zeros(bytes ^ every(DELETE)) | zeros(bytes ^ every(UPPER_CONTROL_LEAD))
}

/// Whether the byte at `index` is an 8 bit control code, U+0080 to U+009F.
pub(super) fn is_upper_control(bytes: &[u8], index: usize) -> bool {
    bytes[index] == UPPER_CONTROL_LEAD && bytes.get(index + 1).is_some_and(|next| *next < 0xA0)
}

/// Where the text from `start` on meets a control code or DEL. It looks at eight bytes at a time.
pub(super) fn end_of_run(bytes: &[u8], start: usize) -> usize {
    let mut index = start;
    loop {
        while let Some(eight) = bytes[index..].first_chunk::<STEP>() {
            let found = stops(u64::from_le_bytes(*eight));
            if found != 0 {
                index += found.trailing_zeros() as usize / STEP;
                break;
            }
            index += STEP;
        }
        let Some(&byte) = bytes.get(index) else {
            return index;
        };
        if byte < 0x20 || byte == DELETE || is_upper_control(bytes, index) {
            return index;
        }
        index += 1;
    }
}

/// Where the text of a string code meets a byte `is_end` names, or an 8 bit control code.
pub(super) fn end_of_string(bytes: &[u8], start: usize, is_end: impl Fn(u8) -> bool) -> usize {
    let end =
        (start..bytes.len()).find(|index| is_end(bytes[*index]) || is_upper_control(bytes, *index));
    end.unwrap_or(bytes.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_byte_at_every_place_ends_a_run_or_does_not() {
        for byte in 0..=u8::MAX {
            for next in [0x80, 0x9F, 0xA0, b'x'] {
                for place in 0..20 {
                    let mut bytes = [b'x'; 24];
                    bytes[place] = byte;
                    bytes[place + 1] = next;
                    let ends = byte < 0x20
                        || byte == DELETE
                        || (byte == UPPER_CONTROL_LEAD && next < 0xA0);
                    let expected = if ends { place } else { bytes.len() };
                    assert_eq!(
                        end_of_run(&bytes, 0),
                        expected,
                        "{byte:#x} {next:#x} at {place}"
                    );
                }
            }
        }
        assert_eq!(end_of_run(&[UPPER_CONTROL_LEAD], 0), 1);
        assert_eq!(end_of_run(b"", 0), 0);
    }
}
