//! Whether a release is for this computer, and which of its packages.

use semver::Version;
use url::Url;

use crate::fault::Fault;
use crate::feed::{FeedFile, is_plain_name};

/// Whether a release is newer than this app and runs on this system. It never goes back to an older one.
///
/// # Errors
/// When the version of the release, or of this app, is none.
pub fn is_update(
    here: &str,
    release: &str,
    needs_system: Option<&str>,
    system: &str,
) -> Result<bool, Fault> {
    let version = |text: &str, whose: &str| {
        Version::parse(text).map_err(|_| {
            let message = format!("{whose} does not contain a valid semver version: \"{text}\"");
            Fault::coded("ERR_UPDATER_INVALID_VERSION", message)
        })
    };
    let latest = version(
        release,
        "This file could not be downloaded, or the latest version (from update server)",
    )?;
    let here = version(here, "App version")?;
    if latest.cmp_precedence(&here).is_le() {
        return Ok(false);
    }
    let Some(needed) = needs_system else {
        return Ok(true);
    };
    let (Ok(needed), Ok(system)) = (Version::parse(needed), Version::parse(system)) else {
        tracing::warn!("[UPDATER] Nobody can tell whether version {release} runs on {system}");
        return Ok(true);
    };
    let runs = system.cmp_precedence(&needed).is_ge();
    if !runs {
        tracing::info!("[UPDATER] Version {release} needs system {needed}, and this is {system}");
    }
    Ok(runs)
}

/// A package to download.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wanted {
    pub url: Url,
    /// Its name on this disk.
    pub name: String,
    /// As the feed writes it, in base64.
    pub sha512: String,
}

