//! Which identity a build gets. `build.rs` asks it, and the tests of [`super`].

/// Names another identity than the port's own. Only the workflow of a release sets it, and a test looks for any other place.
pub const SWITCH: &str = "KANGENTIC_IDENTITY";

/// The one repository that holds the certificates.
const REPOSITORY: &str = "Kangentic/kangentic";

/// Its one workflow that makes a release. The tests take the name from here, those in TypeScript too.
const WORKFLOW: &str = ".github/workflows/rust-release.yml";

/// The name in `identity.json`. A program with the identity of the released app takes the place of the one people have, so no
/// computer of a developer and no trial builds one.
pub fn choose(
    named: Option<&str>,
    repository: Option<&str>,
    workflow: Option<&str>,
) -> Result<&'static str, String> {
    match named {
        None | Some("" | "port") => Ok("port"),
        Some("released") => {
            let ours = format!("{REPOSITORY}/{WORKFLOW}@");
            let is_release = repository == Some(REPOSITORY)
                && workflow.is_some_and(|workflow| workflow.starts_with(&ours));
            if is_release {
                Ok("released")
            } else {
                Err(format!(
                    "only {WORKFLOW} in {REPOSITORY} builds with the identity of the released app"
                ))
            }
        }
        Some(other) => Err(format!("{SWITCH} names no identity: {other}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_build_is_the_port_unless_the_release_of_the_desktop_repo_makes_it() {
        let release = format!("{REPOSITORY}/{WORKFLOW}@refs/heads/main");
        let release = Some(release.as_str());
        assert_eq!(choose(None, None, None), Ok("port"));
        assert_eq!(choose(Some(""), None, None), Ok("port"));
        // The desktop repo's other builds are the port too.
        let desktop = Some(REPOSITORY);
        assert_eq!(choose(None, desktop, release), Ok("port"));
        assert_eq!(choose(Some("released"), desktop, release), Ok("released"));
        for (repository, workflow) in [
            (None, None),
            (desktop, None),
            (Some("Kangentic/kangentic-rust"), release),
            (Some("somebody/kangentic"), release),
            (
                desktop,
                Some("Kangentic/kangentic/.github/workflows/rust-ci.yml@refs/heads/main"),
            ),
        ] {
            let no = choose(Some("released"), repository, workflow).unwrap_err();
            assert!(no.contains(WORKFLOW), "{no}");
        }
        assert!(choose(Some("other"), desktop, release).is_err());
    }
}
