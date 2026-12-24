//! Reads the end of a file that can be large: `bounded-tail-read.ts`.

use kangentic_remote_link::error::RemoteError;
use kangentic_remote_link::node_error::file_error;

use crate::app::SessionFiles;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BoundedTail {
    pub(crate) content: String,
    pub(crate) truncated: bool,
    pub(crate) total_bytes: u64,
}

/// `readBoundedTail`: the whole file, or its last `max_bytes` from the first whole line on. An error reads as
/// Node words it.
pub(crate) async fn read_bounded_tail(
    files: &dyn SessionFiles,
    path: &str,
    max_bytes: u64,
) -> Result<BoundedTail, RemoteError> {
    let total_bytes = files.size(path).await;
    let total_bytes = total_bytes.map_err(|error| file_error(&error, "stat", Some(path)))?;
    let start = total_bytes.saturating_sub(max_bytes);
    let truncated = start > 0;
    // A small file is read whole, also when it grew in between.
    let most = if truncated { max_bytes } else { u64::MAX };
    let bytes = files.read(path, start, most).await;
    let mut bytes = bytes.map_err(|error| file_error(&error, "open", Some(path)))?;
    if !truncated {
        return Ok(BoundedTail {
            content: text_of(&bytes),
            truncated,
            total_bytes,
        });
    }
    // The original reads into a buffer of zeros, which stay when the file got shorter in between.
    bytes.resize(usize::try_from(max_bytes).unwrap_or(bytes.len()), 0);
    let tail = text_of(&bytes);
    let content = match tail.split_once('\n') {
        Some((_, whole_lines)) => whole_lines.to_owned(),
        None => tail,
    };
    Ok(BoundedTail {
        content,
        truncated,
        total_bytes,
    })
}

fn text_of(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}
