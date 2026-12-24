//! Reads the end of a file that can be large: `bounded-tail-read.ts`.

use std::io::SeekFrom;
use std::path::Path;

use tokio::fs::File;
use tokio::io::{AsyncReadExt, AsyncSeekExt};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BoundedTail {
    pub(crate) content: String,
    pub(crate) truncated: bool,
    pub(crate) total_bytes: u64,
}

/// `readBoundedTail`: the whole file, or its last `max_bytes` from the first whole line on.
pub(crate) async fn read_bounded_tail(path: &Path, max_bytes: u64) -> std::io::Result<BoundedTail> {
    let total_bytes = tokio::fs::metadata(path).await?.len();
    if total_bytes <= max_bytes {
        let bytes = tokio::fs::read(path).await?;
        return Ok(BoundedTail {
            content: text_of(&bytes),
            truncated: false,
            total_bytes,
        });
    }
    let mut file = File::open(path).await?;
    file.seek(SeekFrom::Start(total_bytes - max_bytes)).await?;
    let mut bytes = Vec::new();
    file.take(max_bytes).read_to_end(&mut bytes).await?;
    // The original reads into a buffer of zeros, which stay when the file got shorter in between.
    bytes.resize(usize::try_from(max_bytes).unwrap_or(bytes.len()), 0);
    let tail = text_of(&bytes);
    let content = match tail.split_once('\n') {
        Some((_, whole_lines)) => whole_lines.to_owned(),
        None => tail,
    };
    Ok(BoundedTail {
        content,
        truncated: true,
        total_bytes,
    })
}

fn text_of(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}
