//! What a host says when another installation of the app has it.

/// What [`host_held_sentence`] always has in it.
pub const HOST_HELD_BY_ANOTHER_INSTALLATION: &str = "in use by another Kangentic installation";
pub const HOST_CONNECTION_NOT_UP: &str = "The connection has not come up.";

const HELD_SENTENCE_PREFIX: &str = "This host is in use by another Kangentic installation (";
const HELD_SENTENCE_END: &str = ").";

#[must_use]
pub fn host_held_sentence(owner_label: &str) -> String {
    format!("{HELD_SENTENCE_PREFIX}{owner_label}{HELD_SENTENCE_END}")
}

#[must_use]
pub fn host_held_by_another_installation(detail: Option<&str>) -> bool {
    detail.is_some_and(|detail| detail.contains(HOST_HELD_BY_ANOTHER_INSTALLATION))
}

/// The name of the installation in a [`host_held_sentence`] somewhere in `detail`.
#[must_use]
pub fn owner_label_holding_host(detail: Option<&str>) -> Option<&str> {
    let (_, after) = detail?.split_once(HELD_SENTENCE_PREFIX)?;
    let (label, _) = after.rsplit_once(HELD_SENTENCE_END)?;
    Some(label).filter(|label| !label.is_empty())
}
