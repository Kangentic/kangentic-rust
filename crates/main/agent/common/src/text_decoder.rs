//! Node's `StringDecoder` for UTF-8: text out of bytes that arrive in pieces.

/// Holds back the start of a character until the rest of it arrives.
#[derive(Debug, Clone, Default)]
pub struct Utf8Decoder {
    pending: Vec<u8>,
}

impl Utf8Decoder {
    /// A decoder with nothing held back.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            pending: Vec::new(),
        }
    }

    /// `decoder.write(chunk)`: the text that is complete now. Bad bytes become U+FFFD.
    pub fn write(&mut self, chunk: &[u8]) -> String {
        if chunk.is_empty() {
            return String::new();
        }
        self.pending.extend_from_slice(chunk);
        let complete = self.pending.len() - unfinished(&self.pending);
        let text = String::from_utf8_lossy(&self.pending[..complete]).into_owned();
        self.pending.drain(..complete);
        text
    }

    /// `decoder.end()`: what a character that never finished becomes.
    pub fn end(&mut self) -> String {
        let text = String::from_utf8_lossy(&self.pending).into_owned();
        self.pending.clear();
        text
    }
}

/// How many bytes at the end start a character that needs more.
fn unfinished(bytes: &[u8]) -> usize {
    for (behind, byte) in bytes.iter().rev().take(4).enumerate() {
        let have = behind + 1;
        let needed = match byte {
            0x80..=0xBF => continue,
            0xC0..=0xDF => 2,
            0xE0..=0xEF => 3,
            0xF0..=0xF7 => 4,
            _ => 0,
        };
        return if have < needed { have } else { 0 };
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gives_out_each_piece_as_node() {
        for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "string-decoder") {
            let chunks: Vec<Vec<u8>> = case.argument(0);
            let mut decoder = Utf8Decoder::new();
            let mut pieces: Vec<String> = chunks.iter().map(|chunk| decoder.write(chunk)).collect();
            pieces.extend([decoder.end(), decoder.write(b"b"), decoder.end()]);
            case.assert_returns(&pieces);
        }
    }
}
