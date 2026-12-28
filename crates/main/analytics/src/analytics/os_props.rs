//! The system's name and version, as the counts report them.

use std::path::Path;

use serde::Serialize;

use crate::js;
use crate::outside::{Files, Platform};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OperatingSystemProps {
    pub os_name: String,
    pub os_version: String,
}

/// What `/etc/os-release` says.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LinuxRelease {
    pub name: Option<String>,
    pub version_id: Option<String>,
}

const fn ends_line(character: char) -> bool {
    matches!(character, '\n' | '\r' | '\u{2028}' | '\u{2029}')
}

#[must_use]
pub fn parse_os_release(text: &str) -> LinuxRelease {
    let read = |key: &str| {
        let line = text
            .split(ends_line)
            .find_map(|line| line.strip_prefix(key)?.strip_prefix('='))?;
        let value = js::trim(line);
        // A quote comes off only with the same one at the other end.
        let unquoted = ['"', '\'']
            .into_iter()
            .find_map(|quote| value.strip_prefix(quote)?.strip_suffix(quote));
        let value = js::trim(unquoted.unwrap_or(value));
        (!value.is_empty()).then(|| value.to_owned())
    };
    LinuxRelease {
        name: read("NAME"),
        version_id: read("VERSION_ID"),
    }
}

/// macOS's version without the `.0` that was added to a two-part one.
#[must_use]
pub fn mac_product_version(system_version: &str) -> &str {
    let is_number = |part: &str| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit());
    match *system_version.split('.').collect::<Vec<_>>() {
        [major, minor, "0"] if is_number(major) && is_number(minor) => {
            &system_version[..system_version.len() - 2]
        }
        _ => system_version,
    }
}

#[must_use]
pub fn build_operating_system_props(
    platform: Platform,
    kernel_release: &str,
    system_version: &str,
    linux_release: LinuxRelease,
) -> OperatingSystemProps {
    let (os_name, os_version) = match platform {
        Platform::Windows => ("Windows".to_owned(), kernel_release.to_owned()),
        Platform::MacOs => (
            "macOS".to_owned(),
            mac_product_version(system_version).to_owned(),
        ),
        Platform::Linux => (
            linux_release.name.unwrap_or_else(|| "Linux".to_owned()),
            linux_release.version_id.unwrap_or_default(),
        ),
    };
    OperatingSystemProps {
        os_name,
        os_version,
    }
}

/// The version this computer's system gives itself.
pub trait SystemVersion: Send + Sync {
    /// Windows's `10.0.26200`. The other two do not report it.
    fn kernel_release(&self) -> String;

    /// macOS's `15.1` or `15.1.1`. The other two do not report it.
    fn mac_version(&self) -> String;
}

/// The system this program runs on.
#[derive(Debug, Clone, Copy, Default)]
pub struct ThisSystem;

impl SystemVersion for ThisSystem {
    #[cfg(windows)]
    fn kernel_release(&self) -> String {
        let version = windows_version::OsVersion::current();
        format!("{}.{}.{}", version.major, version.minor, version.build)
    }

    #[cfg(not(windows))]
    fn kernel_release(&self) -> String {
        String::new()
    }

    fn mac_version(&self) -> String {
        let property_list =
            std::fs::read_to_string("/System/Library/CoreServices/SystemVersion.plist");
        property_list
            .ok()
            .and_then(|text| product_version(&text).map(str::to_owned))
            .unwrap_or_default()
    }
}

/// `ProductVersion` in macOS's own property list.
fn product_version(property_list: &str) -> Option<&str> {
    let (_, after_key) = property_list.split_once("<key>ProductVersion</key>")?;
    let (_, value) = after_key.split_once("<string>")?;
    value.split_once("</string>").map(|(version, _)| version)
}

/// Reads what the counts say about this computer. A Linux with no `/etc/os-release` is just `Linux`.
#[must_use]
pub fn read_operating_system_props(
    platform: Platform,
    system: &dyn SystemVersion,
    files: &dyn Files,
) -> OperatingSystemProps {
    let linux_release = match platform {
        Platform::Linux => files.read(Path::new("/etc/os-release")).ok(),
        _ => None,
    };
    let linux_release =
        linux_release.map(|bytes| parse_os_release(&String::from_utf8_lossy(&bytes)));
    build_operating_system_props(
        platform,
        &system.kernel_release(),
        &system.mac_version(),
        linux_release.unwrap_or_default(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_version_from_a_mac_property_list() {
        let property_list = "<dict>\n\t<key>ProductName</key>\n\t<string>macOS</string>\n\t<key>ProductVersion</key>\n\t<string>15.1</string>\n</dict>";
        assert_eq!(product_version(property_list), Some("15.1"));
        assert_eq!(product_version("<dict></dict>"), None);
    }

    /// runs-here: reads this computer's version and nothing else.
    #[test]
    #[cfg(windows)]
    fn windows_gives_three_numbers() {
        let release = ThisSystem.kernel_release();
        assert!(release.starts_with("10.0."), "{release}");
        assert_eq!(release.split('.').count(), 3);
    }
}
