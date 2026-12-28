//! The published versions and their notes (`updater-release-history.ts`, `updater-release-notes.ts`).

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::LazyLock;

use futures_util::FutureExt as _;
use futures_util::future::{LocalBoxFuture, Shared};
use kangentic_analytics::analytics::caught::Caught;
use kangentic_shared_domain::release::compare_versions;
use kangentic_shared_types::{Is, ReleaseHistoryEntry, ReleaseHistoryResult};
use regex::Regex;
use serde::Deserialize;
use serde_json::Value;

/// Where the published versions are listed.
pub const RELEASES_URL: &str =
    "https://api.github.com/repos/kangentic/kangentic/releases?per_page=20";

/// `versionFromTag(tag)`
#[must_use]
pub fn version_from_tag(tag: &str) -> &str {
    tag.strip_prefix(['v', 'V']).unwrap_or(tag)
}

/// `parseGitHubReleases(json, runningVersion)`: the newest first. One that is no version of the app is left out, and so
/// is a trial version, unless the app that runs is one itself.
#[must_use]
pub fn parse_github_releases(json: &Value, running_version: &str) -> Vec<ReleaseHistoryEntry> {
    static VERSION: LazyLock<Option<Regex>> =
        LazyLock::new(|| Regex::new(r"^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?$").ok());

    let includes_trials = running_version.contains('-');
    let is = |release: &Value, key: &str| release.get(key) == Some(&Value::Bool(true));
    let text = |release: &Value, key: &str| Some(release.get(key)?.as_str()?.to_owned());
    let mut releases: Vec<ReleaseHistoryEntry> = json
        .as_array()
        .into_iter()
        .flatten()
        .filter(|release| !is(release, "draft") && (includes_trials || !is(release, "prerelease")))
        .filter_map(|release| {
            let tag = text(release, "tag_name")?;
            let version = version_from_tag(&tag);
            let is_version = VERSION
                .as_ref()
                .is_some_and(|pattern| pattern.is_match(version));
            Some(ReleaseHistoryEntry {
                version: is_version.then(|| version.to_owned())?,
                published_at: text(release, "published_at")?,
                body: text(release, "body").unwrap_or_default(),
            })
        })
        .collect();
    releases.sort_by(|left, right| compare_versions(&right.version, &left.version));
    releases
}

/// Where the list comes from.
pub trait Releases {
    /// Fetches [`RELEASES_URL`].
    fn fetch_json(&self, url: &str) -> LocalBoxFuture<'static, Result<Value, Caught>>;

    /// The list did not come.
    fn failed(&self, error: &Caught);
}

/// The list as it was fetched last. It is fetched again only when a version is known that it does not have.
pub struct ReleaseHistory {
    releases: Rc<dyn Releases>,
    running_version: String,
    cached: RefCell<Option<Vec<ReleaseHistoryEntry>>>,
    in_flight: RefCell<Option<Shared<LocalBoxFuture<'static, ReleaseHistoryResult>>>>,
}

fn found(releases: Vec<ReleaseHistoryEntry>) -> ReleaseHistoryResult {
    ReleaseHistoryResult::Ok { ok: Is, releases }
}

impl ReleaseHistory {
    /// `createReleaseHistory(options)`
    #[must_use]
    pub fn new(releases: Rc<dyn Releases>, running_version: String) -> Rc<Self> {
        Rc::new(Self {
            releases,
            running_version,
            cached: RefCell::default(),
            in_flight: RefCell::default(),
        })
    }

    fn is_stale(&self, newest_known_version: Option<&str>) -> bool {
        let cached = self.cached.borrow();
        let Some(cached) = cached.as_ref() else {
            return true;
        };
        let Some(known) = newest_known_version.filter(|version| !version.is_empty()) else {
            return false;
        };
        cached
            .first()
            .is_none_or(|newest| compare_versions(known, &newest.version).is_gt())
    }

    /// `get(newestKnownVersion)`. Those who ask while it is fetched get the same answer. The fetch starts within this
    /// call.
    pub fn get(
        self: &Rc<Self>,
        newest_known_version: Option<&str>,
    ) -> LocalBoxFuture<'static, ReleaseHistoryResult> {
        if !self.is_stale(newest_known_version)
            && let Some(cached) = self.cached.borrow().clone()
        {
            return Box::pin(std::future::ready(found(cached)));
        }
        let mut in_flight = self.in_flight.borrow_mut();
        if let Some(fetch) = &*in_flight {
            return Box::pin(fetch.clone());
        }
        let fetched = self.releases.fetch_json(RELEASES_URL);
        let this = self.clone();
        let fetch: LocalBoxFuture<'static, ReleaseHistoryResult> = Box::pin(async move {
            let result = match fetched.await {
                Ok(json) => {
                    let releases = parse_github_releases(&json, &this.running_version);
                    this.cached.replace(Some(releases.clone()));
                    found(releases)
                }
                Err(error) => {
                    this.releases.failed(&error);
                    ReleaseHistoryResult::Failed { ok: Is }
                }
            };
            this.in_flight.take();
            result
        });
        let fetch = fetch.shared();
        *in_flight = Some(fetch.clone());
        Box::pin(fetch)
    }
}

