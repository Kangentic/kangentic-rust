//! What a browser tool may do to the page, known to every input call beneath it.
//!
//! An observe tool leaves the pane to the user: it raises no veil, blocks no pointer and routes no keys.
//! That holds only while its body sends nothing that acts on the page, so every input call here asks
//! first and refuses under [`DriveTier::Observe`]. A new observe tool that reaches one fails its first
//! call, and does not type into a page the user is signing in to.
//!
//! The tier travels with the running task and not with the page, because two calls on one page can
//! overlap and a mark on the page could not say which it belongs to. Outside any tool nothing is
//! restricted.

use std::future::Future;

use serde::{Deserialize, Serialize};

use crate::error::ObserveTierInputError;

/// The four tiers a browser tool declares. The original keeps the type in `browser-pane-driver.ts`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DriveTier {
    Observe,
    Interact,
    Navigate,
    Eval,
}

tokio::task_local! {
    static ACTIVE_DRIVE_TIER: DriveTier;
}

/// Runs a tool's body under its tier. Work the driver starts for that body keeps the tier, on whatever
/// task it runs.
///
/// A body that moves work to a task of its own has to use [`crate::start`]. The original's tier follows
/// any work the body begins, but a plain `tokio::spawn` loses this one, and an observe tool could then act
/// on the page.
pub async fn run_with_drive_tier<Body: Future>(tier: DriveTier, body: Body) -> Body::Output {
    ACTIVE_DRIVE_TIER.scope(tier, body).await
}

/// The tier of the tool that is running, or `None` outside one.
pub(crate) fn active_drive_tier() -> Option<DriveTier> {
    ACTIVE_DRIVE_TIER.try_with(|tier| *tier).ok()
}

/// Asked by every call that acts on the page before it sends anything.
///
/// # Errors
/// Under the observe tier.
pub fn assert_may_act_on_page(primitive: &'static str) -> Result<(), ObserveTierInputError> {
    if active_drive_tier() == Some(DriveTier::Observe) {
        return Err(ObserveTierInputError { primitive });
    }
    Ok(())
}
