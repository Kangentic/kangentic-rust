//! The name of the browser profile a pane keeps its cookies and storage in.
//!
//! The original names a cookie jar after its project and task (`browser-partition.ts`), so a cleanup can
//! read the owner back from the name. A task's jar name is 69 characters, and a name here has 64 at most, because it is a
//! part of the path of every file that the browser keeps. So the two ids are written in base 36 instead of base 16, which
//! makes 54 characters. The other jar names fit as they are.

use std::fmt;

use serde::{Deserialize, Serialize};

const PREFIX: &str = "kng-";
/// The jar every pane without a project shares (`LEGACY_BROWSER_PARTITION_DIR_NAME`).
const SHARED_JAR: &str = "kangentic-browser";
const MAX_LENGTH: usize = 64;
/// What stands before the name of a profile in its folder's. Folders on disk have it, so it stays.
const FOLDER_PREFIX: &str = "WV2Profile_";
const ID_HEX_LENGTH: usize = 32;
/// Digits a 128-bit id takes in base 36.
const ID_SHORT_LENGTH: usize = 25;
const SHORT_BASE: u32 = 36;

/// A name that can be a folder on every system, and reads back as the jar name it came from. As JSON it is that jar name.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct ProfileName {
    jar: String,
    name: String,
}

/// The jar name cannot be a profile.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{jar:?} cannot name a browser profile")]
pub struct ProfileNameRefused {
    pub jar: String,
}

impl ProfileName {
    /// The profile for a cookie jar, by the name the original gives its folder: `kng-<project>-<task>`,
    /// `kng-<project>-identity`, `kng-<project>-terminals` or `kangentic-browser`.
    ///
    /// # Errors
    /// When the name is not one of those shapes, has a capital letter (Windows and macOS ignore case, so two
    /// jars could share a folder), or is too long.
    pub fn from_jar(jar: &str) -> Result<Self, ProfileNameRefused> {
        let refused = || ProfileNameRefused {
            jar: jar.to_owned(),
        };
        let name = match shorten(jar) {
            Some(short) => short,
            // A jar already in the short form would read back as another jar.
            None if is_plain_jar(jar) && lengthen(jar).is_none() => jar.to_owned(),
            None => return Err(refused()),
        };
        Ok(Self {
            jar: jar.to_owned(),
            name,
        })
    }

    /// The profile a folder on disk belongs to, or `None` when these panes did not make it.
    #[must_use]
    pub fn from_folder(folder: &str) -> Option<Self> {
        let name = folder.strip_prefix(FOLDER_PREFIX)?;
        Self::from_jar(&lengthen(name).unwrap_or_else(|| name.to_owned()))
            .ok()
            .filter(|profile| profile.name == name)
    }

    /// The name of the folder the browser keeps the profile in.
    #[must_use]
    pub fn folder(&self) -> String {
        format!("{FOLDER_PREFIX}{}", self.name)
    }

    /// The jar name the original uses.
    #[must_use]
    pub fn jar(&self) -> &str {
        &self.jar
    }

    /// The profile's own name, without what its folder adds.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.name
    }
}

impl TryFrom<String> for ProfileName {
    type Error = ProfileNameRefused;

    fn try_from(jar: String) -> Result<Self, ProfileNameRefused> {
        Self::from_jar(&jar)
    }
}

impl From<ProfileName> for String {
    fn from(profile: ProfileName) -> Self {
        profile.jar
    }
}

impl fmt::Display for ProfileName {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.jar)
    }
}

/// `kng-<project>-<task>` with both ids in base 36 and no separator between them.
fn shorten(jar: &str) -> Option<String> {
    let (project, task) = jar.strip_prefix(PREFIX)?.split_once('-')?;
    Some(format!("{PREFIX}{}{}", short_id(project)?, short_id(task)?))
}

fn lengthen(name: &str) -> Option<String> {
    let ids = name.strip_prefix(PREFIX)?;
    if ids.len() != ID_SHORT_LENGTH * 2 || !ids.is_ascii() {
        return None;
    }
    let (project, task) = ids.split_at(ID_SHORT_LENGTH);
    Some(format!("{PREFIX}{}-{}", long_id(project)?, long_id(task)?))
}

