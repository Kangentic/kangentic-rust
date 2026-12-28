//! What the Publish button shows for the version on screen.

use kangentic_shared_types::{LocalArtifactPublished, Number, ViewerVersionRef};
use serde::Serialize;

/// What the button does, or says.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum PublishButtonState {
    Publish { version: Number },
    Publishing { version: Number },
    Published { version: Number, url: String },
}

impl PublishButtonState {
    /// The version it is about.
    #[must_use]
    pub const fn version(&self) -> Number {
        match self {
            Self::Publish { version } | Self::Publishing { version } | Self::Published { version, .. } => {
                *version
            }
        }
    }
}

/// The button for the version on screen, or nothing where there is none to show.
#[must_use]
pub fn publish_button_state(
    can_publish: bool,
    shown: Option<&ViewerVersionRef>,
    pdf: bool,
    published: Option<&LocalArtifactPublished>,
    publishing_version: Option<Number>,
) -> Option<PublishButtonState> {
    if let Some(version) = publishing_version {
        return Some(PublishButtonState::Publishing { version });
    }
    let Some(ViewerVersionRef::Number(version)) = shown.filter(|_| can_publish && !pdf) else {
        return None;
    };
    let version = *version;
    Some(match published {
        Some(published) if published.version == version => PublishButtonState::Published {
            version,
            url: published.url.clone(),
        },
        _ => PublishButtonState::Publish { version },
    })
}
