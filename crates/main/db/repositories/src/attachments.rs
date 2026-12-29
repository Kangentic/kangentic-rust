//! The files attached to a task or a backlog item (`attachment-repository.ts`,
//! `backlog-attachment-repository.ts` and `attachment-paths.ts`).
//!
//! A row stores its file's whole path under the project's `.kangentic/`. So a project folder that moves leaves
//! every row naming the old place: `rewrite_path_prefix` moves them along, and `heal_moved_files` repairs
//! rows that were left behind.

use kangentic_database::{Stamps, write_transaction};
use kangentic_shared_types::{BacklogAttachment, Number, TaskAttachment};
use rusqlite::{Connection, params};

use crate::attachment_files::{
    AttachmentFiles, attachment_disk_name, from_base64, nothing_there, to_base64,
};
use crate::error::{Result, refused};
use crate::paths::{base_name, folder_of, join};
use crate::sql::{Row, all, at, column_of_all, first, from_row, run};

/// `replacePathPrefix(target, old_prefix, new_prefix)`: the same place under the new prefix, or `None` for a
/// path that is not under the old one.
pub type ReplacePathPrefix<'a> = &'a dyn Fn(&str, &str, &str) -> Option<String>;

/// A file to attach.
#[derive(Debug, Clone, Copy)]
pub struct NewAttachment<'a> {
    pub filename: &'a str,
    pub base64_data: &'a str,
    pub media_type: &'a str,
}

/// What the two tables differ in.
struct Table<T> {
    name: &'static str,
    /// The column that names the task or backlog item.
    owner: &'static str,
    /// The folder in `.kangentic/` that has one folder for each owner.
    folder: &'static str,
    /// What the text for a missing row calls it.
    label: &'static str,
    read: fn(&Row<'_>) -> rusqlite::Result<T>,
}

fn read_task_attachment(row: &Row<'_>) -> rusqlite::Result<TaskAttachment> {
    from_row!(row => TaskAttachment {
        id, task_id, filename, file_path, media_type, size_bytes, created_at
    })
}

fn read_backlog_attachment(row: &Row<'_>) -> rusqlite::Result<BacklogAttachment> {
    from_row!(row => BacklogAttachment {
        id, backlog_task_id, filename, file_path, media_type, size_bytes, created_at
    })
}

const TASKS: Table<TaskAttachment> = Table {
    name: "task_attachments",
    owner: "task_id",
    folder: "tasks",
    label: "Attachment",
    read: read_task_attachment,
};

const BACKLOG: Table<BacklogAttachment> = Table {
    name: "backlog_attachments",
    owner: "backlog_task_id",
    folder: "backlog",
    label: "Backlog attachment",
    read: read_backlog_attachment,
};

/// What both repositories do, on their own table.
struct Store<'a, T> {
    connection: &'a Connection,
    stamps: &'a dyn Stamps,
    files: &'a dyn AttachmentFiles,
    table: Table<T>,
}

/// What a new row has that its caller did not give.
struct Written {
    id: String,
    file_path: String,
    size_bytes: Number,
    created_at: String,
}

