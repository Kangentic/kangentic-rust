//! Which notifications a phone may still show, and which of them are settled and owed a clear.

use std::collections::HashSet;

use indexmap::IndexMap;
use kangentic_protocol::crypto::push::{
    PUSH_ENVELOPE_MAX_AGE_MS, PushCategory, PushClearEntry, PushSessionKind,
};

#[expect(clippy::cast_possible_truncation, reason = "24 hours")]
const MAX_AGE_MS: i64 = PUSH_ENVELOPE_MAX_AGE_MS as i64;

/// What a notification's own message said, by which the phone finds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PushClearIdentity {
    pub category: PushCategory,
    pub project_id: String,
    pub task_id: String,
    pub session_id: String,
    pub session_kind: Option<PushSessionKind>,
}

/// A notification nothing has settled yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutstandingNotification {
    pub identity: PushClearIdentity,
    /// The message's `sent_at`.
    pub notified_at: i64,
    /// The column the task was in. `None` for one that is about no task.
    pub swimlane_id: Option<String>,
    /// The phone was connected and posted the notification itself, at a time not known here. Its clear
    /// covers everything up to when it is settled.
    pub bound_at_resolution: bool,
}

#[derive(Debug)]
struct PendingClear {
    entry: PushClearEntry,
    queued_at: i64,
    /// An iPhone may not have run the background message that carried it, so it stays for the next alert.
    standalone_sent: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PickedClear {
    pub key: String,
    pub entry: PushClearEntry,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct ClearPick {
    pub picked: Vec<PickedClear>,
    /// A clear no message has carried did not fit.
    pub unsent_left: bool,
}

#[expect(
    clippy::cast_precision_loss,
    reason = "a time in milliseconds is exact"
)]
const fn wire_time(milliseconds: i64) -> f64 {
    milliseconds as f64
}

fn entry_of(notification: OutstandingNotification, resolved_at: i64) -> PushClearEntry {
    let notified_at = if notification.bound_at_resolution {
        notification.notified_at.max(resolved_at)
    } else {
        notification.notified_at
    };
    let identity = notification.identity;
    PushClearEntry {
        category: identity.category,
        project_id: identity.project_id,
        task_id: identity.task_id,
        session_id: identity.session_id,
        notified_at: wire_time(notified_at),
        session_kind: identity.session_kind,
    }
}

/// Both lists, per phone, by the key of the notification's cooldown.
#[derive(Debug, Default)]
pub struct PushClearLedger {
    outstanding: IndexMap<String, IndexMap<String, OutstandingNotification>>,
    pending: IndexMap<String, IndexMap<String, PendingClear>>,
}

impl PushClearLedger {
    /// Notes a notification, and returns the one it took the place of.
    pub fn record_dispatched(
        &mut self,
        device_id: &str,
        key: &str,
        notification: OutstandingNotification,
    ) -> Option<OutstandingNotification> {
        let notifications = self.outstanding.entry(device_id.to_owned()).or_default();
        notifications.insert(key.to_owned(), notification)
    }

    /// Takes back a notification that did not arrive. What it replaced is on the phone still.
    pub fn forget_if_unchanged(
        &mut self,
        device_id: &str,
        key: &str,
        notified_at: i64,
        replaced: Option<OutstandingNotification>,
    ) {
        let Some(notifications) = self.outstanding.get_mut(device_id) else {
            return;
        };
        let Some(current) = notifications.get_mut(key) else {
            return;
        };
        if current.notified_at != notified_at {
            return;
        }
        match replaced {
            Some(replaced) => *current = replaced,
            None => {
                notifications.shift_remove(key);
            }
        }
    }

    pub fn has_outstanding(&self, matches: impl Fn(&OutstandingNotification) -> bool) -> bool {
        self.outstanding
            .values()
            .any(|notifications| notifications.values().any(&matches))
    }