/// The notes of one version, as the update engine hands them over.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ReleaseNoteEntry {
    pub version: String,
    pub note: Option<String>,
}

/// What the update engine has: the notes of the new version, or of each one since the version that runs.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(untagged)]
pub enum RawReleaseNotes {
    Text(String),
    Entries(Vec<ReleaseNoteEntry>),
}

/// `normalizeReleaseNotes(input)`
#[must_use]
pub fn normalize_release_notes(notes: Option<RawReleaseNotes>) -> String {
    match notes {
        None => String::new(),
        Some(RawReleaseNotes::Text(text)) => text,
        Some(RawReleaseNotes::Entries(entries)) => entries
            .into_iter()
            .filter_map(|entry| entry.note)
            .filter(|note| !note.is_empty())
            .collect::<Vec<_>>()
            .join("\n\n"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::load;
    use serde_json::json;
    use std::cell::Cell;
    use tokio::sync::oneshot;

    #[test]
    fn lists_the_versions_of_the_original() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "github-releases") {
            case.assert_returns(&parse_github_releases(
                &case.argument(0),
                &case.argument::<String>(1),
            ));
        }
        for case in load(env!("CARGO_MANIFEST_DIR"), "release-notes") {
            case.assert_returns(&normalize_release_notes(case.argument(0)));
        }
    }

    type Fetched = Result<Value, Caught>;

    #[derive(Default)]
    struct Server {
        fetches: Cell<usize>,
        answer: RefCell<Option<oneshot::Sender<Fetched>>>,
        failures: RefCell<Vec<String>>,
    }

    impl Releases for Server {
        fn fetch_json(&self, url: &str) -> LocalBoxFuture<'static, Fetched> {
            assert_eq!(url, RELEASES_URL);
            self.fetches.set(self.fetches.get() + 1);
            let (answer, answered) = oneshot::channel();
            self.answer.replace(Some(answer));
            Box::pin(async { answered.await.unwrap() })
        }

        fn failed(&self, error: &Caught) {
            self.failures.borrow_mut().push(error.to_string());
        }
    }

    impl Server {
        fn answers(&self, answer: Fetched) {
            self.answer.take().unwrap().send(answer).unwrap();
        }
    }

    #[test]
    fn fetches_once_until_a_newer_version_is_known() {
        let server = Rc::new(Server::default());
        let history = ReleaseHistory::new(server.clone(), "0.74.0".to_owned());
        let list = json!([{ "tag_name": "v0.74.0", "published_at": "2026-12-01T00:00:00Z" }]);

        let (first, second) = (history.get(None), history.get(Some("0.75.0")));
        assert_eq!(server.fetches.get(), 1);
        server.answers(Err(Caught::named("Error", "no network")));
        for answer in [first, second] {
            assert_eq!(
                json!(answer.now_or_never().unwrap()),
                json!({ "ok": false })
            );
        }
        assert_eq!(*server.failures.borrow(), ["no network"]);

        let after_failure = history.get(None);
        server.answers(Ok(list.clone()));
        let releases = json!({ "ok": true, "releases": [
            { "version": "0.74.0", "publishedAt": "2026-12-01T00:00:00Z", "body": "" },
        ] });
        assert_eq!(json!(after_failure.now_or_never().unwrap()), releases);
        for known in [None, Some(""), Some("0.73.0"), Some("0.74.0")] {
            assert_eq!(json!(history.get(known).now_or_never().unwrap()), releases);
        }
        assert_eq!(server.fetches.get(), 2);

        // The list stays when it cannot be fetched anew.
        let failed = history.get(Some("0.75.0"));
        server.answers(Err(Caught::named("Error", "no network")));
        assert_eq!(
            json!(failed.now_or_never().unwrap()),
            json!({ "ok": false })
        );
        assert_eq!(json!(history.get(None).now_or_never().unwrap()), releases);
        assert_eq!(server.fetches.get(), 3);

        let newer = history.get(Some("0.75.0"));
        assert_eq!(server.fetches.get(), 4);
        server.answers(Ok(json!([])));
        newer.now_or_never().unwrap();
        // A list with nothing in it is asked for again only when a version is known.
        history.get(None).now_or_never().unwrap();
        assert_eq!(server.fetches.get(), 4);
        drop(history.get(Some("0.1.0")));
        assert_eq!(server.fetches.get(), 5);
    }
}