impl<T> Store<'_, T> {
    fn list(&self, owner_id: &str) -> Result<Vec<T>> {
        let Table {
            name, owner, read, ..
        } = self.table;
        let sql = format!("SELECT * FROM {name} WHERE {owner} = ? ORDER BY created_at ASC");
        Ok(all(self.connection, &sql, [owner_id], read)?)
    }

    fn get_by_id(&self, id: &str) -> Result<Option<T>> {
        let Table { name, read, .. } = self.table;
        let sql = format!("SELECT * FROM {name} WHERE id = ?");
        Ok(first(self.connection, &sql, [id], read)?)
    }

    fn paths(&self, owner_id: &str) -> Result<Vec<String>> {
        let Table { name, owner, .. } = self.table;
        let sql = format!("SELECT file_path FROM {name} WHERE {owner} = ? ORDER BY created_at ASC");
        Ok(column_of_all(self.connection, &sql, [owner_id])?)
    }

    /// Where an owner's attachments are written.
    fn folder(&self, project_path: &str, owner_id: &str) -> String {
        let parts = [".kangentic", self.table.folder, owner_id, "attachments"];
        join(project_path, &parts, self.files.windows_paths())
    }

    /// Writes the file, then its row. A file that cannot be written leaves no row.
    fn add(&self, project_path: &str, owner_id: &str, file: NewAttachment<'_>) -> Result<Written> {
        let id = self.stamps.new_id();
        let created_at = self.stamps.now();
        let folder = self.folder(project_path, owner_id);
        self.files.create_folder(&folder)?;
        let disk_name = attachment_disk_name(&id, file.filename);
        let file_path = join(&folder, &[&disk_name], self.files.windows_paths());
        let bytes = from_base64(file.base64_data);
        self.files.write(&file_path, &bytes)?;
        let size_bytes = Number::from(bytes.len());
        let Table { name, owner, .. } = self.table;
        let sql = format!(
            "INSERT INTO {name} (id, {owner}, filename, file_path, media_type, size_bytes, created_at)
             VALUES (?, ?, ?, ?, ?, ?, ?)"
        );
        let row = params![
            id,
            owner_id,
            file.filename,
            file_path,
            file.media_type,
            size_bytes.get(),
            created_at
        ];
        run(self.connection, &sql, row)?;
        Ok(Written {
            id,
            file_path,
            size_bytes,
            created_at,
        })
    }

    /// Removes a file and its row. The row goes even when the file does not.
    fn remove(&self, id: &str, file_path: &str) -> Result<()> {
        // The row is what the user sees, so it goes also when the file stays.
        let _ = self.files.remove_file(file_path);
        let sql = format!("DELETE FROM {} WHERE id = ?", self.table.name);
        run(self.connection, &sql, [id])?;
        Ok(())
    }

    /// Removes an owner's files and rows. The rows go even when a file does not. Answers the files' paths.
    fn remove_all(&self, owner_id: &str) -> Result<Vec<String>> {
        let paths = self.paths(owner_id)?;
        for path in &paths {
            // The rows are what the user sees, so they go also when a file stays.
            let _ = self.files.remove_file(path);
        }
        let Table { name, owner, .. } = self.table;
        let sql = format!("DELETE FROM {name} WHERE {owner} = ?");
        run(self.connection, &sql, [owner_id])?;
        Ok(paths)
    }

    /// Removes the folder of the first file, and the owner's folder above it, when they are empty.
    fn remove_empty_folders(&self, paths: &[String]) {
        if let Some(path) = paths.first() {
            let windows = self.files.windows_paths();
            let folder = folder_of(path, windows);
            if self.files.remove_folder(folder).is_ok() {
                // It stays when something else is in it.
                let _ = self.files.remove_folder(folder_of(folder, windows));
            }
        }
    }

    fn data_url(&self, file_path: &str, filename: &str, media_type: &str) -> Result<String> {
        match self.files.read(file_path) {
            Ok(bytes) => Ok(format!("data:{media_type};base64,{}", to_base64(&bytes))),
            Err(error) if nothing_there(&error, self.files.windows_paths()) => {
                refused(format!("Attachment file not found: {filename}"))
            }
            Err(error) => Err(error.into()),
        }
    }

    fn not_found<V>(&self, id: &str) -> Result<V> {
        refused(format!("{} {id} not found", self.table.label))
    }

    /// Gives each row, by its id, a new path.
    fn set_paths(&self, connection: &Connection, rows: &[(String, String)]) -> Result<usize> {
        let sql = format!("UPDATE {} SET file_path = ? WHERE id = ?", self.table.name);
        for (id, path) in rows {
            run(connection, &sql, [path, id])?;
        }
        Ok(rows.len())
    }

    fn rewrite_path_prefix(
        &self,
        old_prefix: &str,
        new_prefix: &str,
        replace: ReplacePathPrefix<'_>,
    ) -> Result<usize> {
        write_transaction(self.connection, |connection| {
            let sql = format!("SELECT id, file_path FROM {}", self.table.name);
            let rows: Vec<(String, String)> =
                all(connection, &sql, [], |row| Ok((at(row, 0)?, at(row, 1)?)))?;
            let moved: Vec<(String, String)> = rows
                .into_iter()
                .filter_map(|(id, path)| {
                    let rewritten = replace(&path, old_prefix, new_prefix)?;
                    (rewritten != path).then_some((id, rewritten))
                })
                .collect();
            self.set_paths(connection, &moved)
        })
    }

    /// Whether nothing is at the path. One that cannot be looked at for another reason counts as there.
    fn is_missing(&self, path: &str) -> bool {
        self.files
            .size(path)
            .is_err_and(|error| nothing_there(&error, self.files.windows_paths()))
    }

    fn heal_moved_files(
        &self,
        project_path: &str,
        replace: ReplacePathPrefix<'_>,
    ) -> Result<usize> {
        let Table { name, owner, .. } = self.table;
        let sql = format!("SELECT id, {owner}, file_path FROM {name}");
        let rows: Vec<(String, String, String)> = all(self.connection, &sql, [], |row| {
            Ok((at(row, 0)?, at(row, 1)?, at(row, 2)?))
        })?;
        let windows = self.files.windows_paths();
        let mut healed = Vec::new();
        for (id, owner_id, path) in rows {
            if replace(&path, project_path, project_path).is_some() {
                continue;
            }
            let folder = self.folder(project_path, &owner_id);
            let expected = join(&folder, &[base_name(&path, windows)], windows);
            // The expected file is on this disk and usually missing, so it is looked at first. The stored path
            // may be on a drive that is slow to answer.
            if !self.is_missing(&expected) && self.is_missing(&path) {
                healed.push((id, expected));
            }
        }
        if healed.is_empty() {
            return Ok(0);
        }
        write_transaction(self.connection, |connection| {
            self.set_paths(connection, &healed)
        })
    }
}

