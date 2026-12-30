//! Downloads the files of an issue.

use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use futures_util::future::{join_all, try_join_all};
use url::Url;

use super::adapter::{DownloadedAttachment, Downloads};
use crate::error::{BoardError, NetworkFailure};
use crate::js::parse_int;
use crate::outside::{Http, HttpRequest, HttpResponse, header_value};

/// The largest file that is taken.
pub const MAX_ATTACHMENT_SIZE: usize = 10 * 1024 * 1024;
/// How many files are downloaded at once.
pub const DOWNLOAD_CONCURRENCY: usize = 3;
const MAX_REDIRECTS: usize = 3;
/// How long a server may say nothing.
const SILENCE_LIMIT: Duration = Duration::from_secs(30);

/// `mediaTypeFromFilename`. A name without a dot counts as an extension, so `png` is an image.
#[must_use]
pub fn media_type_from_filename(filename: &str) -> &'static str {
    let extension = filename
        .rsplit('.')
        .next()
        .unwrap_or(filename)
        .to_lowercase();
    match extension.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "bmp" => "image/bmp",
        "ico" => "image/x-icon",
        "pdf" => "application/pdf",
        _ => "application/octet-stream",
    }
}

/// `redirectKeepsSignIn`: whether a redirect stays on the server the sign-in is for.
#[must_use]
pub fn redirect_keeps_sign_in(from: &str, to: &str) -> bool {
    let server = |url: &str| {
        let url = Url::parse(url).ok()?;
        Some((
            url.scheme().to_owned(),
            url.host_str()?.to_owned(),
            url.port(),
        ))
    };
    server(from).is_some_and(|from| Some(from) == server(to))
}

/// `downloadFile`: the file, or `None` when it is too large, not there or did not arrive.
///
/// # Errors
///
/// When `url` is not one a file can be downloaded from.
pub async fn download_file(
    http: &dyn Http,
    url: &str,
    filename: &str,
    headers: &[(String, String)],
) -> Result<Option<DownloadedAttachment>, BoardError> {
    let address = Url::parse(url).map_err(|_| BoardError::unexpected_shape("Invalid URL"))?;
    // The original picks its library by how the address starts, and the library checks the scheme.
    let expected = if url.starts_with("https://") {
        "https"
    } else {
        "http"
    };
    if address.scheme() != expected {
        return Err(BoardError::unexpected_shape(format!(
            "Protocol \"{}:\" not supported. Expected \"{expected}:\"",
            address.scheme()
        )));
    }
    Ok(follow(http, url, filename, headers).await)
}

/// Downloads files, each an address and a name, [`DOWNLOAD_CONCURRENCY`] at a time and in order. One that
/// cannot be downloaded is only counted.
pub async fn download_all(
    http: &dyn Http,
    files: &[(String, String)],
    headers: &[(String, String)],
) -> Downloads {
    let mut downloads = Downloads::default();
    for batch in files.chunks(DOWNLOAD_CONCURRENCY) {
        let batch = batch
            .iter()
            .map(|(url, filename)| download_file(http, url, filename, headers));
        for file in join_all(batch).await {
            match file {
                Ok(Some(file)) => downloads.attachments.push(file),
                Ok(None) | Err(_) => downloads.skipped_count += 1,
            }
        }
    }
    downloads
}

/// The same with `Promise.all`: an address no file can be downloaded from fails the whole.
///
/// # Errors
///
/// What [`download_file`] fails with.
pub async fn download_all_or_fail(
    http: &dyn Http,
    files: &[(String, String)],
    headers: &[(String, String)],
) -> Result<Downloads, BoardError> {
    let mut downloads = Downloads::default();
    for batch in files.chunks(DOWNLOAD_CONCURRENCY) {
        let batch = batch
            .iter()
            .map(|(url, filename)| download_file(http, url, filename, headers));
        let files = try_join_all(batch).await?;
        downloads.skipped_count += files.iter().filter(|file| file.is_none()).count();
        downloads.attachments.extend(files.into_iter().flatten());
    }
    Ok(downloads)
}