    /// Settles what matches. Returns the phones that are now owed a clear they were not owed before. A
    /// connected phone is owed none, because it follows the app itself.
    pub fn resolve(
        &mut self,
        matches: impl Fn(&OutstandingNotification) -> bool,
        connected_device_ids: &HashSet<String>,
        now: i64,
    ) -> Vec<String> {
        let mut devices_with_new_clears = Vec::new();
        for (device_id, notifications) in &mut self.outstanding {
            let settled: Vec<_> = notifications
                .extract_if(.., |_, notification| matches(notification))
                .collect();
            if settled.is_empty() || connected_device_ids.contains(device_id) {
                continue;
            }
            let clears = self.pending.entry(device_id.clone()).or_default();
            let mut gained_clear = false;
            for (key, notification) in settled {
                let entry = entry_of(notification, now);
                if clears
                    .get(&key)
                    .is_some_and(|existing| existing.entry.notified_at >= entry.notified_at)
                {
                    continue;
                }
                let clear = PendingClear {
                    entry,
                    queued_at: now,
                    standalone_sent: false,
                };
                clears.insert(key, clear);
                gained_clear = true;
            }
            if gained_clear {
                devices_with_new_clears.push(device_id.clone());
            }
        }
        devices_with_new_clears
    }

    /// Moves what matches to another column without settling it.
    pub fn rebaseline(
        &mut self,
        matches: impl Fn(&OutstandingNotification) -> bool,
        swimlane_id: &str,
    ) {
        for notification in self.outstanding.values_mut().flat_map(IndexMap::values_mut) {
            if matches(notification) {
                notification.swimlane_id = Some(swimlane_id.to_owned());
            }
        }
    }

    pub fn outstanding_for_task<'a>(
        &'a self,
        project_id: &'a str,
        task_id: &'a str,
    ) -> impl Iterator<Item = &'a OutstandingNotification> {
        let all = self.outstanding.values().flat_map(IndexMap::values);
        all.filter(move |notification| {
            notification.identity.task_id == task_id
                && notification.identity.project_id == project_id
        })
    }

    /// The clears one message carries: those no message has carried first, and the newest first of each.
    pub fn pick_for_message(
        &self,
        device_id: &str,
        fits: impl Fn(&[PushClearEntry]) -> bool,
    ) -> ClearPick {
        let Some(clears) = self.pending.get(device_id) else {
            return ClearPick::default();
        };
        let mut in_order: Vec<_> = clears.iter().collect();
        in_order
            .sort_by_key(|(_, clear)| (clear.standalone_sent, std::cmp::Reverse(clear.queued_at)));
        let mut entries: Vec<PushClearEntry> = Vec::new();
        let mut pick = ClearPick::default();
        for (key, clear) in in_order {
            entries.push(clear.entry.clone());
            if fits(&entries) {
                pick.picked.push(PickedClear {
                    key: key.clone(),
                    entry: clear.entry.clone(),
                });
                continue;
            }
            entries.pop();
            pick.unsent_left |= !clear.standalone_sent;
        }
        pick
    }

    /// Notes that a message of their own carried these clears.
    pub fn mark_standalone_sent(&mut self, device_id: &str, picked: &[PickedClear]) {
        let Some(clears) = self.pending.get_mut(device_id) else {
            return;
        };
        for pick in picked {
            if let Some(clear) = clears.get_mut(&pick.key)
                && clear.entry.notified_at == pick.entry.notified_at
            {
                clear.standalone_sent = true;
            }
        }
    }

    /// Drops the clears that arrived, but not one that was queued again since for a newer notification.
    pub fn remove_if_unchanged(&mut self, device_id: &str, picked: &[PickedClear]) {
        let Some(clears) = self.pending.get_mut(device_id) else {
            return;
        };
        for pick in picked {
            if clears
                .get(&pick.key)
                .is_some_and(|clear| clear.entry.notified_at == pick.entry.notified_at)
            {
                clears.shift_remove(&pick.key);
            }
        }
    }

    pub fn drop_pending(&mut self, device_id: &str) {
        self.pending.shift_remove(device_id);
    }

    pub fn drop_device(&mut self, device_id: &str) {
        self.outstanding.shift_remove(device_id);
        self.pending.shift_remove(device_id);
    }

    /// Forgets what the phone would refuse as too old.
    pub fn prune(&mut self, now: i64) {
        let cutoff = now - MAX_AGE_MS;
        self.outstanding.retain(|_, notifications| {
            notifications.retain(|_, notification| notification.notified_at >= cutoff);
            !notifications.is_empty()
        });
        self.pending.retain(|_, clears| {
            clears.retain(|_, clear| clear.queued_at >= cutoff);
            !clears.is_empty()
        });
    }

    pub fn clear(&mut self) {
        self.outstanding.clear();
        self.pending.clear();
    }
}
