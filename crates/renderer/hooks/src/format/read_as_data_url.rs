//! A file as a `data:` URL: `lib/read-as-data-url.ts`.
//!
//! The original gives a `Blob` to a `FileReader`. The bytes are at hand here, so nothing has to be read, and
//! nothing can fail.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;

/// `mime_type` can be empty, or anything else a `Blob` takes.
#[must_use]
pub fn read_as_data_url(bytes: &[u8], mime_type: &str) -> String {
    let is_readable =
        !mime_type.is_empty() && mime_type.bytes().all(|byte| (b' '..=b'~').contains(&byte));
    let mime_type = if is_readable {
        mime_type.to_ascii_lowercase()
    } else {
        "application/octet-stream".to_owned()
    };
    format!("data:{mime_type};base64,{}", STANDARD.encode(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What Chromium 156 gave for each. Node, which records the other originals, has no `FileReader`.
    #[test]
    fn writes_what_the_browser_does() {
        let bytes: &[u8] = &[1, 2, 3, 250];
        let cases: [(&[u8], &str, &str); 9] = [
            (&[], "", "data:application/octet-stream;base64,"),
            (&[], "image/png", "data:image/png;base64,"),
            (bytes, "", "data:application/octet-stream;base64,AQID+g=="),
            (bytes, "image/png", "data:image/png;base64,AQID+g=="),
            (bytes, "IMAGE/SVG+XML", "data:image/svg+xml;base64,AQID+g=="),
            (
                b"A",
                "text/plain;charset=UTF-8",
                "data:text/plain;charset=utf-8;base64,QQ==",
            ),
            (b"A", "a b, c", "data:a b, c;base64,QQ=="),
            (b"A", "image/é", "data:application/octet-stream;base64,QQ=="),
            (b"A", " ", "data: ;base64,QQ=="),
        ];
        for (bytes, mime_type, url) in cases {
            assert_eq!(read_as_data_url(bytes, mime_type), url, "{mime_type:?}");
        }
    }
}
