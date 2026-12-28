//! Downloads files where only some of the addresses get the sign-in.

use crate::error::BoardError;
use crate::outside::Http;
use crate::shared::adapter::{DownloadedAttachment, Downloads};
use crate::shared::download_file::{DOWNLOAD_CONCURRENCY, download_file};
use futures_util::future::{join_all, try_join_all};

/// A file to download.
pub struct Wanted {
    pub url: String,
    /// The name to save it under.
    pub filename: String,
    /// The sign-in, for an address that may have it.
    pub headers: Vec<(String, String)>,
}

/// Downloads the files a few at a time and in order. One that cannot be downloaded is only counted.
pub async fn download_each(http: &dyn Http, files: &[Wanted]) -> Downloads {
    let mut downloads = Downloads::default();
    for batch in files.chunks(DOWNLOAD_CONCURRENCY) {
        let batch = batch
            .iter()
            .map(|file| download_file(http, &file.url, &file.filename, &file.headers));
        let batch = join_all(batch).await;
        add(
            &mut downloads,
            batch.into_iter().map(Result::unwrap_or_default).collect(),
        );
    }
    downloads
}

/// The same, for downloads that can fail before they start, when the sign-in cannot be renewed. The first
/// failure fails the whole, as `Promise.all` does.
pub async fn run_downloads(
    downloads: impl IntoIterator<
        Item = impl Future<Output = Result<Option<DownloadedAttachment>, BoardError>>,
    >,
) -> Result<Downloads, BoardError> {
    let mut waiting = downloads.into_iter();
    let mut downloads = Downloads::default();
    loop {
        let batch: Vec<_> = waiting.by_ref().take(DOWNLOAD_CONCURRENCY).collect();
        if batch.is_empty() {
            return Ok(downloads);
        }
        add(&mut downloads, try_join_all(batch).await?);
    }
}

fn add(downloads: &mut Downloads, batch: Vec<Option<DownloadedAttachment>>) {
    downloads.skipped_count += batch.iter().filter(|file| file.is_none()).count();
    downloads.attachments.extend(batch.into_iter().flatten());
}
