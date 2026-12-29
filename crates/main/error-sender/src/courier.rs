//! The thread that checks each report, brings it to the server, and keeps what the server did not take.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender};
use std::time::{Duration, Instant};

use jiff::Timestamp;
use kangentic_analytics::analytics::error_reporting::{
    Attachment, AttachmentData, is_ignored_error,
};
use kangentic_analytics::analytics::event::ErrorEvent;
use kangentic_crash_reports::{Kept, Kind, Record};
use sentry::protocol::{Attachment as SentAttachment, AttachmentType, EnvelopeItem, Event};
use sentry::{Envelope, Scope};
use serde_json::Value;
use tokio::runtime::Runtime;
use uuid::Uuid;

use crate::events::of_record;
use crate::flood::Verdict;
use crate::post::{Answer, Post};
use crate::sender::Inner;

pub enum Work {
    Envelope(Box<Envelope>),
    LookAtRecords,
    /// Answers when all from before it is done.
    Done(SyncSender<()>),
}

/// A report that is ready to go.
struct Ready {
    bytes: Vec<u8>,
    event: ErrorEvent,
    stays: Stays,
}

/// Where a report stays until the server has it.
enum Stays {
    InSpool(Box<Kept>),
    OnDisk(PathBuf),
    /// The disk has not taken it yet. This is its number there.
    Nowhere(Uuid),
}

pub struct Courier {
    inner: Arc<Inner>,
    runtime: Runtime,
    post: Post,
    looked_at: HashSet<Uuid>,
    /// The records whose event is on its way through the SDK.
    records: HashMap<Uuid, Kept>,
    /// What the server did not take yet.
    waiting: Vec<Ready>,
    not_before: Option<Instant>,
    next_look: Instant,
}

impl Courier {
    pub fn new(inner: Arc<Inner>, runtime: Runtime, post: Post) -> Self {
        let next_look = Instant::now() + inner.setup.pace.look_every;
        Self {
            inner,
            runtime,
            post,
            looked_at: HashSet::new(),
            records: HashMap::new(),
            waiting: Vec::new(),
            not_before: None,
            next_look,
        }
    }

