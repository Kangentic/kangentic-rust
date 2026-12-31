//! Asks the place of the releases for the latest one.
//!
//! On GitHub that is the release GitHub itself calls the latest, so a trial version finds none of its own kind.

use std::time::Duration;

use serde::Deserialize;
use url::Url;

use crate::fault::Fault;
use crate::feed::{Place, Release};
use crate::net::{Net, REFUSED};

/// How often a server is asked again that nobody listens at, each time a second later than before.
const TRIES_AGAIN: u32 = 3;

/// Far more than any feed has, and far less than the memory of a computer.
const LARGEST_FEED: usize = 10 * 1024 * 1024;

/// A release, and the address its packages are named from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Latest {
    pub release: Release,
    pub base: Url,
}

/// The latest release of a place. `mark` is another one for each question, so that no cache answers it.
///
/// # Errors
/// When nobody answers, or not with a release.
pub async fn latest(net: &dyn Net, place: &Place, feed: &str, mark: &str) -> Result<Latest, Fault> {
    match place {
        Place::Folder(folder) => {
            let base = folder.clone();
            let mut url = join(&base, feed)?;
            url.query_pairs_mut().append_pair("noCache", mark);
            let text = text_of_folder(net, &url, feed).await?;
            let release = Release::read(&text, feed, url.as_str())?;
            Ok(Latest { release, base })
        }
        Place::GitHub { owner, repo } => {
            let releases = format!("https://github.com/{owner}/{repo}/releases/");
            let releases = Url::parse(&releases)
                .map_err(|_| Fault::new("The place of the releases has no address"))?;
            let tag = latest_tag(net, &join(&releases, "latest")?).await?;
            let base = join(&releases, &format!("download/{tag}/"))?;
            let url = join(&base, feed)?;
            let text = text_at(net, &url, None).await;
            let what = format!("Cannot find {feed} in the latest release artifacts ({url})");
            let text = text.map_err(|fault| no_feed(fault, &what, &url))?;
            let release = Release::read(&text, feed, url.as_str())?;
            Ok(Latest { release, base })
        }
    }
}

fn join(base: &Url, name: &str) -> Result<Url, Fault> {
    base.join(name)
        .map_err(|_| Fault::new("The place of the releases has no address"))
}

/// A server that has just been started may need a moment.
async fn text_of_folder(net: &dyn Net, url: &Url, feed: &str) -> Result<String, Fault> {
    let what = format!("Cannot find channel \"{feed}\" update info");
    let mut tries = 0;
    loop {
        let fault = match text_at(net, url, None).await {
            Ok(text) => return Ok(text),
            Err(fault) => no_feed(fault, &what, url),
        };
        if fault != Fault::from(REFUSED) || tries == TRIES_AGAIN {
            return Err(fault);
        }
        tokio::time::sleep(Duration::from_secs(tries.into())).await;
        tries += 1;
    }
}

/// A release without the feed for this system is told apart from a server that is down.
fn no_feed(fault: Fault, what: &str, url: &Url) -> Fault {
    if fault.code.as_deref() != Some("HTTP_ERROR_404") {
        return fault;
    }
    let message = format!(
        "{what}: {}: {}",
        fault.name,
        without_query(&fault.message, url)
    );
    Fault::coded("ERR_UPDATER_CHANNEL_FILE_NOT_FOUND", message)
}

fn without_query(message: &str, url: &Url) -> String {
    let mut plain = url.clone();
    plain.set_query(None);
    message.replace(url.as_str(), plain.as_str())
}

#[derive(Deserialize)]
struct LatestOnGitHub {
    tag_name: String,
}

async fn latest_tag(net: &dyn Net, url: &Url) -> Result<String, Fault> {
    let failed = |why: &str| {
        let message = format!(
            "Unable to find latest version on GitHub ({url}), please ensure a production release exists: {why}"
        );
        Fault::coded("ERR_UPDATER_LATEST_VERSION_NOT_FOUND", message)
    };
    let text = text_at(net, url, Some("application/json"))
        .await
        .map_err(|fault| failed(&format!("{}: {}", fault.name, fault.message)))?;
    let latest: LatestOnGitHub =
        serde_json::from_str(&text).map_err(|_| failed("Error: the answer is no release"))?;
    let is_of_tag = |letter: char| letter.is_ascii_alphanumeric() || "._-+".contains(letter);
    if latest.tag_name.is_empty() || !latest.tag_name.chars().all(is_of_tag) {
        return Err(failed("Error: the release has no plain tag"));
    }
    Ok(latest.tag_name)
}

async fn text_at(net: &dyn Net, url: &Url, accept: Option<&str>) -> Result<String, Fault> {
    let mut answer = net.get(url, accept).await?;
    if !(200..300).contains(&answer.status) {
        return Err(Fault {
            name: "HttpError",
            ..Fault::coded(
                &format!("HTTP_ERROR_{}", answer.status),
                format!("{} \"method: GET url: {url}\"", answer.status),
            )
        });
    }
    let mut text = Vec::new();
    while let Some(piece) = answer.body.piece().await? {
        text.extend(piece);
        if text.len() > LARGEST_FEED {
            return Err(Fault::new("The update info does not end"));
        }
    }
    Ok(String::from_utf8_lossy(&text).into_owned())
}
