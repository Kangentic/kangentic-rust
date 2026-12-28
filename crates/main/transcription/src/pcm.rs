//! Sample conversion. The windows capture 16 kHz mono 16-bit sound, and the speech library wants
//! numbers between -1 and 1.

/// Converts one frame.
pub fn int16_to_float32(pcm: &[i16]) -> Vec<f32> {
    pcm.iter().copied().map(to_float).collect()
}

/// Joins frames into one buffer.
pub fn concat_int16_to_float32<Frame: AsRef<[i16]>>(frames: &[Frame]) -> Vec<f32> {
    frames
        .iter()
        .flat_map(|frame| frame.as_ref().iter().copied())
        .map(to_float)
        .collect()
}

fn to_float(sample: i16) -> f32 {
    f32::from(sample) / 32768.0
}
