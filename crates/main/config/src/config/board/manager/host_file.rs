//! The team's file of a project on a host: a copy of its text here, which is read again every two seconds, and
//! the writes that are on their way.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};
use std::time::Duration;

use kangentic_error_reporting::handled_error_copy::CaughtError;
use tokio::sync::watch;
use tokio::time::{Instant, MissedTickBehavior};

use super::{Inner, Turn, turn_later};
use crate::config::Values;
use crate::config::board::file::{hash_text, serialize_board_json};
use crate::config::board::host::{
    HOST_TEAM_POLL, HOST_TEAM_RESEND_MAX, HOST_TEAM_TOO_LARGE_POLL, HostTeamFile, HostTeamProblem,
    HostTeamRead, HostTeamWrite, log_has_details_reason, team_not_applied_warning,
};
use crate::outside::caught_error;

/// What is known of the text on a host.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(super) enum HostText {
    #[default]
    Unread,
    Missing,
    Present(String),
}

impl HostText {
    fn of(content: Option<String>) -> Self {
        content.map_or(Self::Missing, Self::Present)
    }

    pub(super) fn text(&self) -> Option<&str> {
        match self {
            Self::Present(content) => Some(content),
            Self::Unread | Self::Missing => None,
        }
    }
}

/// `RemoteTeamState`
pub(super) struct HostFile {
    place: HostTeamFile,
    /// The text the app goes by. After a change here it is ahead of the host's.
    pub(super) content: HostText,
    /// The text the host was last known to have.
    pub(super) confirmed: HostText,
    /// `Unreachable` or `WriteFailed`.
    pub(super) trouble: Option<HostTeamProblem>,
    pub(super) is_too_large: bool,
    pub(super) is_applied: bool,
    /// A change that is only in the database, because it did not reach the host.
    pub(super) has_unsaved_edit: bool,
    /// The project's id, and the boards whose changes are in the text that is on its way.
    pub(super) boards_sent: Option<(String, Vec<String>)>,
    write_failures: u32,
    resend_at: Option<Instant>,
    /// Counts the changes made here. A read that began before one says nothing new.
    writes: u64,
    /// Counts the times the host's text was taken over. A write that waited since is dropped.
    epoch: u64,
    pub(super) pushes_in_flight: usize,
    /// The texts that wait, with the epoch each is from.
    queue: VecDeque<(String, u64)>,
    is_sending: bool,
    /// Closed once the read that is under way is done.
    reading: Option<watch::Receiver<()>>,
    read_at: Option<Instant>,
    read_started_at: Option<Instant>,
}

impl HostFile {
    fn new(place: HostTeamFile) -> Self {
        Self {
            place,
            content: HostText::Unread,
            confirmed: HostText::Unread,
            trouble: None,
            is_too_large: false,
            is_applied: false,
            has_unsaved_edit: false,
            boards_sent: None,
            write_failures: 0,
            resend_at: None,
            writes: 0,
            epoch: 0,
            pushes_in_flight: 0,
            queue: VecDeque::new(),
            is_sending: false,
            reading: None,
            read_at: None,
            read_started_at: None,
        }
    }

    pub(super) fn problem(&self) -> Option<HostTeamProblem> {
        if self.is_too_large {
            Some(HostTeamProblem::TooLarge)
        } else if self.trouble.is_some() {
            self.trouble
        } else {
            (self.content == HostText::Unread).then_some(HostTeamProblem::Pending)
        }
    }

    /// Whether the last read is so long ago that others may have changed the file.
    pub(super) fn is_old(&self) -> bool {
        self.read_at
            .is_none_or(|read_at| read_at.elapsed() > HOST_TEAM_POLL)
    }

    fn was_asked_within(&self, time: Duration) -> bool {
        self.read_started_at
            .is_some_and(|started_at| started_at.elapsed() < time)
    }
}

/// Waits until a read is done.
pub(super) async fn until_read(mut read: watch::Receiver<()>) {
    while read.changed().await.is_ok() {}
}

/// What a poll saw before it read.
struct Seen {
    content: HostText,
    was_in_trouble: bool,
    read: watch::Receiver<()>,
}

