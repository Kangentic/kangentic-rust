use kangentic_artifacts::error::ArtifactError;
use kangentic_artifacts::pictures::DrawError;
use kangentic_artifacts::pictures::talk::SelectorMiss;

use super::not_drawn;

/// `PictureCaptureFailed` of `artifact-still.ts`: the agent reads a fixed sentence, and the report gets that name
/// with the browser's own error behind it.
#[test]
fn a_capture_that_failed_keeps_its_name_and_the_browsers_error() {
    let cause = ArtifactError::Refused("the compositor gave up".to_owned());
    let error = not_drawn(DrawError::Capture(cause));
    assert_eq!(error.to_string(), "The picture could not be drawn.");
    let caught = error.caught();
    assert_eq!(caught.error().name.as_deref(), Some("PictureCaptureFailed"));
    let cause = caught.cause().unwrap();
    assert_eq!(cause.error().message, "the compositor gave up");
}

/// A selector that names nothing is the agent's mistake: it is told, and nothing is reported. A failure that is
/// already the app's own goes on as it came.
#[test]
fn a_picture_that_was_asked_for_wrongly_is_a_refusal() {
    let refused = not_drawn(DrawError::Selector(SelectorMiss::Missing));
    assert!(
        matches!(&refused, ArtifactError::Refused(said) if said == "Nothing on the board matches that selector."),
        "{refused:?}"
    );
    let own = not_drawn(DrawError::Other(ArtifactError::Refused("no".to_owned())));
    assert!(
        matches!(&own, ArtifactError::Refused(said) if said == "no"),
        "{own:?}"
    );
}
