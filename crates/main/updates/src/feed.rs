//! The two files a release and a package say it with: `app-update.yml` in a package names the place of the releases, and
//! `latest*.yml` in a release names its version and its packages.

use serde::Deserialize;
use url::Url;

use kangentic_agent_common::Platform;

use crate::fault::Fault;

/// The file beside a package's own files that says where to look. A package without it never looks.
pub const PLACE_FILE: &str = "app-update.yml";

/// Where the releases are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Place {
    /// A folder on a server. It ends in `/`.
    Folder(Url),
    /// The releases of a repository on GitHub.
    GitHub { owner: String, repo: String },
}

/// What a package says of its updates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Updates {
    pub place: Place,
    /// The folder for downloads, below the user's folder for caches.
    pub cache_folder: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PlaceFile {
    provider: String,
    url: Option<String>,
    owner: Option<String>,
    repo: Option<String>,
    updater_cache_dir_name: Option<String>,
}

impl Updates {
    /// Reads `app-update.yml`.
    ///
    /// # Errors
    /// When it is not one, or names a kind of place that nobody builds a package for.
    pub fn read(text: &str) -> Result<Self, Fault> {
        let broken = |why: &str| Fault::new(format!("Cannot read {PLACE_FILE}: {why}"));
        let file: PlaceFile =
            serde_saphyr::from_str(text).map_err(|_| broken("it is no list of names"))?;
        let place = match (&*file.provider, file.url, file.owner, file.repo) {
            ("generic", Some(url), ..) => {
                let url = Url::parse(&format!("{}/", url.trim_end_matches('/')));
                Place::Folder(url.map_err(|_| broken("its url is none"))?)
            }
            ("github", _, Some(owner), Some(repo)) => Place::GitHub { owner, repo },
            _ => return Err(broken("it names no place")),
        };
        let cache_folder = file
            .updater_cache_dir_name
            .filter(|name| is_plain_name(name))
            .ok_or_else(|| broken("it names no folder for downloads"))?;
        Ok(Self {
            place,
            cache_folder,
        })
    }
}

/// Whether it is the name of one file or folder on every system, and leads nowhere else.
#[must_use]
pub fn is_plain_name(name: &str) -> bool {
    let is_plain = |letter: char| letter.is_ascii_alphanumeric() || "._-+~ ()".contains(letter);
    name.starts_with(|first: char| first.is_ascii_alphanumeric())
        && !name.ends_with(['.', ' '])
        && name.chars().all(is_plain)
}

/// The name of the feed for this computer. Windows and macOS have one for both processors.
#[must_use]
pub fn feed_name(system: Platform, processor: &str) -> &'static str {
    match (system, processor) {
        (Platform::Windows, _) => "latest.yml",
        (Platform::MacOs, _) => "latest-mac.yml",
        (_, "aarch64") => "latest-linux-arm64.yml",
        _ => "latest-linux.yml",
    }
}

/// One package of a release.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct FeedFile {
    /// Its name, or its whole address.
    pub url: String,
    pub sha512: Option<String>,
}

/// What a release says of itself.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Release {
    pub version: String,
    #[serde(default)]
    files: Vec<FeedFile>,
    path: Option<String>,
    sha512: Option<String>,
    pub minimum_system_version: Option<String>,
    pub release_notes: Option<String>,
    pub release_date: Option<String>,
}

impl Release {
    /// Reads a feed that came from `url`.
    ///
    /// # Errors
    /// When it is none. The answer of a server can be a page that asks to sign in, so none of it is in the error.
    pub fn read(text: &str, feed: &str, url: &str) -> Result<Self, Fault> {
        serde_saphyr::from_str(text).map_err(|_| {
            let message = format!(
                "Cannot parse update info from {feed} in the latest release artifacts ({url})"
            );
            Fault::coded("ERR_UPDATER_INVALID_UPDATE_INFO", message)
        })
    }