fn short_id(hex: &str) -> Option<String> {
    let is_id = hex.len() == ID_HEX_LENGTH
        && hex
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'));
    let mut rest = is_id.then(|| u128::from_str_radix(hex, 16).ok())??;
    let mut digits = Vec::with_capacity(ID_SHORT_LENGTH);
    for _ in 0..ID_SHORT_LENGTH {
        let digit = u32::try_from(rest % u128::from(SHORT_BASE)).ok()?;
        digits.push(char::from_digit(digit, SHORT_BASE)?);
        rest /= u128::from(SHORT_BASE);
    }
    Some(digits.iter().rev().collect())
}

fn long_id(short: &str) -> Option<String> {
    let is_id = short
        .bytes()
        .all(|byte| byte.is_ascii_digit() || byte.is_ascii_lowercase());
    let id = is_id.then(|| u128::from_str_radix(short, SHORT_BASE).ok())??;
    Some(format!("{id:032x}"))
}

fn is_plain_jar(jar: &str) -> bool {
    let known = jar == SHARED_JAR
        || jar
            .strip_prefix(PREFIX)
            .is_some_and(|rest| !rest.is_empty());
    let allowed = |byte: u8| {
        byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'-' | b'_')
    };
    known && jar.len() <= MAX_LENGTH && jar.bytes().all(allowed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    const PROJECT: &str = "0f8fad5bd9cb469fa16570867728950e";
    const TASK: &str = "7c9e6679742540de944be07fc1f90ae7";

    #[test]
    fn a_tasks_jar_fits_and_reads_back() {
        let jar = format!("kng-{PROJECT}-{TASK}");
        assert_eq!(jar.len(), 69);
        let profile = ProfileName::from_jar(&jar).unwrap();
        assert_eq!(profile.as_str().len(), 54);
        assert!(profile.folder().starts_with("WV2Profile_kng-"));
        assert_eq!(profile.jar(), jar);
        assert_eq!(ProfileName::from_folder(&profile.folder()), Some(profile));
    }

    #[test]
    fn the_other_jars_keep_their_names() {
        for jar in [
            format!("kng-{PROJECT}-identity"),
            format!("kng-{PROJECT}-terminals"),
            "kangentic-browser".to_owned(),
        ] {
            let profile = ProfileName::from_jar(&jar).unwrap();
            assert_eq!(profile.as_str(), jar);
            assert_eq!(ProfileName::from_folder(&profile.folder()), Some(profile));
        }
    }

    #[test]
    fn refuses_a_name_that_is_too_long_or_could_be_mixed_up() {
        let short = ProfileName::from_jar(&format!("kng-{PROJECT}-{TASK}")).unwrap();
        for jar in [
            String::new(),
            "default".to_owned(),
            "kng-".to_owned(),
            "kng-a.".to_owned(),
            "kng-Capital".to_owned(),
            "kng-\u{e9}".to_owned(),
            format!("kng-{}", "a".repeat(61)),
            format!("persist:kng-{PROJECT}-{TASK}"),
            format!("kng-{}-{TASK}", PROJECT.to_uppercase()),
            short.as_str().to_owned(),
        ] {
            let refused = ProfileName::from_jar(&jar);
            assert_eq!(refused, Err(ProfileNameRefused { jar }));
        }
    }

    #[test]
    fn a_folder_the_browser_made_is_no_profile_of_ours() {
        for folder in [
            "",
            "Default",
            "Crashpad",
            "kangentic-browser",
            "WV2Profile_",
            "WV2Profile_other",
        ] {
            assert_eq!(ProfileName::from_folder(folder), None, "{folder}");
        }
    }

    proptest! {
        #[test]
        fn every_pair_of_ids_reads_back(project in any::<u128>(), task in any::<u128>()) {
            let jar = format!("kng-{project:032x}-{task:032x}");
            let profile = ProfileName::from_jar(&jar).unwrap();
            prop_assert!(profile.as_str().len() <= MAX_LENGTH);
            prop_assert_eq!(profile.jar(), jar);
            prop_assert_eq!(ProfileName::from_folder(&profile.folder()), Some(profile));
        }
    }
}
