//! The files, with nothing held while the disk is asked.
//!
//! A [`Turn`] has the databases and the manager's state to itself, and so everybody else waits for as long as it takes. So
//! the files of a project are read before its turn, and written after it. What a turn decided to write is the file's text
//! for everybody from then on, although the disk does not have it yet.

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use kangentic_db_repositories::{BoardRepository, RepositoryError};
use kangentic_shared_domain::missing_file::is_not_found;

use super::{BoardFile, Inner, Notice, REPORT_SOURCE, State, Turn};
use crate::config::Values;
use crate::config::board::file::{
    BoardFileError, hash_text, read_text, replace_file, serialize_board_json,
};
use crate::outside::{ReportLevel, ReportTags, caught_error};

/// The files of one project, as they were read before a turn.
pub(super) struct Ahead {
    pub(super) project: PathBuf,
    /// The folder, once the port was allowed to use it.
    folder: PathBuf,
    /// [`Files::generation`] before the read.
    generation: u64,
    texts: HashMap<PathBuf, io::Result<String>>,
    /// Whether the open project's files are kept as the turn leaves them, so that the next look needs no disk. After a
    /// setting that was saved the next look reads them again, as in the original.
    pub(super) is_kept: bool,
    /// Whether it leaves out what the state has already.
    pub(super) is_look: bool,
}

/// Which text of a file is not on the disk yet, and which was put there last.
#[derive(Default)]
pub(super) struct Files {
    /// By path, with the number of the write.
    unwritten: HashMap<PathBuf, (u64, String)>,
    /// The number of the last write that got to the disk, by path.
    written: HashMap<PathBuf, u64>,
    last_write: u64,
    /// Counts the writes that ended, and the watches that began. What was read ahead during one may be older than it.
    generation: u64,
}

pub(super) const DROPPED_BOARD_NOT_MOVED: &str =
    "[BOARD_CONFIG] Moving a dropped board's settings in the local file failed:";

/// Who writes, which decides what a failure does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Writer {
    /// The caller is told.
    Setting,
    WriteBack,
    DeletedColumn,
    /// The settings of a board that the team's file does not list any more. The apply it belongs to has happened, so a
    /// failure stops nothing else.
    DroppedBoard,
}

/// A write that a turn decided on.
pub(super) struct PendingWrite {
    number: u64,
    project: PathBuf,
    file: BoardFile,
    pub(super) path: PathBuf,
    content: String,
    hash: String,
    /// The hash to go back to when the write fails. None when the project is not the open one.
    hash_before: Option<Option<String>>,
    /// The project's id and what `applied_local` held for it, when that goes with the write.
    applied_before: Option<(String, Option<Values>)>,
    pub(super) boards: Option<BoardsInWrite>,
    writer: Writer,
}

/// The boards whose changes are in a text.
pub(super) struct BoardsInWrite {
    pub(super) project_id: String,
    /// All that have a mark to clear once the text is there.
    pub(super) ids: Vec<String>,
    /// Those of them with a change that no file has. Another one is there only for its `unwritten_team_columns`.
    pub(super) needing_write: Vec<String>,
    /// [`State::write_back`] when the text was made.
    pub(super) write_back: Option<u64>,
}

/// How the write of a text with boards ended.
enum BoardWrite {
    Landed,
    /// It landed, and a change that was made since waits for a write of its own. That one clears the marks.
    Outdated,
    Failed,
}

fn same_error(error: &io::Error) -> io::Error {
    match error.raw_os_error() {
        Some(code) => io::Error::from_raw_os_error(code),
        None => error.kind().into(),
    }
}

impl Ahead {
    /// Whether a write ended since it was read.
    pub(super) fn is_stale(&self, state: &State) -> bool {
        self.generation != state.files.generation
    }
}

impl State {
    /// Whether a look at the open project's files needs the disk.
    fn has_read(&self, project: &Path) -> bool {
        let is_active = self
            .active
            .as_ref()
            .is_some_and(|active| active.project == project);
        is_active && self.team.is_some() && self.local.is_some()
    }