impl Turn<'_> {
    /// The project's file, when the project is on a host. While nobody can say, the next question asks again.
    pub(super) fn host_file(&mut self, project: &Path) -> Option<&mut HostFile> {
        self.find_host_file(project).unwrap_or_else(|error| {
            tracing::error!(
                "[BOARD_CONFIG] The projects cannot be read: {}",
                error.message
            );
            None
        })
    }

    pub(super) fn find_host_file(
        &mut self,
        project: &Path,
    ) -> Result<Option<&mut HostFile>, Box<CaughtError>> {
        let outside = &self.inner.outside;
        if outside.is_ephemeral {
            return Ok(None);
        }
        if !self.state.host_files.contains_key(project) {
            // Settled when the project was opened, so it is not asked for again.
            let active = self.state.active.as_ref();
            if active.is_some_and(|active| active.is_team_local && active.project == project) {
                return Ok(None);
            }
            let Some(place) = outside.hosts.place_of(project)? else {
                return Ok(None);
            };
            self.state
                .host_files
                .insert(project.to_path_buf(), HostFile::new(place));
        }
        Ok(self.state.host_files.get_mut(project))
    }

    pub(super) fn mark_host_file_applied(&mut self, project: &Path) {
        if let Some(file) = self.state.host_files.get_mut(project) {
            file.is_applied = true;
        }
    }

    pub(super) fn remember_host_file(&mut self, project: &Path, content: Option<String>) {
        if let Some(file) = self.host_file(project) {
            file.content = HostText::of(content);
            file.confirmed = file.content.clone();
            file.read_at = Some(Instant::now());
            file.trouble = None;
            file.is_too_large = false;
        }
    }

    /// Asks for a file that was never read, but not again right after a try.
    pub(super) fn request_unread_host_file(&mut self, project: &Path) {
        let is_due = self.host_file(project).is_some_and(|file| {
            file.content == HostText::Unread && !file.was_asked_within(HOST_TEAM_POLL)
        });
        if is_due {
            self.read_host_file(project);
        }
    }

    /// Reads the host's file, or joins the read that is under way.
    pub(super) fn read_host_file(&mut self, project: &Path) -> Option<watch::Receiver<()>> {
        let hosts = Arc::clone(&self.inner.outside.hosts);
        let file = self.host_file(project)?;
        if let Some(reading) = &file.reading {
            return Some(reading.clone());
        }
        file.read_started_at = Some(Instant::now());
        let (done, reading) = watch::channel(());
        file.reading = Some(reading.clone());
        let writes = file.writes;
        let read = hosts.read(&file.place);
        let inner = Arc::downgrade(self.inner);
        let project = project.to_path_buf();
        self.inner.outside.runtime.spawn(async move {
            let found = read.await;
            turn_later(&inner, move |turn| {
                turn.host_file_read(&project, writes, found)
            })
            .await;
            drop(done);
        });
        Some(reading)
    }

    fn host_file_read(&mut self, project: &Path, writes: u64, found: HostTeamRead) {
        let Some(file) = self.host_file(project) else {
            return;
        };
        file.reading = None;
        if file.writes != writes || file.pushes_in_flight > 0 {
            return;
        }
        let next = match found {
            HostTeamRead::Unreachable(error) => {
                file.trouble = Some(HostTeamProblem::Unreachable);
                if let Some(error) = error {
                    self.report(error, "host_read");
                }
                return;
            }
            HostTeamRead::TooLarge => None,
            HostTeamRead::Missing => Some(HostText::Missing),
            HostTeamRead::Present(content) => Some(HostText::Present(content)),
        };
        file.read_at = Some(Instant::now());
        file.trouble = None;
        file.is_too_large = next.is_none();
        let Some(next) = next else {
            return;
        };
        // Somebody else changed the file, so their text counts and the change here is offered again no more.
        if next != file.confirmed {
            file.has_unsaved_edit = false;
        }
        file.confirmed = next.clone();
        if file.has_unsaved_edit || file.content == next {
            return;
        }
        file.content = next;
        if self.is_active_path(project) {
            self.forget_files();
        }
    }

    /// Reads the open project's file now, and every two seconds for as long as it is open.
    pub(super) fn poll_host_file(&mut self, project: &Path, number: u64) {
        self.read_host_file(project);
        let inner = Arc::downgrade(self.inner);
        let project = project.to_path_buf();
        self.inner.outside.runtime.spawn(async move {
            let mut ticks =
                tokio::time::interval_at(Instant::now() + HOST_TEAM_POLL, HOST_TEAM_POLL);
            ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);
            loop {
                ticks.tick().await;
                let polled = project.clone();
                let started = turn_later(&inner, move |turn| {
                    turn.is_current(number).then(|| turn.start_poll(&polled))
                });
                let Some(Some(seen)) = started.await else {
                    return;
                };
                if let Some(seen) = seen {
                    tokio::spawn(finish_poll(inner.clone(), project.clone(), seen));
                }
            }
        });
    }

    fn start_poll(&mut self, project: &Path) -> Option<Seen> {
        if self.state.is_writing_back {
            return None;
        }
        let file = self.host_file(project)?;
        if file.pushes_in_flight > 0 {
            return None;
        }
        if file.is_too_large && file.was_asked_within(HOST_TEAM_TOO_LARGE_POLL) {
            return None;
        }
        let (content, was_in_trouble) = (file.content.clone(), file.trouble.is_some());
        Some(Seen {
            content,
            was_in_trouble,
            read: self.read_host_file(project)?,
        })
    }

    fn end_poll(&mut self, project: &Path, seen: &HostText, was_in_trouble: bool) {
        let Some((project_id, active)) = self.active() else {
            return;
        };
        if active != project {
            return;
        }
        let Some(file) = self
            .host_file(project)
            .filter(|file| file.problem().is_none())
        else {
            return;
        };
        if !file.is_applied {
            self.apply_host_file_on_open(&project_id, project);
            return;
        }
        if file.has_unsaved_edit {
            if file
                .resend_at
                .is_some_and(|resend_at| Instant::now() < resend_at)
            {
                return;
            }
            file.has_unsaved_edit = false;
            self.export();
            self.send_unsent_text(project);
            return;
        }
        if file.content == *seen && !was_in_trouble {
            return;
        }
        self.forget_files();
        self.offer_host_text(&project_id, project);
    }

    /// Asks the user about the host's text, unless it is the one seen last.
    fn offer_host_text(&mut self, project_id: &str, project: &Path) {
        let hash = self
            .host_file(project)
            .and_then(|file| file.content.text().map(hash_text));
        if hash.is_some() && hash != self.state.team_hash {
            self.state.team_hash = hash;
            self.send_changed(project_id);
        }
    }

    /// The host answered only after the project was opened.
    fn apply_host_file_on_open(&mut self, project_id: &str, project: &Path) {
        let applied = if self.exists(project) {
            self.apply_config_on_open()
        } else {
            Ok(Vec::new())
        };
        let warnings = match applied {
            Ok(warnings) => {
                self.export();
                warnings
            }
            Err(error) => {
                tracing::warn!("[BOARD_CONFIG] Applying the host team file failed: {error}");
                self.report(caught_error(&error), "host_poll");
                vec![team_not_applied_warning(&log_has_details_reason().show()).show()]
            }
        };
        self.mark_host_file_applied(project);
        self.send_warnings(project_id, warnings);
    }

    /// Takes a text as the file's, sends it, and answers its hash.
    pub(super) fn write_host_file(&mut self, project: &Path, config: &Values) -> String {
        let content = serialize_board_json(config);
        let hash = hash_text(&content);
        if let Some(file) = self.host_file(project) {
            file.content = HostText::Present(content.clone());
            file.writes += 1;
            self.push(project, content);
        }
        hash
    }

    /// Sends the text once more that the host did not take.
    pub(super) fn send_unsent_text(&mut self, project: &Path) {
        let Some(file) = self.host_file(project) else {
            return;
        };
        if file.pushes_in_flight == 0
            && file.content != file.confirmed
            && let HostText::Present(content) = &file.content
        {
            let content = content.clone();
            self.push(project, content);
        }
    }

    /// Texts reach the host one after the other, in the order they were written.
    fn push(&mut self, project: &Path, content: String) {
        let Some(file) = self.host_file(project) else {
            return;
        };
        file.pushes_in_flight += 1;
        file.queue.push_back((content, file.epoch));
        if !file.is_sending {
            file.is_sending = true;
            let sending = send(Arc::downgrade(self.inner), project.to_path_buf());
            self.inner.outside.runtime.spawn(sending);
        }
    }

    /// The next text to send, and what the host has to hold for it.
    fn next_push(&mut self, project: &Path) -> Option<Push> {
        let file = self.host_file(project)?;
        while let Some((content, epoch)) = file.queue.pop_front() {
            if epoch == file.epoch {
                return Some(Push {
                    place: file.place.clone(),
                    content,
                    expected: file.confirmed.text().map(str::to_owned),
                });
            }
            file.pushes_in_flight -= 1;
        }
        file.is_sending = false;
        None
    }

    /// True when the host has another text, which has to be read before anything else.
    fn pushed(&mut self, project: &Path, content: String, result: HostTeamWrite) -> bool {
        let Some(file) = self.host_file(project) else {
            return false;
        };
        let error = match result {
            HostTeamWrite::Conflict => {
                file.epoch += 1;
                file.has_unsaved_edit = false;
                file.boards_sent = None;
                return true;
            }
            HostTeamWrite::Written => {
                file.pushes_in_flight -= 1;
                file.confirmed = HostText::Present(content);
                file.write_failures = 0;
                if file.content == file.confirmed {
                    file.has_unsaved_edit = false;
                    if let Some((project_id, boards)) = file.boards_sent.take() {
                        self.inner.note_boards_written(&project_id, &boards);
                    }
                }
                return false;
            }
            HostTeamWrite::Failed(error) => error,
        };
        file.pushes_in_flight -= 1;
        file.epoch += 1;
        file.trouble = Some(HostTeamProblem::WriteFailed);
        file.has_unsaved_edit = true;
        file.write_failures += 1;
        // The first try after a failure comes with the next poll.
        file.resend_at = (file.write_failures >= 2).then(|| {
            let wait = HOST_TEAM_POLL.saturating_mul(1 << (file.write_failures - 1).min(8));
            Instant::now() + wait.min(HOST_TEAM_RESEND_MAX)
        });
        tracing::warn!(
            "[BOARD_CONFIG] {} {}",
            HostTeamProblem::WriteFailed.reason().english(),
            error.as_ref().map_or("", |error| error.message.as_str())
        );
        if let Some(error) = error {
            self.report(error, "host_write");
        }
        false
    }

    /// After a conflict the host's text counts, and the change here is lost. The user is asked about that text.
    fn take_host_text(&mut self, project: &Path, found: HostTeamRead) {
        let Some(file) = self.host_file(project) else {
            return;
        };
        file.epoch += 1;
        file.writes += 1;
        let (text, error) = match found {
            HostTeamRead::Present(content) => (HostText::Present(content), None),
            HostTeamRead::Missing => (HostText::Missing, None),
            HostTeamRead::TooLarge => (HostText::Unread, None),
            HostTeamRead::Unreachable(error) => (HostText::Unread, error),
        };
        if text != HostText::Unread {
            file.read_at = Some(Instant::now());
        }
        file.confirmed = text.clone();
        file.content = text;
        file.pushes_in_flight -= 1;
        if let Some(error) = error {
            self.report(error, "host_read");
        }
        if let Some((project_id, active)) = self.active()
            && active == project
        {
            self.forget_files();
            self.offer_host_text(&project_id, project);
        }
    }

    /// Reads the host's file, and then tries the write-back again.
    pub(super) fn write_back_after_read(&mut self, project_id: &str, project: &Path, attempt: u32) {
        let Some(read) = self.read_host_file(project) else {
            return;
        };
        let inner = Arc::downgrade(self.inner);
        let (project_id, project) = (project_id.to_owned(), project.to_path_buf());
        self.inner.outside.runtime.spawn(async move {
            until_read(read).await;
            turn_later(&inner, move |turn| {
                turn.write_back(&project_id, &project, attempt + 1);
            })
            .await;
        });
    }
}

struct Push {
    place: HostTeamFile,
    content: String,
    expected: Option<String>,
}

async fn finish_poll(inner: Weak<Inner>, project: PathBuf, seen: Seen) {
    until_read(seen.read).await;
    turn_later(&inner, move |turn| {
        turn.end_poll(&project, &seen.content, seen.was_in_trouble);
    })
    .await;
}

/// Sends what is queued for one file, until nothing is.
async fn send(inner: Weak<Inner>, project: PathBuf) {
    loop {
        let next = project.clone();
        let next = turn_later(&inner, move |turn| {
            let push = turn.next_push(&next)?;
            let hosts = Arc::clone(&turn.inner.outside.hosts);
            let write = hosts.write(&push.place, push.content.clone(), push.expected);
            Some((write, push.place, push.content, hosts))
        });
        let Some(Some((write, place, content, hosts))) = next.await else {
            return;
        };
        let result = write.await;
        let sent = project.clone();
        let pushed = turn_later(&inner, move |turn| turn.pushed(&sent, content, result)).await;
        if pushed == Some(true) {
            let found = hosts.read(&place).await;
            let read = project.clone();
            turn_later(&inner, move |turn| turn.take_host_text(&read, found)).await;
        }
    }
}
