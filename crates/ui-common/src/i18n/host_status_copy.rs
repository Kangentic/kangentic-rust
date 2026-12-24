use kangentic_i18n::t;
use kangentic_shared_domain::remote::{HOST_CONNECTION_NOT_UP, owner_label_holding_host};

/// Why a host is not connected, in the session's language. The words of `ssh` itself stay as they are.
#[must_use]
pub fn describe_host_link_detail(detail: Option<&str>) -> Option<String> {
    let detail = detail?;
    if let Some(owner_name) = owner_label_holding_host(Some(detail)) {
        return Some(t!(
            "This host is in use by another Kangentic installation ({ownerName}).",
            ownerName = owner_name
        ));
    }
    if detail == HOST_CONNECTION_NOT_UP {
        return Some(t!("The connection has not come up."));
    }
    Some(detail.to_owned())
}