    /// Whether a change that came after the text with these boards waits for its own write.
    fn has_newer_change(&self, project: &Path, boards: &BoardsInWrite) -> bool {
        let is_active = self
            .active
            .as_ref()
            .is_some_and(|active| active.project == project);
        is_active && self.write_back.is_some() && self.write_back != boards.write_back
    }

    fn hash_of_file(&mut self, file: BoardFile) -> &mut Option<String> {
        match file {
            BoardFile::Team => &mut self.team_hash,
            BoardFile::Local => &mut self.local_hash,
        }
    }
}

impl Inner {
    /// Whether a look at the files of a project, or of the open one, needs no disk.
    pub(super) fn knows_files(&self, project: Option<&Path>) -> bool {
        let state = self.state.lock();
        let active = state.active.as_ref().map(|active| &*active.project);
        project
            .or(active)
            .is_none_or(|project| state.has_read(project))
    }

    /// Reads the files of a project, or of the open one. `is_look` leaves out what the state has already.
    pub(super) fn read_ahead(&self, project: Option<&Path>, is_look: bool) -> Option<Ahead> {
        let (project, generation, is_on_host) = {
            let state = self.state.lock();
            let active = state.active.as_ref().map(|active| &*active.project);
            let project = project.or(active)?;
            if is_look && state.has_read(project) {
                return None;
            }
            let is_on_host = state.host_files.contains_key(project);
            (project.to_path_buf(), state.files.generation, is_on_host)
        };
        let folder = self
            .outside
            .databases
            .paths()
            .check_project(&project)
            .ok()?;
        let mut texts = HashMap::new();
        for file in [BoardFile::Team, BoardFile::Local] {
            if file == BoardFile::Local || !is_on_host {
                let path = folder.join(file.name());
                let text = read_text(&*self.outside.disk, &path);
                texts.insert(path, text);
            }
        }
        Some(Ahead {
            project,
            folder,
            generation,
            texts,
            is_kept: is_look,
            is_look,
        })
    }

    /// Brings to the disk what a turn decided to write, one after the other. After a failure the rest is left out, and
    /// everything of it is taken back. Only the move of a dropped board's settings is a write of its own.
    pub(super) fn write_out(&self, writes: Vec<PendingWrite>) -> Option<BoardFileError> {
        let mut failed: Option<BoardFileError> = None;
        let mut boards_in_writes = Vec::new();
        for mut write in writes {
            // Until the state knows how it went, so that two writes of one file end in their order.
            let _writing = self.writing.lock();
            let is_overtaken = {
                let state = self.state.lock();
                let written = state.files.written.get(&write.path);
                written.is_some_and(|written| *written > write.number)
            };
            let is_first_failure = failed.is_none();
            let mut dropped_board_failed = None;
            if is_first_failure && !is_overtaken {
                let written = replace_file(&*self.outside.disk, &write.path, &write.content);
                let error = written.err().map(BoardFileError::from);
                if write.writer == Writer::DroppedBoard {
                    dropped_board_failed = error;
                } else {
                    failed = error;
                }
            }
            let error = dropped_board_failed.as_ref().or(failed.as_ref());
            let mut state = self.state.lock();
            state.files.end(&write, error.is_none());
            self.written.notify_all();
            let Some(error) = error else {
                // The newer text that overtook this one had the same changes in it, and more.
                let boards = write.boards.take().filter(|_| !is_overtaken);
                boards_in_writes.extend(boards.map(|boards| {
                    let end = if state.has_newer_change(&write.project, &boards) {
                        BoardWrite::Outdated
                    } else {
                        BoardWrite::Landed
                    };
                    (boards, end)
                }));
                continue;
            };
            let boards = write.boards.take();
            boards_in_writes.extend(boards.map(|boards| (boards, BoardWrite::Failed)));
            state.take_back(&write);
            if !is_first_failure {
                continue;
            }
            match write.writer {
                Writer::Setting => {}
                Writer::WriteBack => {
                    tracing::warn!("[BOARD_CONFIG] Write-back failed: {error}");
                    state.notices.push_back(self.report_of(error, "write_back"));
                }
                Writer::DroppedBoard => {
                    tracing::warn!("{DROPPED_BOARD_NOT_MOVED} {error}");
                    // Before those who hear of the apply, because it is a part of it.
                    let report = self.report_of(error, "local_dropped_board");
                    state.notices.push_front(report);
                }
                Writer::DeletedColumn => tracing::warn!(
                    "[BOARD_CONFIG] Removing a deleted column from the local file failed: {error}"
                ),
            }
        }
        for (boards, end) in boards_in_writes {
            match end {
                BoardWrite::Landed => self.note_boards_written(&boards.project_id, &boards.ids),
                BoardWrite::Outdated => {}
                BoardWrite::Failed => self.note_boards_failed(&boards),
            }
        }
        failed
    }