async fn follow(
    http: &dyn Http,
    url: &str,
    filename: &str,
    headers: &[(String, String)],
) -> Option<DownloadedAttachment> {
    let (mut url, mut headers) = (url.to_owned(), headers.to_vec());
    for _ in 0..=MAX_REDIRECTS {
        let request = HttpRequest {
            headers: headers.clone(),
            follow_redirects: false,
            ..HttpRequest::get(&url)
        };
        let response = in_time(http.send(request)).await?;
        let location =
            header_value(&response.headers, "location").filter(|location| !location.is_empty());
        let (300..=399, Some(location)) = (response.status, location) else {
            let bytes = read_file(response).await?;
            return Some(DownloadedAttachment {
                filename: filename.to_owned(),
                data: STANDARD.encode(&bytes),
                media_type: media_type_from_filename(filename).to_owned(),
                size_bytes: bytes.len(),
                source_url: url,
            });
        };
        let target = Url::parse(&url).ok()?.join(location).ok()?;
        if !matches!(target.scheme(), "http" | "https") {
            return None;
        }
        if !redirect_keeps_sign_in(&url, target.as_str()) {
            headers.retain(|(name, _)| !name.eq_ignore_ascii_case("authorization"));
        }
        url = target.into();
    }
    None
}

async fn read_file(mut response: HttpResponse) -> Option<Vec<u8>> {
    if response.status != 200 {
        return None;
    }
    let announced = header_value(&response.headers, "content-length").and_then(parse_int);
    if announced.is_some_and(|size| size > MAX_ATTACHMENT_SIZE as f64) {
        return None;
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = in_time(response.body.chunk()).await? {
        if bytes.len() + chunk.len() > MAX_ATTACHMENT_SIZE {
            return None;
        }
        bytes.extend_from_slice(&chunk);
    }
    Some(bytes)
}

async fn in_time<T>(answer: impl Future<Output = Result<T, NetworkFailure>>) -> Option<T> {
    tokio::time::timeout(SILENCE_LIMIT, answer).await.ok()?.ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::FakeHttp;
    use async_trait::async_trait;

    fn redirect(to: &str) -> HttpResponse {
        HttpResponse::whole(302, vec![("Location".to_owned(), to.to_owned())], "")
    }

    fn sign_in() -> Vec<(String, String)> {
        vec![
            ("Authorization".to_owned(), "Bearer test-token".to_owned()),
            ("Accept".to_owned(), "*/*".to_owned()),
        ]
    }

    #[test]
    fn answers_as_the_original_does() {
        let load = |name| kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), name);
        for case in load("media-type") {
            case.assert_returns(&media_type_from_filename(&case.argument::<String>(0)));
        }
        for case in load("redirect-keeps-sign-in") {
            let keeps =
                redirect_keeps_sign_in(&case.argument::<String>(0), &case.argument::<String>(1));
            case.assert_returns(&keeps);
        }
    }

    /// The three redirects of `download-file-redirect-auth.test.ts`.
    #[tokio::test]
    async fn sends_the_sign_in_only_to_its_own_server() {
        for (location, second, kept) in [
            (
                "http://files.example/file.png",
                "http://files.example/file.png",
                true,
            ),
            ("/file.png", "http://files.example/file.png", true),
            (
                "http://other.example/file.png",
                "http://other.example/file.png",
                false,
            ),
            (
                "https://files.example/file.png",
                "https://files.example/file.png",
                false,
            ),
        ] {
            let http = FakeHttp::answering([
                redirect(location),
                HttpResponse::whole(200, Vec::new(), "file-bytes"),
            ]);
            let start = "http://files.example/start";
            let file = download_file(&http, start, "file.png", &sign_in())
                .await
                .unwrap()
                .unwrap();
            assert_eq!(
                (file.data.as_str(), file.size_bytes),
                (STANDARD.encode("file-bytes").as_str(), 10)
            );
            assert_eq!(
                (file.media_type.as_str(), file.source_url.as_str()),
                ("image/png", second)
            );
            let requests = http.requests();
            assert_eq!(
                (requests[0].url.as_str(), &requests[0].headers),
                (start, &sign_in())
            );
            assert_eq!(requests[1].url, second);
            assert_eq!(
                requests[1].headers,
                if kept {
                    sign_in()
                } else {
                    sign_in()[1..].to_vec()
                }
            );
            assert!(requests.iter().all(|request| !request.follow_redirects));
        }
    }

    #[tokio::test]
    async fn gives_up_after_three_redirects() {
        let http = FakeHttp::answering((1..=5).map(|hop| redirect(&format!("/{hop}"))));
        assert_eq!(
            download_file(&http, "http://files.example/0", "a.png", &[]).await,
            Ok(None)
        );
        assert_eq!(http.requests().len(), 4);
    }

    #[tokio::test]
    async fn takes_no_file_over_the_limit_whatever_its_header_says() {
        let header = |size: usize| vec![("content-length".to_owned(), size.to_string())];
        let full = vec![0; MAX_ATTACHMENT_SIZE];
        for (response, taken) in [
            (
                HttpResponse::whole(200, header(full.len()), full.clone()),
                true,
            ),
            (
                HttpResponse::whole(200, header(full.len() + 1), "small"),
                false,
            ),
            (
                HttpResponse::whole(200, header(1), [full, vec![0]].concat()),
                false,
            ),
            (HttpResponse::whole(404, Vec::new(), "missing"), false),
            (HttpResponse::whole(302, Vec::new(), "nowhere"), false),
        ] {
            let http = FakeHttp::answering([response]);
            let file = download_file(&http, "https://files.example/a", "a.png", &[]).await;
            assert_eq!(file.unwrap().is_some(), taken);
        }
    }

    #[tokio::test]
    async fn downloads_every_file_it_can_in_order() {
        let http = FakeHttp::answering([
            HttpResponse::whole(200, Vec::new(), "one"),
            HttpResponse::whole(404, Vec::new(), ""),
            HttpResponse::whole(200, Vec::new(), "three"),
            HttpResponse::whole(200, Vec::new(), "five"),
        ]);
        let files = ["1", "2", "3", "no address", "5"].map(|name| {
            let url = if name.len() == 1 {
                format!("https://files.example/{name}")
            } else {
                name.to_owned()
            };
            (url, format!("{name}.png"))
        });
        let downloads = download_all(&http, &files, &[]).await;
        let names: Vec<_> = downloads
            .attachments
            .iter()
            .map(|file| file.filename.as_str())
            .collect();
        assert_eq!(
            (names, downloads.skipped_count),
            (vec!["1.png", "3.png", "5.png"], 2)
        );
    }

    struct Silent;

    #[async_trait]
    impl Http for Silent {
        async fn send(&self, _request: HttpRequest) -> Result<HttpResponse, NetworkFailure> {
            std::future::pending().await
        }
    }

    #[tokio::test(start_paused = true)]
    async fn gives_up_on_a_server_that_says_nothing() {
        let start = tokio::time::Instant::now();
        assert_eq!(
            download_file(&Silent, "https://files.example/a", "a.png", &[]).await,
            Ok(None)
        );
        assert_eq!(start.elapsed(), SILENCE_LIMIT);
    }

    #[tokio::test]
    async fn fails_on_an_address_it_cannot_ask() {
        for (url, message) in [
            ("https://", "Invalid URL"),
            (
                "ftp://files.example/a",
                "Protocol \"ftp:\" not supported. Expected \"http:\"",
            ),
        ] {
            let error = download_file(&Silent, url, "a.png", &[]).await.unwrap_err();
            assert_eq!(
                (error.name(), error.to_string().as_str()),
                ("TypeError", message)
            );
        }
    }

    /// An answer of a server must not make the app read a file of this computer.
    #[tokio::test]
    async fn follows_a_redirect_to_a_web_address_only() {
        let http = FakeHttp::answering([redirect("file:///C:/Users/dev/notes.txt")]);
        let file = download_file(&http, "https://files.example/a", "a.png", &[]).await;
        assert_eq!(file, Ok(None));
        assert_eq!(http.requests().len(), 1);
    }
}