/// The package with this ending. A release for macOS has one for each processor in one feed, and `processor` is the word in
/// their names.
///
/// # Errors
/// When the release has none, or does not say its hash.
pub fn choose(
    files: &[FeedFile],
    base: &Url,
    ending: &str,
    processor: &str,
) -> Result<Wanted, Fault> {
    let has_ending = |file: &FeedFile| {
        let path = file.url.split(['?', '#']).next().unwrap_or_default();
        path.to_lowercase().ends_with(&format!(".{ending}"))
    };
    // A release that names the new processor of a Mac anywhere has a package for it, or is not whole. Without the word a
    // package is for both, or for Intel, and runs on both.
    let is_new = |file: &FeedFile| file.url.contains("arm64");
    let wants_new = processor == "arm64" && files.iter().any(is_new);
    let is_for_here = |file: &FeedFile| ending != "zip" || is_new(file) == wants_new;
    let fits = files
        .iter()
        .filter(|file| is_for_here(file) && has_ending(file));
    let fits: Vec<&FeedFile> = fits.collect();
    let named = fits.iter().find(|file| file.url.contains(processor));
    let Some(file) = named.or(fits.first()) else {
        let (code, message) = if ending == "zip" {
            ("ERR_UPDATER_ZIP_FILE_NOT_FOUND", "ZIP file not provided")
        } else {
            (
                "ERR_UPDATER_NO_FILES_PROVIDED",
                "No package for this system in the update info",
            )
        };
        return Err(Fault::coded(code, message));
    };
    let sha512 = file.sha512.clone().filter(|hash| !hash.is_empty());
    let sha512 = sha512.ok_or_else(|| {
        let message = "Update info doesn't contain nor sha256 neither sha512 checksum";
        Fault::coded("ERR_UPDATER_NO_CHECKSUM", message)
    })?;
    let url = base
        .join(&file.url)
        .map_err(|_| Fault::new("The update info names a package at no address"))?;
    let name = url.path().rsplit('/').next().unwrap_or_default();
    let name = if is_plain_name(name) {
        name.to_owned()
    } else {
        format!("update.{ending}")
    };
    Ok(Wanted { url, name, sha512 })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_newer_version_is_an_update() {
        let is = |here, release| is_update(here, release, None, "10.0.0").unwrap();
        assert!(is("0.74.0", "0.75.0") && is("0.9.0", "0.10.0") && is("1.0.0-beta.1", "1.0.0"));
        assert!(!is("0.75.0", "0.75.0") && !is("0.75.0", "0.74.9"));
        assert!(!is("1.0.0", "1.0.0-beta.1") && !is("1.0.0+1", "1.0.0+2"));
        for broken in ["", "latest", "1.0"] {
            let refused = is_update("0.74.0", broken, None, "10.0.0").unwrap_err();
            assert_eq!(refused.code.as_deref(), Some("ERR_UPDATER_INVALID_VERSION"));
        }
    }

    #[test]
    fn a_version_for_a_newer_system_is_none_here() {
        let runs = |needs, system| is_update("1.0.0", "2.0.0", Some(needs), system).unwrap();
        assert!(runs("22.0.0", "22.0.0") && runs("22.0.0", "24.1.0"));
        assert!(!runs("22.0.0", "21.6.0"));
        // A kernel with a version of its own kind is not kept from updates.
        assert!(runs("22.0.0", "5.15.0.1-own") && runs("new", "22.0.0"));
    }

    fn file(url: &str) -> FeedFile {
        FeedFile {
            url: url.to_owned(),
            sha512: Some("QUJD".to_owned()),
        }
    }

    fn chosen(files: &[&str], ending: &str, processor: &str) -> Option<String> {
        let files: Vec<_> = files.iter().map(|url| file(url)).collect();
        let base = Url::parse("http://127.0.0.1/v1/").unwrap();
        choose(&files, &base, ending, processor)
            .ok()
            .map(|wanted| wanted.name)
    }

    #[test]
    fn a_computer_gets_the_package_of_its_kind() {
        let some = |name: &str| Some(name.to_owned());
        let linux = ["app_1_amd64.deb", "app-1.x86_64.rpm"];
        assert_eq!(chosen(&linux, "deb", "x64"), some("app_1_amd64.deb"));
        assert_eq!(chosen(&linux, "rpm", "x64"), some("app-1.x86_64.rpm"));
        assert_eq!(chosen(&linux, "exe", "x64"), None);
        let mac = [
            "App-1-arm64-mac.zip",
            "App-1-x64-mac.zip",
            "App-1-arm64.dmg",
        ];
        assert_eq!(chosen(&mac, "zip", "arm64"), some("App-1-arm64-mac.zip"));
        assert_eq!(chosen(&mac, "zip", "x64"), some("App-1-x64-mac.zip"));
        assert_eq!(chosen(&mac[..1], "zip", "x64"), None);
        assert_eq!(
            chosen(&["App-1-mac.zip"], "zip", "x64"),
            some("App-1-mac.zip")
        );
        assert_eq!(
            chosen(&["App-1-mac.zip"], "zip", "arm64"),
            some("App-1-mac.zip")
        );
        // Its own zip is missing, and the one for Intel is no stand-in.
        assert_eq!(chosen(&mac[1..], "zip", "arm64"), None);
    }

    #[test]
    fn a_package_has_an_address_a_plain_name_and_a_hash() {
        let base = Url::parse("http://127.0.0.1/v1/").unwrap();
        let wanted = |url: &str| choose(&[file(url)], &base, "exe", "x64").unwrap();
        let beside = wanted("App-Setup-1.exe");
        assert_eq!(beside.url.as_str(), "http://127.0.0.1/v1/App-Setup-1.exe");
        assert_eq!(beside.name, "App-Setup-1.exe");
        assert_eq!(wanted("http://127.0.0.2/a/b.exe?key=1").name, "b.exe");
        assert_eq!(wanted("a%2F..%2Fb.exe").name, "update.exe");
        let without = FeedFile {
            sha512: None,
            ..file("a.exe")
        };
        let refused = choose(&[without], &base, "exe", "x64").unwrap_err();
        assert_eq!(refused.code.as_deref(), Some("ERR_UPDATER_NO_CHECKSUM"));
    }
}