    fn report_of(&self, error: &BoardFileError, stage: &'static str) -> Notice {
        let (reports, error) = (Arc::clone(&self.outside.reports), caught_error(error));
        Box::new(move || {
            let tags = ReportTags::from([("stage", stage.to_owned())]);
            reports.report(REPORT_SOURCE, &error, tags, ReportLevel::Error);
        })
    }

    /// The changes of these boards are in the file now.
    pub(super) fn note_boards_written(&self, project_id: &str, ids: &[String]) {
        self.note_boards(project_id, |repository| repository.note_written(ids));
    }

    /// An apply may have taken the text on its way for the file and cleared the marks, so they are set again.
    fn note_boards_failed(&self, boards: &BoardsInWrite) {
        self.note_boards(&boards.project_id, |repository| {
            let mut ids = repository.ids_needing_write()?;
            ids.extend_from_slice(&boards.needing_write);
            repository.set_needing_write(&ids)
        });
    }

    /// Nobody asks for a project that was deleted meanwhile.
    fn note_boards(
        &self,
        project_id: &str,
        note: impl FnOnce(&BoardRepository<'_>) -> Result<(), RepositoryError>,
    ) {
        let databases = &self.outside.databases;
        let Some(connection) = databases.open_project(project_id) else {
            return;
        };
        if let Err(error) = note(&BoardRepository::new(&connection, databases.stamps())) {
            // The next write notes them again.
            tracing::warn!("[BOARD_CONFIG] Noting which boards are in the file failed: {error}");
        }
    }
}

impl Files {
    pub(super) fn is_all_written(&self) -> bool {
        self.unwritten.is_empty()
    }

    /// Whether a text of this file is not on the disk yet.
    pub(super) fn is_waiting(&self, path: &Path) -> bool {
        self.unwritten.contains_key(path)
    }

    /// From here on what was read ahead before is read again.
    pub(super) fn outdate(&mut self) {
        self.generation += 1;
    }

    fn end(&mut self, write: &PendingWrite, is_written: bool) {
        self.generation += 1;
        if is_written {
            let last = self.written.entry(write.path.clone()).or_default();
            *last = write.number.max(*last);
        }
        let is_newest = |(number, _): &(u64, String)| *number == write.number;
        if self.unwritten.get(&write.path).is_some_and(is_newest) {
            self.unwritten.remove(&write.path);
        }
    }
}

impl State {
    /// The file has its old text, so that is what the state goes by again.
    fn take_back(&mut self, write: &PendingWrite) {
        let is_active = self
            .active
            .as_ref()
            .is_some_and(|active| active.project == write.project);
        if is_active {
            if let Some(before) = &write.hash_before {
                let hash = self.hash_of_file(write.file);
                if hash.as_ref() == Some(&write.hash) {
                    hash.clone_from(before);
                }
            }
            self.team = None;
            self.local = None;
        }
        // A newer text of the same file that still waits has its own.
        if !self.files.is_waiting(&write.path)
            && let Some((project_id, before)) = &write.applied_before
            && let Some(applied) = self.applied_local.get_mut(project_id)
        {
            applied.clone_from(before);
        }
    }
}

impl Turn<'_> {
    /// The folder that was looked at before the turn.
    pub(super) fn known_folder(&self, project: &Path) -> Option<&Path> {
        let ahead = self.ahead.as_ref().filter(|ahead| ahead.project == project);
        ahead.map(|ahead| &*ahead.folder)
    }

