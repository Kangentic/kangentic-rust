//! What a request asks for, and the fixed words of an answer.

use std::ops::RangeInclusive;

use kangentic_agent_common::Platform;
use kangentic_shared_content::artifacts::canvas_manifest::is_safe_relative_file;
use kangentic_shared_content::artifacts::local_artifacts::{
    ORIGINAL_FOLDER, VERSION_DIGEST_ROUTE, version_of_url_segment,
};
use kangentic_shared_domain::js::{decode_uri_component, trim};
use url::Url;

/// Which files of an artifact an address names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Served {
    Original,
    Version(u32),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArtifactRequest {
    Artifact {
        token: String,
        content: Served,
        file: String,
    },
    Digest {
        token: String,
        version: u32,
    },
    Viewer {
        file: String,
    },
}

/// What an address asks for, or `None` when it names nothing this server has.
#[must_use]
pub fn parse_artifact_request_path(raw_url: &str) -> Option<ArtifactRequest> {
    let address = Url::parse("http://127.0.0.1").ok()?.join(raw_url).ok()?;
    let segments: Vec<String> = address
        .path()
        .split('/')
        .skip(1)
        .map(decode_uri_component)
        .collect::<Option<_>>()?;
    let (route, rest) = segments.split_first()?;
    if route == "viewer" {
        let file = Some(rest.join("/")).filter(|file| !file.is_empty());
        let file = file.unwrap_or_else(|| "index.html".to_owned());
        return is_safe_relative_file(&file).then_some(ArtifactRequest::Viewer { file });
    }
    if route == VERSION_DIGEST_ROUTE {
        let [token, version] = rest else { return None };
        return is_token(token).then_some(ArtifactRequest::Digest {
            token: token.clone(),
            version: version_of_url_segment(version)?,
        });
    }
    let ("a", [token, folder, file @ ..]) = (route.as_str(), rest) else {
        return None;
    };
    if file.is_empty() || !is_token(token) {
        return None;
    }
    let content = if folder == ORIGINAL_FOLDER {
        Served::Original
    } else {
        Served::Version(version_of_url_segment(folder)?)
    };
    let file = file.join("/");
    is_safe_relative_file(&file).then(|| ArtifactRequest::Artifact {
        token: token.clone(),
        content,
        file,
    })
}

fn is_token(text: &str) -> bool {
    text.len() == 48
        && text
            .bytes()
            .all(|byte| matches!(byte, b'a'..=b'f' | b'0'..=b'9'))
}

/// Whether a request names this computer, which one from a page that points a name of its own here does not.
#[must_use]
pub fn is_allowed_host(host: Option<&str>, port: u16) -> bool {
    host.is_some_and(|host| {
        host == format!("127.0.0.1:{port}") || host == format!("localhost:{port}")
    })
}

/// The part of a file a `Range` header asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RequestedRange {
    /// No range, or one this server does not know. The whole file is the answer.
    Whole,
    Span(RangeInclusive<u64>),
    Unsatisfiable,
}

#[must_use]
pub fn requested_range(header: Option<&str>, length: u64) -> RequestedRange {
    let whole = RequestedRange::Whole;
    let Some((first, last)) = header
        .and_then(|header| trim(header).strip_prefix("bytes="))
        .and_then(|span| span.split_once('-'))
    else {
        return whole;
    };
    let is_digits = |text: &str| text.bytes().all(|byte| byte.is_ascii_digit());
    if !is_digits(first) || !is_digits(last) || (first.is_empty() && last.is_empty()) {
        return whole;
    }
    // Digits that do not fit are past the end of any file.
    let number = |digits: &str| digits.parse::<u64>().unwrap_or(u64::MAX);
    let Some(end_of_file) = length.checked_sub(1) else {
        return RequestedRange::Unsatisfiable;
    };
    let (start, end) = if first.is_empty() {
        match number(last) {
            0 => return RequestedRange::Unsatisfiable,
            suffix => (length.saturating_sub(suffix), end_of_file),
        }
    } else if last.is_empty() {
        (number(first), end_of_file)
    } else {
        (number(first), number(last).min(end_of_file))
    };
    if start > end {
        return RequestedRange::Unsatisfiable;
    }
    RequestedRange::Span(start..=end)
}

#[must_use]
pub fn content_type_of(file: &str) -> &'static str {
    match Platform::Linux.extname(file).to_lowercase().as_str() {
        ".html" | ".htm" => "text/html; charset=utf-8",
        ".css" => "text/css; charset=utf-8",
        ".js" | ".mjs" => "text/javascript; charset=utf-8",
        ".json" => "application/json; charset=utf-8",
        ".svg" => "image/svg+xml",
        ".png" => "image/png",
        ".jpg" | ".jpeg" => "image/jpeg",
        ".gif" => "image/gif",
        ".webp" => "image/webp",
        ".avif" => "image/avif",
        ".ico" => "image/x-icon",
        ".pdf" => PDF,
        ".woff" => "font/woff",
        ".woff2" => "font/woff2",
        ".ttf" => "font/ttf",
        ".otf" => "font/otf",
        ".txt" | ".md" => "text/plain; charset=utf-8",
        ".bmp" => "image/bmp",
        ".jxl" => "image/jxl",
        ".mp4" | ".m4v" => "video/mp4",
        ".webm" => "video/webm",
        ".mov" => "video/quicktime",
        ".ogv" => "video/ogg",
        ".mp3" => "audio/mpeg",
        ".m4a" => "audio/mp4",
        ".aac" => "audio/aac",
        ".wav" => "audio/wav",
        ".flac" => "audio/flac",
        ".ogg" | ".oga" | ".opus" => "audio/ogg",
        _ => "application/octet-stream",
    }
}

pub(super) const PDF: &str = "application/pdf";

pub(super) fn is_page(content_type: &str) -> bool {
    content_type.starts_with("text/html")
}

pub(super) fn is_media(content_type: &str) -> bool {
    content_type.starts_with("video/") || content_type.starts_with("audio/")
}

/// The policy of an artifact's file. Its page has an origin of its own, so the server is named and never
/// `'self'`, and nothing in it reaches the network.
#[must_use]
pub fn artifact_file_csp(origin: &str) -> String {
    format!(
        "default-src {origin} 'unsafe-inline' data: blob:; \
         script-src {origin} 'unsafe-inline' 'unsafe-eval' data: blob:; \
         connect-src 'none'; form-action 'none'; frame-ancestors {origin}; sandbox allow-scripts"
    )
}

/// The policy of a PDF. A sandbox would keep the browser's own PDF viewer from showing it.
#[must_use]
pub fn artifact_pdf_csp(origin: &str) -> String {
    format!("default-src 'none'; connect-src 'none'; form-action 'none'; frame-ancestors {origin}")
}

/// The policy of the viewer page. The original's has no `script-src`: this viewer is WebAssembly, which a browser
/// starts only where a policy allows it.
pub const VIEWER_CSP: &str = "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; \
    style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; connect-src 'self'; frame-src 'self'; \
    frame-ancestors 'none'";

/// A tag that changes with a file's size and time, or `None` for a file whose time is not known.
#[must_use]
pub fn entity_tag_of(size: u64, modified_ms: Option<f64>) -> Option<String> {
    let modified_ms = modified_ms?.floor();
    let sign = if modified_ms < 0.0 { "-" } else { "" };
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a whole number of milliseconds with no sign"
    )]
    let modified = modified_ms.abs() as u64;
    Some(format!("\"{size:x}-{sign}{modified:x}\""))
}
