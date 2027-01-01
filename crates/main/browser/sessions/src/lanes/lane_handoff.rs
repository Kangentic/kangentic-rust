//! Keeps an agent's page when the user closes the window around its pane, and gives it back.
//!
//! A pane's page ends with the pane. For an agent that still works and has the page, the app keeps the page itself as a
//! lane when it can, and else a lane opens at the same address, as in the original. A page that only the user has used,
//! or that they took back with a press, ends with its pane. When the owner's pane comes back, it has the kept page
//! again, and any other lane closes.

use std::sync::Arc;

use crate::lanes::{LaneManager, OpenLane};
use crate::registry::guests::Guests;
use crate::registry::{
    BrowserPaneEntry, BrowserSurfaceKind, PaneRegistry, PaneUnregisterReason, short,
};

/// What the handoff asks the app.
pub trait HandoffHost: Send + Sync {
    /// Whether an agent runs or waits to run for this owner. A lookup that fails answers no, because a page
    /// nobody asked for is worse than one that is lost.
    fn has_live_session(&self, owner: &str) -> bool;
    /// The app is closing. A window made now would keep it running.
    fn is_shutting_down(&self) -> bool;
}

/// Listens to the registry until [`uninstall_lane_handoff`].
pub fn install_lane_handoff(
    registry: &PaneRegistry,
    lanes: &Arc<LaneManager>,
    guests: &Arc<Guests>,
    host: Arc<dyn HandoffHost>,
) {
    // The lanes hold the registry, so its handlers must not hold the lanes.
    let on_close = Arc::downgrade(lanes);
    registry.set_pane_closed_handler(Some(Arc::new(move |entry, reason, is_deliberate| {
        if let Some(lanes) = on_close.upgrade()
            && !is_deliberate
        {
            hand_off(&lanes, &host, entry, reason);
        }
    })));
    let (on_arrival, guests) = (Arc::downgrade(lanes), Arc::clone(guests));
    registry.set_pane_registered_handler(Some(Arc::new(move |entry| {
        if let Some(lanes) = on_arrival.upgrade() {
            reclaim(&lanes, &guests, entry);
        }
    })));
}

pub fn uninstall_lane_handoff(registry: &PaneRegistry) {
    registry.set_pane_closed_handler(None);
    registry.set_pane_registered_handler(None);
}

/// Only a pane that went away without anybody meaning its page is replaced.
fn hand_off(
    lanes: &Arc<LaneManager>,
    host: &Arc<dyn HandoffHost>,
    entry: &BrowserPaneEntry,
    reason: PaneUnregisterReason,
) {
    let is_loss = matches!(
        reason,
        PaneUnregisterReason::RendererUnmount | PaneUnregisterReason::GuestDestroyed
    );
    if host.is_shutting_down() || entry.kind == BrowserSurfaceKind::Lane || !is_loss {
        return;
    }
    let given = |value: &Option<String>| value.clone().filter(|value| !value.is_empty());
    let (Some(url), Some(project_id)) = (given(&entry.url), given(&entry.project_id)) else {
        return;
    };
    let owner = entry.task_id.clone();
    if !host.has_live_session(&owner)
        || !lanes.is_under_agent_control(&project_id, &owner)
        || lanes.has_lane_for(&owner)
    {
        return;
    }
    let lane = OpenLane {
        task_id: owner.clone(),
        project_id: project_id.clone(),
        owner_session_id: entry.owner_session_id.clone(),
        url: url.clone(),
    };
    if let Some(lane_id) = lanes.keep_page(&lane, entry.guest) {
        tracing::info!(
            "[browser-pane] handoff task={} wc={} lane={lane_id} (pane unmounted: {}; the page goes on)",
            short(&owner),
            entry.guest,
            reason.as_str()
        );
        // The session can have ended just before there was a lane for it to close.
        if !host.has_live_session(&owner)
            && lanes.destroy(&lane_id, PaneUnregisterReason::LaneDestroyed)
        {
            lanes.forget_control(&project_id, &owner);
        }
        return;
    }
    let opening = lanes.open(lane);
    let (host, opener) = (Arc::clone(host), Arc::clone(lanes));
    lanes.runtime().spawn(async move {
        let task = short(&owner);
        match opening.await {
            // Nothing closes a lane whose agent ended before there was one.
            Ok(lane) if !host.has_live_session(&owner) => {
                if opener.destroy(&lane.lane_id, PaneUnregisterReason::LaneDestroyed) {
                    opener.forget_control(&project_id, &owner);
                }
                tracing::info!(
                    "[browser-pane] handoff task={task} lane={} closed at once (the agent ended while the lane opened)",
                    lane.lane_id
                );
            }
            Ok(lane) => tracing::info!(
                "[browser-pane] handoff task={task} url={url} lane={} (pane unmounted: {}; agent keeps its browser)",
                lane.lane_id,
                reason.as_str()
            ),
            Err(refusal) => {
                tracing::warn!("[browser-pane] handoff failed for task={task}: {}", refusal.detail);
            }
        }
    });
}

/// The owner's pane is back. A window can also name a page that closed itself, and nothing gives way to that.
fn reclaim(lanes: &LaneManager, guests: &Guests, entry: &BrowserPaneEntry) {
    if entry.kind == BrowserSurfaceKind::Lane || guests.live(entry.guest).is_none() {
        return;
    }
    if lanes.give_back(entry.guest) {
        tracing::info!(
            "[browser-pane] reclaimed task={} (the visible pane has the page again)",
            short(&entry.task_id)
        );
    }
    if lanes.destroy_for_owner(&entry.task_id, PaneUnregisterReason::LaneDestroyed) > 0 {
        tracing::info!(
            "[browser-pane] reclaimed task={} (offscreen surface closed, the visible pane is back)",
            short(&entry.task_id)
        );
    }
}