    /// The text of a file on this computer.
    pub(super) fn text_at(&self, path: &Path) -> io::Result<String> {
        match self.known_text(path) {
            Some(known) => known.map(str::to_owned).map_err(same_error),
            None => read_text(&*self.inner.outside.disk, path),
        }
    }

    /// The same without the disk. None when it was not read ahead, or is older than a write that ended since.
    fn known_text(&self, path: &Path) -> Option<Result<&str, &io::Error>> {
        let files = &self.state.files;
        if let Some((_, content)) = files.unwritten.get(path) {
            return Some(Ok(content));
        }
        let ahead = self.ahead.as_ref();
        let ahead = ahead.filter(|ahead| ahead.generation == files.generation)?;
        Some(ahead.texts.get(path)?.as_deref())
    }

    pub(super) fn is_there(&self, path: &Path) -> bool {
        match self.known_text(path) {
            Some(Ok(_)) => true,
            Some(Err(error)) if is_not_found(error) => false,
            _ => self.inner.outside.disk.exists(path),
        }
    }

    /// Has the file written after the turn, and answers the hash of its text.
    pub(super) fn write_soon(
        &mut self,
        (project, file): (&Path, BoardFile),
        path: PathBuf,
        config: &Values,
        is_active: bool,
    ) -> String {
        let content = serialize_board_json(config);
        let hash = hash_text(&content);
        self.state.files.last_write += 1;
        let number = self.state.files.last_write;
        let unwritten = (number, content.clone());
        self.state.files.unwritten.insert(path.clone(), unwritten);
        let hash_before = is_active.then(|| self.state.hash_of_file(file).clone());
        self.writes.push(PendingWrite {
            number,
            project: project.to_path_buf(),
            file,
            path,
            content,
            hash: hash.clone(),
            hash_before,
            applied_before: None,
            boards: None,
            writer: self.writer,
        });
        hash
    }

    /// Takes the local file for applied as it is written.
    pub(super) fn applied_with_write(&mut self, project_id: &str, config: Values) {
        if let Some(applied) = self.state.applied_local.get_mut(project_id) {
            let before = applied.replace(config);
            if let Some(write) = self.writes.last_mut() {
                write.applied_before = Some((project_id.to_owned(), before));
            }
        }
    }

    /// Keeps the open project's files as they are known now, so that the next look needs no disk. One that could not be
    /// read is tried again.
    pub(super) fn keep_known_files(&mut self) {
        if !self.ahead.as_ref().is_some_and(|ahead| ahead.is_kept) {
            return;
        }
        let open = self.state.active.as_ref();
        let Some(project) = open.map(|active| active.project.clone()) else {
            return;
        };
        let Some(folder) = self.known_folder(&project).map(Path::to_path_buf) else {
            return;
        };
        for file in [BoardFile::Team, BoardFile::Local] {
            let is_kept = match file {
                BoardFile::Team => {
                    self.state.team.is_some() || self.state.host_files.contains_key(&project)
                }
                BoardFile::Local => self.state.local.is_some(),
            };
            let is_known = || match self.known_text(&folder.join(file.name())) {
                Some(Ok(_)) => true,
                Some(Err(error)) => is_not_found(error),
                None => false,
            };
            if !is_kept && is_known() {
                self.load(&project, file);
            }
        }
    }
}
