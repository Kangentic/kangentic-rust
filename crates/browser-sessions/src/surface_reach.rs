//! Which pages a caller may reach. A Design agent draws in a hidden page of its own, and the two sides never
//! touch each other's.

use kangentic_shared_domain::browser::is_design_agent_browser_owner;

/// What a caller hears that is no task's agent and no Command Terminal's.
pub const NO_CALLER_BROWSER_DETAIL: &str = "This connection is not bound to a Kangentic task or Command Terminal, so \
     it has no Browser pane. Tell the user you cannot check this in the app's browser from here. Do not use another \
     browser in its place.";

fn is_designer(caller: Option<&str>) -> bool {
    caller.is_some_and(is_design_agent_browser_owner)
}

#[must_use]
pub fn caller_may_reach_surface(caller: Option<&str>, surface_owner: &str) -> bool {
    if is_designer(caller) || is_design_agent_browser_owner(surface_owner) {
        return caller == Some(surface_owner);
    }
    true
}

#[must_use]
pub fn surface_is_listed_for(caller: Option<&str>, surface_owner: &str) -> bool {
    !is_design_agent_browser_owner(surface_owner) || caller == Some(surface_owner)
}

#[must_use]
pub fn foreign_surface_detail(caller: Option<&str>) -> &'static str {
    if is_designer(caller) {
        "That Browser surface is not yours. You draw in a hidden page of your own, and the task's Browser pane stays \
         with the user and the task's agent. Omit sessionId and taskId to drive your own page, or call \
         kangentic_browser_open_pane to open it."
    } else {
        "That Browser surface is a Design agent's hidden page, which only that Design agent drives. Omit sessionId \
         and taskId to drive your own surface."
    }
}
