//! What the host has said and the app does not have yet.

use std::collections::VecDeque;
use std::pin::pin;
use std::sync::Mutex;

use kangentic_remote_link::error::RemoteError;
use serde::{Deserialize, Serialize};
use serde_json::value::{RawValue, to_raw_value};
use tokio::sync::Notify;

use crate::lock;
use crate::protocol::{FromHost, HandledErrorCode, HostEvent, LogLevel};

/// An answer to the app ends once it is this long, or it holds a single longer item.
const BATCH_BYTES: usize = 16 * 1024 * 1024;
/// `core-link` sends nothing over 64 MiB. This leaves room for what goes around an item.
const LARGEST_ITEM_BYTES: usize = 60 * 1024 * 1024;
/// How much is kept for an app that is not there yet. Agents that print without a pause say about 1 MB in a minute.
const MOST_KEPT_FOR_THE_NEXT: usize = 64 * 1024 * 1024;

/// One thing the host said.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum OutboxItem {
    Message(FromHost),
    /// What the original's host writes to its stderr. A process that outlives the app has no stderr the app could
    /// read.
    Stderr(String),
}

#[derive(Default)]
struct Kept {
    /// How many items the app has.
    taken: u64,
    /// The items after those, in order.
    items: VecDeque<Box<RawValue>>,
    /// The app of now gets no more than this many items. The others are for the app after it.
    ends_at: Option<u64>,
    /// How much was said since then.
    bytes_for_the_next: usize,
    has_crashed: bool,
    is_closed: bool,
}

/// Everything the host says goes through here, from any thread.
pub struct Outbox {
    kept: Mutex<Kept>,
    /// Tells of every change to what is kept.
    changed: Notify,
    largest_item: usize,
    most_kept: usize,
}

impl Kept {
    /// How many of the items the app of now may have.
    fn for_this_app(&self) -> usize {
        let all = self.items.len();
        self.ends_at.map_or(all, |ends_at| {
            let count = ends_at.saturating_sub(self.taken);
            usize::try_from(count).unwrap_or(all).min(all)
        })
    }
}

impl Default for Outbox {
    fn default() -> Self {
        Self::with_largest_item(LARGEST_ITEM_BYTES)
    }
}

/// An item as JSON, or why it cannot be sent.
fn packed(item: &OutboxItem, largest: usize) -> Result<Box<RawValue>, String> {
    let json = to_raw_value(item).map_err(|error| error.to_string())?;
    match json.get().len() {
        bytes if bytes > largest => Err(format!("{bytes} bytes are too many to send to the app")),
        _ => Ok(json),
    }
}

impl Outbox {
    fn with_largest_item(largest_item: usize) -> Self {
        Self {
            kept: Mutex::default(),
            changed: Notify::new(),
            largest_item,
            most_kept: MOST_KEPT_FOR_THE_NEXT,
        }
    }

    pub fn post(&self, message: FromHost) {
        self.add(&OutboxItem::Message(message), false);
    }

    /// Writes a line to what stands for the stderr of the host.
    pub fn write_stderr(&self, line: &str) {
        self.add(&OutboxItem::Stderr(format!("{line}\n")), false);
    }

    fn add(&self, item: &OutboxItem, is_last: bool) {
        let json = packed(item, self.largest_item).or_else(|why| {
            // One item must not cost the app its host, and whoever asked still gets an answer.
            let instead = match item {
                OutboxItem::Message(FromHost::Reply { id, .. }) => {
                    OutboxItem::Message(FromHost::Reply {
                        id: *id,
                        answer: Err(RemoteError::named("RangeError", why)),
                    })
                }
                _ => OutboxItem::Stderr(format!("[pty-host] a message was dropped: {why}\n")),
            };
            packed(&instead, usize::MAX)
        });
        if let Ok(json) = json {
            let mut kept = lock(&self.kept);
            if kept.ends_at.is_some() {
                // The app that asked is leaving, and the next one never asked.
                if matches!(item, OutboxItem::Message(FromHost::Reply { .. })) {
                    return;
                }
                kept.bytes_for_the_next += json.get().len();
            }
            kept.items.push_back(json);
            if is_last {
                kept.ends_at = Some(kept.taken + kept.items.len() as u64);
                kept.bytes_for_the_next = 0;
            }
            drop(kept);
            self.changed.notify_waiters();
        }
    }

    /// Waits until `look` finds something in what is kept.
    async fn wait_for<T>(&self, mut look: impl FnMut(&mut Kept) -> Option<T>) -> T {
        loop {
            let mut changed = pin!(self.changed.notified());
            // From here on no change is missed.
            changed.as_mut().enable();
            if let Some(found) = look(&mut lock(&self.kept)) {
                return found;
            }
            changed.await;
        }
    }

