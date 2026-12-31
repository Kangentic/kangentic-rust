//! Which identity a build gets. `build.rs` asks it, and the tests of [`super`].

/// Names another identity than the port's own. Only the workflow of a release sets it, and a test looks for any other place.
pub const SWITCH: &str = "KANGENTIC_IDENTITY";

/// The one repository that holds the certificates, and its one workflow that makes a release.
const REPOSITORY: &str = "Kangentic/kangentic";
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