/// The files attached to tasks.
pub struct AttachmentRepository<'a> {
    store: Store<'a, TaskAttachment>,
}

impl<'a> AttachmentRepository<'a> {
    #[must_use]
    pub fn new(
        connection: &'a Connection,
        stamps: &'a dyn Stamps,
        files: &'a dyn AttachmentFiles,
    ) -> Self {
        Self {
            store: Store {
                connection,
                stamps,
                files,
                table: TASKS,
            },
        }
    }

    /// A task's attachments, oldest first.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn list(&self, task_id: &str) -> Result<Vec<TaskAttachment>> {
        self.store.list(task_id)
    }

    /// # Errors
    /// When `SQLite` fails.
    pub fn get_by_id(&self, id: &str) -> Result<Option<TaskAttachment>> {
        self.store.get_by_id(id)
    }

    /// The paths of a task's files, oldest first.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn get_paths_for_task(&self, task_id: &str) -> Result<Vec<String>> {
        self.store.paths(task_id)
    }

    /// Writes a file into the project's folder and attaches it to a task.
    ///
    /// # Errors
    /// When the file cannot be written, which leaves no row, or `SQLite` fails.
    pub fn add(
        &self,
        project_path: &str,
        task_id: &str,
        file: NewAttachment<'_>,
    ) -> Result<TaskAttachment> {
        let written = self.store.add(project_path, task_id, file)?;
        Ok(TaskAttachment {
            id: written.id,
            task_id: task_id.to_owned(),
            filename: file.filename.to_owned(),
            file_path: written.file_path,
            media_type: file.media_type.to_owned(),
            size_bytes: written.size_bytes,
            created_at: written.created_at,
        })
    }

    /// Removes an attachment and its file. An id that is not there is passed over.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn remove(&self, id: &str) -> Result<()> {
        match self.get_by_id(id)? {
            Some(attachment) => self.store.remove(id, &attachment.file_path),
            None => Ok(()),
        }
    }

    /// Removes a task's attachments, their files, and their folder when it is empty after that.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn delete_by_task_id(&self, task_id: &str) -> Result<()> {
        let paths = self.store.remove_all(task_id)?;
        self.store.remove_empty_folders(&paths);
        Ok(())
    }

    /// The file as a `data:` URL.
    ///
    /// # Errors
    /// When there is no such attachment, its file is gone or cannot be read, or `SQLite` fails.
    pub fn get_data_url(&self, id: &str) -> Result<String> {
        match self.get_by_id(id)? {
            Some(found) => {
                self.store
                    .data_url(&found.file_path, &found.filename, &found.media_type)
            }
            None => self.store.not_found(id),
        }
    }

    /// Points every row under `old_prefix` at the same place under `new_prefix`, for a project folder that
    /// moved. Archived tasks are included. Answers how many rows changed.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn rewrite_path_prefix(
        &self,
        old_prefix: &str,
        new_prefix: &str,
        replace: ReplacePathPrefix<'_>,
    ) -> Result<usize> {
        self.store
            .rewrite_path_prefix(old_prefix, new_prefix, replace)
    }

    /// Points each row outside `project_path` at the same file in its task's folder there, when that file is
    /// there and the stored one is gone. Answers how many rows changed.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn heal_moved_files(
        &self,
        project_path: &str,
        replace: ReplacePathPrefix<'_>,
    ) -> Result<usize> {
        self.store.heal_moved_files(project_path, replace)
    }
}