    /// What was said after the first `after` items, once there is something. The app has those, so they are let go
    /// of. Empty once the host is over.
    pub async fn next(&self, after: u64) -> Vec<Box<RawValue>> {
        let had_items = {
            let mut kept = lock(&self.kept);
            let count = usize::try_from(after.saturating_sub(kept.taken)).unwrap_or(usize::MAX);
            let count = count.min(kept.items.len());
            kept.items.drain(..count);
            kept.taken += count as u64;
            count > 0
        };
        if had_items {
            self.changed.notify_waiters();
        }
        self.wait_for(|kept| {
            let mut bytes = 0;
            let for_this_app = kept.for_this_app();
            let batch = kept.items.iter().take(for_this_app).take_while(|item| {
                let is_first = bytes == 0;
                bytes += item.get().len();
                is_first || bytes <= BATCH_BYTES
            });
            let batch: Vec<_> = batch.cloned().collect();
            (!batch.is_empty() || kept.is_closed).then_some(batch)
        })
        .await
    }

    /// Waits until the app has everything.
    pub async fn emptied(&self) {
        self.wait_for(|kept| (kept.for_this_app() == 0).then_some(()))
            .await;
    }

    /// Says the last thing that this app hears. All that is said after it waits for the next one.
    pub(crate) fn post_last(&self, message: FromHost) {
        self.add(&OutboxItem::Message(message), true);
    }

    /// Whether the app of now has heard its last word, or is about to.
    pub(crate) fn has_last_word(&self) -> bool {
        lock(&self.kept).ends_at.is_some()
    }

    /// Goes on with everything, and gives the number of items that were for the app before. Whoever goes on is a new app,
    /// or the old one that stays.
    pub(crate) fn go_on(&self) -> u64 {
        let mut kept = lock(&self.kept);
        let ends_at = kept.ends_at.take().unwrap_or(kept.taken);
        drop(kept);
        self.changed.notify_waiters();
        ends_at
    }

    /// Waits until more is kept for the next app than may be.
    pub(crate) async fn overfull(&self) {
        self.wait_for(|kept| (kept.bytes_for_the_next > self.most_kept).then_some(()))
            .await;
    }

    /// `process.on('uncaughtException')`: tells the app. The host ends after it.
    pub fn crash(&self, error: &RemoteError) {
        self.post(FromHost::Event(HostEvent::HandledError {
            code: HandledErrorCode::Uncaught,
            error: error.clone().into(),
        }));
        let text = format!(
            "[pty-host] uncaught exception; the host exits: {}",
            error.describe()
        );
        self.write_stderr(&text);
        self.post(FromHost::Log {
            level: LogLevel::Error,
            text,
        });
        lock(&self.kept).has_crashed = true;
        self.changed.notify_waiters();
    }

    /// Waits for a [`Self::crash`].
    pub async fn crashed(&self) {
        self.wait_for(|kept| kept.has_crashed.then_some(())).await;
    }

    /// Whether something with this text waits to be read.
    #[cfg(test)]
    pub(crate) fn has_unread(&self, text: &str) -> bool {
        let kept = lock(&self.kept);
        kept.items.iter().any(|item| item.get().contains(text))
    }

