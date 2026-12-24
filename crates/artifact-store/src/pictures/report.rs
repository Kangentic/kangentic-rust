//! The report of a picture that did not draw. Nothing fails then, so it would reach nobody otherwise.

use std::sync::Arc;

use kangentic_analytics_push::analytics::caught::Caught;
use kangentic_analytics_push::analytics::handled_report::{
    ChokepointDetails, ChokepointReporter, ErrorReports, ReportLevel,
};
use kangentic_shared_content::artifacts::viewer_protocol::ViewerShowFailure;

use crate::picture_size::StillPurpose;

/// What a picture is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PictureFor {
    Card,
    Board,
    Copy,
    /// Drawn like a copy.
    Agent,
}

impl PictureFor {
    pub(super) const fn purpose(self) -> StillPurpose {
        match self {
            Self::Card => StillPurpose::Card,
            Self::Board => StillPurpose::Board,
            Self::Copy | Self::Agent => StillPurpose::Copy,
        }
    }

    const fn as_str(self) -> &'static str {
        match self {
            Self::Card => "card",
            Self::Board => "board",
            Self::Copy => "copy",
            Self::Agent => "agent",
        }
    }
}

/// Why the viewer says it failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PictureFailureReason {
    Viewer(ViewerShowFailure),
    NoBoard,
    /// The page wrote something else, which is never sent.
    Unknown,
}

const VIEWER_FAILURES: [ViewerShowFailure; 4] = [
    ViewerShowFailure::NoToken,
    ViewerShowFailure::NotFound,
    ViewerShowFailure::BadManifest,
    ViewerShowFailure::LoadFailed,
];

impl PictureFailureReason {
    pub(super) fn read(text: Option<&str>) -> Self {
        let known = VIEWER_FAILURES
            .into_iter()
            .map(Self::Viewer)
            .chain([Self::NoBoard]);
        known
            .into_iter()
            .find(|reason| Some(reason.as_str()) == text)
            .unwrap_or(Self::Unknown)
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::Viewer(failure) => failure.as_str(),
            Self::NoBoard => "no_board",
            Self::Unknown => "unknown",
        }
    }
}

/// Why there is no picture, when nothing failed on this side.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotDrawn {
    /// The part that was asked for is not on the page.
    OffBoard,
    Failed(PictureFailureReason),
    TimedOut,
    Empty,
}

pub(super) struct PictureReports(ChokepointReporter);

impl PictureReports {
    pub(super) fn new(reports: Arc<dyn ErrorReports>) -> Self {
        Self(ChokepointReporter::new("artifact_picture", reports))
    }

    /// `reportPictureNotDrawn(pictureFor, outcome, reason)`. A part off the board and a version that is gone are
    /// no defects.
    pub(super) fn not_drawn(&self, picture_for: PictureFor, not_drawn: NotDrawn) {
        let (outcome, reason) = match not_drawn {
            NotDrawn::OffBoard
            | NotDrawn::Failed(PictureFailureReason::Viewer(ViewerShowFailure::NotFound)) => return,
            NotDrawn::Failed(reason) => ("failed", Some(reason)),
            NotDrawn::TimedOut => ("timed_out", None),
            NotDrawn::Empty => ("empty", None),
        };
        let picture_for_text = picture_for.as_str();
        let tags = [
            ("picture_for", Some(picture_for_text)),
            ("picture_outcome", Some(outcome)),
            ("picture_reason", reason.map(PictureFailureReason::as_str)),
        ];
        let tags = tags
            .into_iter()
            .filter_map(|(name, value)| Some((name.to_owned(), value?.to_owned())));
        let fingerprint = ["artifact-picture", picture_for_text, outcome].map(str::to_owned);
        let details = ChokepointDetails {
            tags: tags.collect(),
            fingerprint: Some(fingerprint.into()),
            // Somebody is waiting for a copy.
            level: if picture_for == PictureFor::Copy {
                ReportLevel::Error
            } else {
                ReportLevel::Warning
            },
            ..ChokepointDetails::default()
        };
        let error = Caught::named("Error", "The artifact picture did not draw");
        self.0.report(&error, details);
    }
}