    /// Its packages. A feed of an old kind has only one, outside of the list.
    ///
    /// # Errors
    /// When it has none.
    pub fn files(&self) -> Result<Vec<FeedFile>, Fault> {
        if !self.files.is_empty() {
            return Ok(self.files.clone());
        }
        let Some(url) = self.path.clone() else {
            let message = "No files provided in the update info";
            return Err(Fault::coded("ERR_UPDATER_NO_FILES_PROVIDED", message));
        };
        Ok(vec![FeedFile {
            url,
            sha512: self.sha512.clone(),
        }])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_package_names_a_folder_or_a_repository() {
        let folder =
            "provider: generic\nurl: http://127.0.0.1:45871\nupdaterCacheDirName: port-updater\n";
        let read = Updates::read(folder).unwrap();
        let place = Place::Folder(Url::parse("http://127.0.0.1:45871/").unwrap());
        assert_eq!(read.place, place);
        assert_eq!(read.cache_folder, "port-updater");
        let github =
            "owner: Somebody\nrepo: app\nprovider: github\nupdaterCacheDirName: app-updater\n";
        let place = Place::GitHub {
            owner: "Somebody".to_owned(),
            repo: "app".to_owned(),
        };
        assert_eq!(Updates::read(github).unwrap().place, place);
        for broken in [
            "",
            "- 1",
            "provider: s3\nupdaterCacheDirName: a",
            "provider: github\nowner: a\nupdaterCacheDirName: a",
            "provider: generic\nurl: here\nupdaterCacheDirName: a",
            "provider: generic\nurl: http://127.0.0.1\nupdaterCacheDirName: ../a",
            "provider: generic\nurl: http://127.0.0.1",
        ] {
            assert!(Updates::read(broken).is_err(), "{broken}");
        }
    }

    #[test]
    fn a_name_leads_to_no_other_folder() {
        for plain in ["App-Setup-1.0.0.exe", "app_1.0_amd64.deb", "App 1 (2).zip"] {
            assert!(is_plain_name(plain), "{plain}");
        }
        for other in [
            "", ".", "..", "../a", "a/b", r"a\b", "a:b", "-i", "a.", "a ", "a\n", "a'b",
        ] {
            assert!(!is_plain_name(other), "{other:?}");
        }
    }

    #[test]
    fn each_system_has_its_feed() {
        let name = |system, processor| feed_name(system, processor);
        assert_eq!(name(Platform::Windows, "x86_64"), "latest.yml");
        assert_eq!(name(Platform::MacOs, "aarch64"), "latest-mac.yml");
        assert_eq!(name(Platform::Linux, "x86_64"), "latest-linux.yml");
        assert_eq!(name(Platform::Linux, "aarch64"), "latest-linux-arm64.yml");
    }

    #[test]
    fn a_feed_as_a_release_has_it() {
        let text = "version: 0.80.0\nfiles:\n  - url: 'App-Setup-0.80.0.exe'\n    sha512: 'QUJD/+8='\n    size: 12\npath: 'App-Setup-0.80.0.exe'\nsha512: 'QUJD/+8='\nminimumSystemVersion: '22.0.0'\nreleaseNotes: \"## New\\n- One: two\"\nreleaseDate: '2027-01-02T03:04:05.000Z'\n";
        let release = Release::read(text, "latest.yml", "http://127.0.0.1/latest.yml").unwrap();
        assert_eq!(release.version, "0.80.0");
        let file = FeedFile {
            url: "App-Setup-0.80.0.exe".to_owned(),
            sha512: Some("QUJD/+8=".to_owned()),
        };
        assert_eq!(release.files().unwrap(), std::slice::from_ref(&file));
        assert_eq!(release.minimum_system_version.as_deref(), Some("22.0.0"));
        assert_eq!(release.release_notes.as_deref(), Some("## New\n- One: two"));
        let date = Some("2027-01-02T03:04:05.000Z");
        assert_eq!(release.release_date.as_deref(), date);

        let old = "version: 0.80.0\npath: App-Setup-0.80.0.exe\nsha512: QUJD/+8=\n";
        let old = Release::read(old, "latest.yml", "").unwrap();
        assert_eq!(old.files().unwrap(), [file]);
        let empty = Release::read("version: 0.80.0", "latest.yml", "").unwrap();
        let none = empty.files().unwrap_err();
        assert_eq!(none.code.as_deref(), Some("ERR_UPDATER_NO_FILES_PROVIDED"));
    }

    #[test]
    fn a_page_in_place_of_a_feed_is_not_told_word_by_word() {
        let page = "<html>sign in, dev@example.com</html>";
        let refused = Release::read(page, "latest.yml", "http://127.0.0.1/a").unwrap_err();
        let code = Some("ERR_UPDATER_INVALID_UPDATE_INFO");
        assert_eq!(refused.code.as_deref(), code);
        assert!(!refused.message.contains("sign in"), "{refused}");
    }
}
