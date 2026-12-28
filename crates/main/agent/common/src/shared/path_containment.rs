//! `path-containment.ts`: whether one path is inside another, by their text alone.

use crate::Platform;

/// `comparable(filePath, platform)`: the absolute path, in lower case for Windows.
#[must_use]
pub fn comparable(file_path: &str, platform: Platform) -> String {
    let resolved = platform.resolve(&[file_path]);
    if platform.is_windows() {
        resolved.to_lowercase()
    } else {
        resolved
    }
}

/// `relativeStaysInside(relative)`, for an answer of [`Platform::relative`].
#[must_use]
pub fn relative_stays_inside(relative: &str, platform: Platform) -> bool {
    let leads_out = relative
        .strip_prefix("..")
        .is_some_and(|rest| rest.is_empty() || rest.starts_with(platform.separator()));
    !leads_out && !platform.is_absolute(relative)
}

/// `isLexicallyInside(child, parent, platform)`. A folder is inside itself.
#[must_use]
pub fn is_lexically_inside(child: &str, parent: &str, platform: Platform) -> bool {
    let relative = platform.relative(&comparable(parent, platform), &comparable(child, platform));
    relative.is_empty() || relative_stays_inside(&relative, platform)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_as_the_original_on_each_platform() {
        for platform in [Platform::Windows, Platform::Linux] {
            let fixture = format!("path-containment-{platform}");
            for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), &fixture) {
                let (child, parent): (String, String) = (case.argument(0), case.argument(1));
                case.assert_returns(&(
                    comparable(&child, platform),
                    relative_stays_inside(&child, platform),
                    is_lexically_inside(&child, &parent, platform),
                ));
            }
        }
    }
}
