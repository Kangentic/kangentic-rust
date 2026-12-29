//! The thread that checks each report, brings it to the server, and keeps what the server did not take.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender};
use std::time::{Duration, Instant};

use kangentic_analytics::analytics::error_reporting::{
    Attachment, AttachmentData, is_ignored_error,
};
use kangentic_analytics::analytics::event::ErrorEvent;
use kangentic_crash_reports::Kept;
use sentry::protocol::{Attachment as SentAttachment, AttachmentType, EnvelopeItem, Event};
use sentry::{Envelope, Scope};
use serde_json::Value;
use tokio::runtime::Runtime;
use uuid::Uuid;

use crate::events::of_record;
use crate::flood::Verdict;
use crate::post::{Answer, Post};
use crate::sender::Inner;

/// How often the spool is looked at, for the programs that cannot tell the core. It is one look into a folder that is mostly
/// missing.
const LOOK_EVERY: Duration = Duration::from_secs(60);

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
    /// It is written down under this number when the server does not take it.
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
}

impl Courier {
    pub fn new(inner: Arc<Inner>, runtime: Runtime, post: Post) -> Self {
        Self {
            inner,
            runtime,
            post,
            looked_at: HashSet::new(),
            records: HashMap::new(),
            waiting: Vec::new(),
            not_before: None,
        }
    }

    pub fn run(&mut self, work: &Receiver<Work>) {
        let unsent = self.inner.unsent.all();
        self.waiting = unsent.into_iter().filter_map(from_disk).collect();
        self.send_waiting();
        loop {
            match work.recv_timeout(LOOK_EVERY) {
                Ok(Work::Envelope(envelope)) => self.envelope(*envelope),
                Ok(Work::LookAtRecords) => self.look_at_records(),
                Ok(Work::Done(done)) => {
                    // Whoever asked may have stopped waiting.
                    let _ = done.send(());
                }
                Err(RecvTimeoutError::Timeout) => {
                    self.look_at_records();
                    self.send_waiting();
                }
                Err(RecvTimeoutError::Disconnected) => return,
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
        let errors = event.exception.values.iter().filter_map(|error| {
            let value = error.value.as_deref()?;
            Some(format!("{}: {value}", error.ty))
        });
        let mut texts = event.message.iter().cloned().chain(errors);
        if texts.any(|text| is_ignored_error(&text)) {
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

    /// Says whether the server is there and took it.
    fn send(&mut self, ready: Ready) -> bool {
        if self.not_before.is_some_and(|time| Instant::now() < time) {
            self.wait(ready);
            return false;
        }
        self.not_before = None;
        let answer = self.runtime.block_on(self.post.send(ready.bytes.clone()));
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
            Answer::Nothing => LOOK_EVERY,
        };
        self.not_before = Some(Instant::now() + pause);
        self.wait(ready);
        false
    }

    fn wait(&mut self, mut ready: Ready) {
        if let Stays::Nowhere(id) = ready.stays {
            match self.inner.unsent.keep(id, &ready.bytes) {
                Ok(path) => ready.stays = Stays::OnDisk(path),
                // report-ok: enough wait already, or the disk refuses. This is a report, and it is lost.
                Err(_) => return,
            }
        }
        self.waiting.push(ready);
    }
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