/// The files attached to backlog items. Each item's row counts its own.
pub struct BacklogAttachmentRepository<'a> {
    store: Store<'a, BacklogAttachment>,
}

impl<'a> BacklogAttachmentRepository<'a> {
    #[must_use]
    pub fn new(
        connection: &'a Connection,
        stamps: &'a dyn Stamps,
        files: &'a dyn AttachmentFiles,
    ) -> Self {
        Self {
            store: Store {
                connection,
                stamps,
                files,
                table: BACKLOG,
            },
        }
    }

    /// An item's attachments, oldest first.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn list(&self, backlog_task_id: &str) -> Result<Vec<BacklogAttachment>> {
        self.store.list(backlog_task_id)
    }

    /// # Errors
    /// When `SQLite` fails.
    pub fn get_by_id(&self, id: &str) -> Result<Option<BacklogAttachment>> {
        self.store.get_by_id(id)
    }

    /// The paths of an item's files, oldest first.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn get_paths_for_task(&self, backlog_task_id: &str) -> Result<Vec<String>> {
        self.store.paths(backlog_task_id)
    }

    /// Writes a file into the project's folder and attaches it to an item.
    ///
    /// # Errors
    /// When the file cannot be written, which leaves no row, or `SQLite` fails.
    pub fn add(
        &self,
        project_path: &str,
        backlog_task_id: &str,
        file: NewAttachment<'_>,
    ) -> Result<BacklogAttachment> {
        let written = self.store.add(project_path, backlog_task_id, file)?;
        self.sync_attachment_count(backlog_task_id)?;
        Ok(BacklogAttachment {
            id: written.id,
            backlog_task_id: backlog_task_id.to_owned(),
            filename: file.filename.to_owned(),
            file_path: written.file_path,
            media_type: file.media_type.to_owned(),
            size_bytes: written.size_bytes,
            created_at: written.created_at,
        })
    }

    /// Removes an attachment and its file. An id that is not there is passed over.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn remove(&self, id: &str) -> Result<()> {
        if let Some(attachment) = self.get_by_id(id)? {
            self.store.remove(id, &attachment.file_path)?;
            self.sync_attachment_count(&attachment.backlog_task_id)?;
        }
        Ok(())
    }

    /// Removes an item's attachments, their files, and their folder when it is empty after that.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn delete_by_task_id(&self, backlog_task_id: &str) -> Result<()> {
        let paths = self.store.remove_all(backlog_task_id)?;
        self.sync_attachment_count(backlog_task_id)?;
        self.store.remove_empty_folders(&paths);
        Ok(())
    }

    /// The file as a `data:` URL.
    ///
    /// # Errors
    /// When there is no such attachment, its file is gone or cannot be read, or `SQLite` fails.
    pub fn get_data_url(&self, id: &str) -> Result<String> {
        match self.get_by_id(id)? {
            Some(found) => {
                self.store
                    .data_url(&found.file_path, &found.filename, &found.media_type)
            }
            None => self.store.not_found(id),
        }
    }

    /// Points every row under `old_prefix` at the same place under `new_prefix`, for a project folder that
    /// moved. Answers how many rows changed.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn rewrite_path_prefix(
        &self,
        old_prefix: &str,
        new_prefix: &str,
        replace: ReplacePathPrefix<'_>,
    ) -> Result<usize> {
        self.store
            .rewrite_path_prefix(old_prefix, new_prefix, replace)
    }

    /// Points each row outside `project_path` at the same file in its item's folder there, when that file is
    /// there and the stored one is gone. Answers how many rows changed.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn heal_moved_files(
        &self,
        project_path: &str,
        replace: ReplacePathPrefix<'_>,
    ) -> Result<usize> {
        self.store.heal_moved_files(project_path, replace)
    }

    fn sync_attachment_count(&self, backlog_task_id: &str) -> Result<()> {
        let sql = "UPDATE backlog_tasks SET attachment_count = (
                     SELECT COUNT(*) FROM backlog_attachments WHERE backlog_task_id = ?
                   ) WHERE id = ?";
        run(
            self.store.connection,
            sql,
            [backlog_task_id, backlog_task_id],
        )?;
        Ok(())
    }
}