    /// Nobody waits for more.
    pub(crate) fn close(&self) {
        lock(&self.kept).is_closed = true;
        self.changed.notify_waiters();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use futures_util::FutureExt;
    use proptest::prelude::*;

    use super::*;

    fn read(items: &[Box<RawValue>]) -> Vec<OutboxItem> {
        let items = items.iter();
        items
            .map(|item| serde_json::from_str(item.get()).unwrap())
            .collect()
    }

    fn slow_span(ms: u32) -> FromHost {
        FromHost::SlowSpan {
            label: "x".to_owned(),
            ms: ms.into(),
        }
    }

    #[tokio::test]
    async fn an_item_that_is_too_long_does_not_cost_the_others() {
        let outbox = Outbox::with_largest_item(200);
        outbox.post(FromHost::Reply {
            id: 4,
            answer: Ok(Some("x".repeat(300).into())),
        });
        outbox.write_stderr(&"y".repeat(300));
        outbox.post(FromHost::Ready);
        let items = read(&outbox.next(0).await);
        let [
            OutboxItem::Message(FromHost::Reply {
                id: 4,
                answer: Err(error),
            }),
            OutboxItem::Stderr(dropped),
            OutboxItem::Message(FromHost::Ready),
        ] = &items[..]
        else {
            panic!("{items:?}");
        };
        assert_eq!(error.name, "RangeError");
        assert!(dropped.starts_with("[pty-host] a message was dropped: "));
    }

    #[tokio::test]
    async fn whoever_waits_is_answered_when_something_is_said_and_at_the_end() {
        let outbox = Arc::new(Outbox::default());
        let mut waiting = Box::pin(outbox.next(0));
        assert!(waiting.as_mut().now_or_never().is_none());
        outbox.post(FromHost::Ready);
        assert_eq!(read(&waiting.await), [OutboxItem::Message(FromHost::Ready)]);
        assert!(outbox.emptied().now_or_never().is_none());

        let mut waiting = Box::pin(outbox.next(1));
        assert!(waiting.as_mut().now_or_never().is_none());
        assert!(outbox.emptied().now_or_never().is_some());
        outbox.close();
        assert!(waiting.await.is_empty());
    }

    /// Nothing is lost between two apps, and nothing is told to both.
    #[tokio::test]
    async fn what_is_said_after_the_last_word_to_an_app_is_for_the_next_one() {
        let outbox = Outbox::default();
        outbox.post(slow_span(1));
        outbox.post_last(slow_span(2));
        outbox.post(slow_span(3));
        let said = |ms| OutboxItem::Message(slow_span(ms));
        assert_eq!(read(&outbox.next(0).await), [said(1), said(2)]);
        let mut waiting = Box::pin(outbox.next(2));
        assert!(waiting.as_mut().now_or_never().is_none());
        assert!(outbox.emptied().now_or_never().is_some());
        drop(waiting);
        outbox.post(slow_span(4));
        // The answer to a question of the first app is for nobody.
        outbox.post(FromHost::Reply {
            id: 9,
            answer: Ok(None),
        });
        let from = outbox.go_on();
        assert_eq!(from, 2);
        assert_eq!(read(&outbox.next(from).await), [said(3), said(4)]);
    }

    /// The app before may have ended without a word that it has read the last items.
    #[tokio::test]
    async fn the_next_app_begins_after_what_the_one_before_it_was_given() {
        let outbox = Outbox::default();
        outbox.post_last(slow_span(1));
        outbox.post(slow_span(2));
        let from = outbox.go_on();
        assert_eq!(
            read(&outbox.next(from).await),
            [OutboxItem::Message(slow_span(2))]
        );
    }

    #[tokio::test]
    async fn only_what_waits_for_the_next_app_can_be_too_much() {
        let outbox = Outbox {
            most_kept: 200,
            ..Outbox::default()
        };
        outbox.write_stderr(&"x".repeat(300));
        outbox.post_last(FromHost::Ready);
        assert!(outbox.overfull().now_or_never().is_none());
        outbox.write_stderr(&"y".repeat(100));
        assert!(outbox.overfull().now_or_never().is_none());
        outbox.write_stderr(&"z".repeat(100));
        assert!(outbox.overfull().now_or_never().is_some());
    }

    #[tokio::test]
    async fn a_crash_is_told_before_the_host_ends() {
        let outbox = Outbox::default();
        assert!(outbox.crashed().now_or_never().is_none());
        outbox.crash(&RemoteError::named("TypeError", "x is not a function"));
        assert!(outbox.crashed().now_or_never().is_some());
        let items = read(&outbox.next(0).await);
        let line = "[pty-host] uncaught exception; the host exits: TypeError: x is not a function";
        assert!(matches!(
            &items[0],
            OutboxItem::Message(FromHost::Event(HostEvent::HandledError {
                code: HandledErrorCode::Uncaught,
                ..
            }))
        ));
        assert_eq!(items[1], OutboxItem::Stderr(format!("{line}\n")));
        assert_eq!(
            items[2],
            OutboxItem::Message(FromHost::Log {
                level: LogLevel::Error,
                text: line.to_owned()
            })
        );
    }

    proptest! {
        /// However many are said between two questions, and also when an answer is asked for twice.
        #[test]
        fn the_app_gets_every_item_once_and_in_order(
            said in prop::collection::vec((0_usize..5, any::<bool>()), 1..40),
        ) {
            let outbox = Outbox::default();
            let (mut next, mut heard) = (0, Vec::new());
            for (count, is_asked_twice) in said {
                for _ in 0..count {
                    outbox.post(slow_span(next));
                    next += 1;
                }
                let after = heard.len() as u64;
                if is_asked_twice {
                    let _ = outbox.next(after).now_or_never();
                }
                if let Some(items) = outbox.next(after).now_or_never() {
                    heard.extend(read(&items));
                }
            }
            let all: Vec<_> = (0..next).map(|ms| OutboxItem::Message(slow_span(ms))).collect();
            prop_assert_eq!(heard, all);
        }
    }
}
