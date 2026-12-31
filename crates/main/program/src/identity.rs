//! Who this app is to the system: its names, its ID and whose place it takes. `identity.json` has two sets, the port's own and
//! the one of the released app, and `build.rs` picks one. Nothing else in the workspace or in a script writes these down.

#[cfg(test)]
mod choice;

/// The app in lists of the system, its folder and its installer. It has no space, because the hook program's path is part of
/// commands that some agents take apart at spaces.
pub const PRODUCT: &str = env!("KANGENTIC_IS_PRODUCT");

/// What a window and a notice say.
pub const TITLE: &str = env!("KANGENTIC_IS_TITLE");

/// For the taskbar of Windows, and the bundle of macOS.
pub const APP_ID: &str = env!("KANGENTIC_IS_APP_ID");

/// Who made it, in the list of installed programs.
pub const PUBLISHER: &str = env!("KANGENTIC_IS_PUBLISHER");

/// What a person types on Linux, the package's name there, and the name of the folder below `Programs` on Windows.
pub const COMMAND: &str = env!("KANGENTIC_IS_COMMAND");

/// Under which name the installer of the Electron app is in the registry of Windows.
pub const OLD_APP: &str = env!("KANGENTIC_IS_OLD_APP");

/// The team that signs on macOS. The port has none.
pub const APPLE_TEAM: &str = env!("KANGENTIC_IS_APPLE_TEAM");

/// The repository on GitHub whose releases are its updates. The port has none, so no package of it ever looks for a version.
pub const UPDATES: &str = env!("KANGENTIC_IS_UPDATES");

/// The file name of the app's program in a package, without its ending. A checkout calls it `kangentic-app`.
pub fn program_on(system: &str) -> &'static str {
    if system == "linux" { COMMAND } else { PRODUCT }
}

#[cfg(test)]
mod tests {
    use super::choice::choose;
    use super::*;
    use serde_json::Value;

    const RELEASE: &str = "Kangentic/kangentic/.github/workflows/rust-release.yml@refs/heads/main";

    fn sets() -> Value {
        serde_json::from_str(include_str!("../identity.json")).unwrap()
    }

    #[test]
    fn a_build_is_the_port_unless_the_release_of_the_desktop_repo_makes_it() {
        assert_eq!(choose(None, None, None), Ok("port"));
        assert_eq!(choose(Some(""), None, None), Ok("port"));
        // The desktop repo's other builds are the port too.
        let desktop = Some("Kangentic/kangentic");
        assert_eq!(choose(None, desktop, Some(RELEASE)), Ok("port"));
        assert_eq!(
            choose(Some("released"), desktop, Some(RELEASE)),
            Ok("released")
        );
        for (repository, workflow) in [
            (None, None),
            (desktop, None),
            (Some("Kangentic/kangentic-rust"), Some(RELEASE)),
            (Some("somebody/kangentic"), Some(RELEASE)),
            (
                desktop,
                Some("Kangentic/kangentic/.github/workflows/rust-ci.yml@refs/heads/main"),
            ),
        ] {
            let no = choose(Some("released"), repository, workflow).unwrap_err();
            assert!(no.contains("rust-release.yml"), "{no}");
        }
        assert!(choose(Some("other"), desktop, Some(RELEASE)).is_err());
    }

    /// A person's macOS updates an app only to one with this ID and this team, and Windows finds the old one by that number.
    #[test]
    fn the_released_set_is_the_app_that_people_have() {
        let released = &sets()["released"];
        let builder = include_str!("../../../../electron-builder.yml");
        for (key, line) in [("app_id", "appId"), ("product", "productName")] {
            let expected = format!("\n{line}: {}\n", released[key].as_str().unwrap());
            let builder = format!("\n{}", builder.replace("\r\n", "\n"));
            assert!(builder.contains(&expected), "{expected}");
        }
        let (owner, repo) = released["updates"]
            .as_str()
            .unwrap()
            .split_once('/')
            .unwrap();
        let place = format!("\npublish:\n  provider: github\n  owner: {owner}\n  repo: {repo}\n");
        assert!(builder.replace("\r\n", "\n").contains(&place), "{place}");
        let package: Value =
            serde_json::from_str(include_str!("../../../../package.json")).unwrap();
        assert_eq!(released["command"], package["name"]);
        assert_eq!(released["publisher"], package["author"]["name"]);
        assert_eq!(released["old_app"], "cf868213-c11a-509c-810e-2eec8c442eae");
        let team = include_str!("../../../../src/shared/release/apple-team-id.json");
        let team: Value = serde_json::from_str(team).unwrap();
        assert_eq!(released["apple_team"], team["teamId"]);
    }

    #[test]
    fn the_two_share_nothing_but_the_kinds_of_names() {
        let sets = sets();
        let (port, released) = (&sets["port"], &sets["released"]);
        let keys = |set: &Value| set.as_object().unwrap().keys().cloned().collect::<Vec<_>>();
        assert_eq!(keys(port), keys(released));
        for key in keys(port) {
            assert_ne!(port[&key], released[&key], "{key}");
        }
        assert_eq!(
            port["product"], PRODUCT,
            "a test is never built as the released app"
        );
        assert_eq!(program_on("linux"), COMMAND);
        assert_eq!(program_on("windows"), PRODUCT);
    }
}