    pub fn run(&mut self, work: &Receiver<Work>) {
        let unsent = self.inner.unsent.all();
        self.waiting = unsent.into_iter().filter_map(from_disk).collect();
        self.send_waiting();
        loop {
            // However much comes in, the look is not put off.
            let patience = self.next_look.saturating_duration_since(Instant::now());
            match work.recv_timeout(patience) {
                Ok(Work::Envelope(envelope)) => self.envelope(*envelope),
                Ok(Work::LookAtRecords) => self.look_at_records(),
                Ok(Work::Done(done)) => {
                    // Whoever asked may have stopped waiting.
                    let _ = done.send(());
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            if self.next_look <= Instant::now() {
                self.next_look = Instant::now() + self.inner.setup.pace.look_every;
                self.look_at_records();
                self.send_waiting();
            }
        }
    }

    /// Makes an event of each record that is new.
    fn look_at_records(&mut self) {
        let inner = Arc::clone(&self.inner);
        let Some(started) = inner.started.get() else {
            return;
        };
        let setup = &inner.setup;
        for kept in setup.spool.waiting() {
            if may_still_end_the_core(&kept.record, setup.pace.panic_settles) {
                let then = Instant::now() + setup.pace.panic_settles;
                self.next_look = self.next_look.min(then);
                continue;
            }
            // The count of this run is still being written.
            let is_unfinished = kept.is_count && kept.record.at >= setup.started_at;
            if is_unfinished || !self.looked_at.insert(kept.record.id) {
                continue;
            }
            let (event, dump) = of_record(&kept, &setup.app_name, setup.started_at);
            // Not the scope of this run, because that says nothing about the program that failed.
            let mut scope = Scope::default();
            let user = started.hub.configure_scope(|own| own.user().cloned());
            scope.set_user(user);
            inner.describe(&mut scope, &kept.record.build);
            let id = kept.record.id;
            self.records.insert(id, kept);
            if let Some(event) = started.client.prepare_event(event, Some(&scope)) {
                let mut envelope: Envelope = event.into();
                if let Some(dump) = dump {
                    envelope.add_item(dump);
                }
                self.envelope(envelope);
            }
            self.records.remove(&id);
        }
    }

    fn envelope(&mut self, envelope: Envelope) {
        let mut event = None;
        let mut attachments = Vec::new();
        for item in envelope.into_items() {
            match item {
                EnvelopeItem::Event(found) => event = Some(found),
                EnvelopeItem::Attachment(attachment) => attachments.push(from_sdk(attachment)),
                _ => {}
            }
        }
        let Some(event) = event else {
            return;
        };
        let kept = self.records.remove(&event.event_id);
        let started_at = self.inner.setup.started_at;
        let is_from_before = kept
            .as_ref()
            .is_some_and(|kept| kept.record.at < started_at);
        let verdict = match self.checked(&event, &mut attachments, is_from_before) {
            Some(event) => {
                // Each dump can show another place. A program writes only a few of them in a run.
                let has_dump = attachments.iter().any(Attachment::is_minidump);
                let is_one_of_many = !is_from_before && !has_dump;
                self.inner.flood().judge(event, is_one_of_many)
            }
            None => Verdict::Nothing,
        };
        match verdict {
            Verdict::Send(event) => self.send_new(*event, attachments, kept),
            Verdict::Keep(event) => {
                self.inner.keep(&event);
                self.forget(kept.as_ref());
            }
            Verdict::Nothing => self.forget(kept.as_ref()),
        }
    }

    fn forget(&self, kept: Option<&Kept>) {
        if let Some(kept) = kept {
            self.inner.setup.spool.sent(kept);
        }
    }

    /// The event as it may be sent. One that cannot be checked is not.
    fn checked(
        &self,
        event: &Event<'static>,
        attachments: &mut Vec<Attachment>,
        is_from_before: bool,
    ) -> Option<Event<'static>> {
        // The words of an error were looked at before they were replaced (`sender.rs`).
        if event.message.as_deref().is_some_and(is_ignored_error) {
            return None;
        }
        let reporting = self.inner.reporting.get()?;
        let Ok(Value::Object(as_json)) = serde_json::to_value(event) else {
            return None;
        };
        let mut checked = reporting.before_send(as_json, attachments)?;
        if let Some(Value::Object(tags)) = checked.get_mut("tags").filter(|_| is_from_before) {
            // The others say what this run was doing.
            let of_the_failure = ["stack_truncated", "module"];
            tags.retain(|name, _| {
                event.tags.contains_key(name) || of_the_failure.contains(&name.as_str())
            });
        }
        serde_json::from_value(Value::Object(checked)).ok()
    }

    fn send_new(
        &mut self,
        event: Event<'static>,
        attachments: Vec<Attachment>,
        kept: Option<Kept>,
    ) {
        let id = event.event_id;
        // The report that stands for too many is another one than this record's. The next run sends that.
        let kept = kept.filter(|kept| kept.record.id == id);
        let as_json = match serde_json::to_value(&event) {
            Ok(Value::Object(event)) => event,
            _ => ErrorEvent::new(),
        };
        let mut envelope: Envelope = event.into();
        for attachment in attachments {
            envelope.add_item(to_sdk(attachment));
        }
        let was_taken = self.send(Ready {
            bytes: bytes_of(&envelope),
            event: as_json,
            stays: kept.map_or(Stays::Nowhere(id), |kept| Stays::InSpool(Box::new(kept))),
        });
        if was_taken {
            self.send_waiting();
        }
    }

    fn send_waiting(&mut self) {
        for ready in std::mem::take(&mut self.waiting) {
            self.send(ready);
        }
    }

    /// Says whether the server is there and took it. The core can end at any time while this waits for the server, so the
    /// report is on the disk before.
    fn send(&mut self, mut ready: Ready) -> bool {
        self.write_down(&mut ready);
        let is_too_early = self.not_before.is_some_and(|time| Instant::now() < time);
        if is_too_early || self.inner.is_ending() {
            self.wait(ready);
            return false;
        }
        self.not_before = None;
        let sent = async {
            tokio::select! {
                answer = self.post.send(ready.bytes.clone()) => Some(answer),
                () = self.inner.ends() => None,
            }
        };
        let Some(answer) = self.runtime.block_on(sent) else {
            self.wait(ready);
            return false;
        };
        let pause = match answer {
            Answer::Taken(code) | Answer::Refused(code) => {
                if let Some(reporting) = self.inner.reporting.get() {
                    reporting.on_sent(&ready.event, Some(code));
                }
                match ready.stays {
                    Stays::InSpool(kept) => self.inner.setup.spool.sent(&kept),
                    Stays::OnDisk(path) => {
                        // One that stays goes out once more with the next start, under the same number.
                        let _ = fs::remove_file(path);
                    }
                    Stays::Nowhere(_) => {}
                }
                return matches!(answer, Answer::Taken(_));
            }
            Answer::Later(pause) => pause,
            // The others would wait for the same.
            Answer::Nothing => self.inner.setup.pace.look_every,
        };
        self.not_before = Some(Instant::now() + pause);
        self.wait(ready);
        false
    }

    fn write_down(&self, ready: &mut Ready) {
        if let Stays::Nowhere(id) = ready.stays
            // report-ok: enough wait already, or the disk refuses. It can still be sent now.
            && let Ok(path) = self.inner.unsent.keep(id, &ready.bytes)
        {
            ready.stays = Stays::OnDisk(path);
        }
    }

    /// One that is not on the disk is lost, so that no more wait than the disk takes.
    fn wait(&mut self, ready: Ready) {
        if !matches!(ready.stays, Stays::Nowhere(_)) {
            self.waiting.push(ready);
        }
    }
}

/// Whether a panic of this core is so new that nobody knows yet if the core goes on. `Spool::ended_by_panic` notes it when it
/// does not. When the core ends before the next look, the next one sends the record.
fn may_still_end_the_core(record: &Record, settles: Duration) -> bool {
    let is_open = matches!(
        record.kind,
        Kind::Panic {
            ended_program: false,
            ..
        }
    );
    let age = Timestamp::now().as_millisecond().saturating_sub(record.at);
    is_open
        && record.process_id == std::process::id()
        && u64::try_from(age).is_ok_and(|age| Duration::from_millis(age) < settles)
}

pub fn bytes_of(envelope: &Envelope) -> Vec<u8> {
    let mut bytes = Vec::new();
    // Writing to memory does not fail, and an event is always JSON.
    let _ = envelope.to_writer(&mut bytes);
    bytes
}

fn from_disk(path: PathBuf) -> Option<Ready> {
    let bytes = fs::read(&path).ok()?;
    Some(Ready {
        bytes,
        event: ErrorEvent::new(),
        stays: Stays::OnDisk(path),
    })
}

fn from_sdk(attachment: SentAttachment) -> Attachment {
    Attachment {
        attachment_type: attachment.ty.map(|kind| kind.as_str().to_owned()),
        filename: attachment.filename,
        data: AttachmentData::Bytes(attachment.buffer),
    }
}

fn to_sdk(attachment: Attachment) -> SentAttachment {
    let kind = attachment.attachment_type.map(|kind| {
        if kind == AttachmentType::Minidump.as_str() {
            AttachmentType::Minidump
        } else {
            AttachmentType::Custom(kind)
        }
    });
    SentAttachment {
        buffer: match attachment.data {
            AttachmentData::Bytes(bytes) => bytes,
            AttachmentData::Text(text) => text.into_bytes(),
        },
        filename: attachment.filename,
        content_type: None,
        ty: kind,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_goes_out_as_it_was_checked() {
        for (kind, data) in [
            ("event.minidump", AttachmentData::Bytes(b"MDMP".to_vec())),
            (
                "event.view_hierarchy",
                AttachmentData::Text("MDMP".to_owned()),
            ),
        ] {
            let checked = Attachment {
                attachment_type: Some(kind.to_owned()),
                filename: "core.dmp".to_owned(),
                data,
            };
            let sent = to_sdk(checked);
            assert_eq!(sent.buffer, b"MDMP");
            assert_eq!(sent.filename, "core.dmp");
            assert_eq!(sent.ty.unwrap().as_str(), kind);
        }
    }
}
