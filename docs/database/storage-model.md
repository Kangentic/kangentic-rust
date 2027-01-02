---
type: Reference
title: Storage model
description: The two-database split, where index.db and each project database live (KANGENTIC_DATA_DIR override), the connection settings and checkpoint policy, the dialog and soft reads when index.db cannot be read, the global tables, the connection methods and the seven default swimlanes.
tags: [database, sqlite, wal, storage]
sources:
  - resource: crates/main/config/src/databases/open.rs
  - resource: crates/main/config/src/databases/dialog.rs
  - resource: crates/main/core/src/db/database_dialog.rs
  - resource: crates/main/config/src/databases/soft.rs
  - resource: crates/main/config/src/databases/lock_probe.rs
  - resource: crates/main/config/src/config/data_folder.rs
  - resource: crates/main/db/database/src/connection.rs
  - resource: crates/main/db/database/src/schema/global.sql
  - resource: crates/main/db/database/src/upkeep.rs
  - resource: crates/main/retrieval/index/src/store/checkpoint_driver.rs
  - resource: crates/main/retrieval/worker/src/worker/checkpoints.rs
---
# Storage model

## Two-Database Architecture

Kangentic uses a two-database design:

- **Global DB** (`<configDir>/index.db`) -- stores the project list, global configuration, dev-server port reservations, and agent accounts.
- **Per-project DB** (`<configDir>/projects/<projectId>.db`) -- stores tasks, swimlanes, actions, and sessions for a single project.

This separation keeps project data isolated. Deleting a project removes its database file. First it
takes its tasks out of the workflows other databases hold (`detach_project` in
`crates/main/workflows/src/service/project_removal.rs`): links in other homes that name its tasks go, tasks in
other projects in a workflow it was home to become ordinary tasks, and a running or paused workflow
homed elsewhere that is left with no task is deleted from its home database (only when every project
could be read). Nothing else in another project's database changes.

## Database Locations

The config directory is platform-dependent:

| Platform | Path |
|----------|------|
| Windows | `%APPDATA%/kangentic/` |
| macOS | `~/Library/Application Support/kangentic/` |
| Linux | `$XDG_CONFIG_HOME/kangentic/` (defaults to `~/.config/kangentic/`) |

That is 0.74.0's folder. Until this app replaces 0.74.0 it uses one of its own
([Data, and what the app refuses](../contributing/rust-app.md#data-and-what-the-app-refuses)).

The `KANGENTIC_DATA_DIR` environment variable names another folder, and all database files are then stored
under it. The option `--data-dir=<folder>`, or `--data-dir <folder>`, does the same for one start. The
variable goes before it.

## Configuration

A connection is set up in this order (`crates/main/db/database/src/connection.rs`):

1. `busy_timeout = 5000`, so a statement waits up to 5 seconds for a lock before `SQLITE_BUSY`.
2. The file's tables are compared with 0.74.0's ([Migrations](migrations.md#opening-a-file)).
3. Defensive mode on, and double-quoted strings off, as 0.74.0's SQLite driver was built.
4. `cache_size = -16000`, a page cache of about 16 MB.
5. `journal_mode = WAL`, so reads do not block the writer.
6. `synchronous = NORMAL`, only when the journal did become WAL.
7. `foreign_keys = ON`.

The busy timeout comes first because it covers only the statements after it, and the switch to WAL
takes a lock: it creates the `-wal` and `-shm` sidecars. It is the statement most likely to collide.

At NORMAL in WAL mode a commit appends to the WAL without syncing it to disk, and the sync happens at
checkpoint. In 0.74.0 thirty commits took 0.4 ms at NORMAL and 26 ms at FULL. NORMAL keeps the database
consistent and gives up only the last few commits on a power cut or OS crash. The switch to WAL fails
without an error where the file system cannot support it, and such a database keeps the FULL default,
which is the safe setting for a rollback journal.

A project connection adds two more. `journal_size_limit = 67108864` cuts a WAL that grew past 64 MB in
a burst back to that size when a checkpoint resets it. `wal_autocheckpoint` decides who checkpoints.

### Checkpoints

SQLite runs an auto-checkpoint on the connection whose commit crosses the limit (1,000 pages by
default), so that commit waits for the copy and its sync. The terminal host's connection sets the limit
to 0. While the search worker runs, the worker and the core do too, and the core asks the worker for a PASSIVE
checkpoint of every project database it has open every 5 s (`db.checkpoint`,
`crates/main/retrieval/index/src/store/checkpoint_driver.rs`). It skips a round while the last one is still
running. PASSIVE never waits for or blocks a writer, which is why it is the only mode used: FULL,
RESTART and TRUNCATE wait on writers. When the worker goes down, the core sets 1,000 back at once, so
no WAL grows unchecked.

The worker also checkpoints a database after its own commits, at most once a second, because the 5 s
request waits behind a long job. In 0.74.0, with auto-checkpoint on in the worker, its next commit after
a terminal flood copied every page the terminal host had written: 363 to 479 ms inside a 16-row commit.

Both kinds of checkpoint run on a thread of the worker with its own connection to each file
(`crates/main/retrieval/worker/src/worker/checkpoints.rs`). A checkpoint copies every page written since
the last one, so its length follows the WAL and the disk. On the request loop it held every call behind
it: in 0.74.0 a worker was killed five times in 80 minutes that way, and each kill threw the copy away.
Two requests for one file share a copy, and the thread closes its connection when a project is closed
for deletion. When the thread does not start or ends, the checkpoints run on the request loop, under
their own watchdog labels (`db:checkpoint-tick`, `db:checkpoint-after-write`). The core leaves a worker
whose watchdog names one of those labels running for up to a minute (`CHECKPOINT_HOLD_MAX`).

A PASSIVE checkpoint holds no write lock, and a held write lock is why a stuck worker is killed. For the
same reason, a call that times out while the app is in the background and the worker holds its App Nap
activity fails without a kill, unless `another_connection_holds_write_lock`
(`crates/main/config/src/databases/lock_probe.rs`) finds a project database's write lock held. It tries
`BEGIN IMMEDIATE` with a zero busy timeout and rolls back, so it never waits.

## When the global database cannot be read

`SQLITE_IOERR`, `SQLITE_READONLY`, and `SQLITE_BUSY` on `index.db` come from outside: an antivirus
scan, a OneDrive or Dropbox sync lock, a read-only or full volume, or failing storage. There is nothing
to fix in the query, so the policy is to say so rather than to retry silently or fail opaquely.

Reads of the global database go through `softly` (`crates/main/config/src/databases/soft.rs`), which
returns a fallback instead of failing and logs once per operation. `project:list` and
`projectGroup:list` answer with an empty list and raise a dialog. `project:getCurrent` answers null and
raises none, because `project:list` already speaks for both.

The dialog (`crates/main/config/src/databases/dialog.rs`) names the file, the error and the likely
causes, with Retry and Quit. When the data folder cannot be made, it says so and names the folder, with
the cause when `crates/main/config/src/config/data_folder.rs` can tell one (a missing drive, a dangling
link, an invalid character). Retry closes the cached connection and opens the file again. When that
works, the dialog can come again for a later failure, and the page loads the project list again. Quit
closes the app. There is one dialog for as long as the database cannot be read, and none under
`NODE_ENV=test`.

The start asks the same way before it goes on. The window is there by then, with no project in it. So after a
Retry that works the core opens the folder that the start named, or else the last project, and has the page load again.
When the folder of that project is gone, the page then asks where it is. A dialog that finds no window yet waits up
to a minute for one. After Quit the window closes
before the core ends (`crates/main/core/src/db/database_dialog.rs`).

Writes are never softened: a change that swallows its failure reports a success that did not happen
(see `.claude/rules/project-scoped-ipc.md`).

Advisory tables raise no dialog. A failed read of the dev-port ledger only logs.

## Global DB Schema

### projects table

| Column | Type | Constraints | Default |
|--------|------|-------------|---------|
| id | TEXT | PRIMARY KEY | |
| name | TEXT | NOT NULL | |
| path | TEXT | NOT NULL | |
| github_url | TEXT | | NULL |
| default_agent | TEXT | NOT NULL | 'claude' |
| default_model | TEXT | | NULL |
| default_effort | TEXT | | NULL |
| group_id | TEXT | | NULL |
| position | INTEGER | NOT NULL | 0 |
| remote_host_id | TEXT | | NULL |
| remote_path | TEXT | | NULL |
| last_opened | TEXT | NOT NULL | |
| created_at | TEXT | NOT NULL | |

`remote_host_id` and `remote_path` are set together for a project whose repo is on an SSH host (see
[SSH remote hosts](../platforms/ssh-remote.md)): the `ssh_hosts` row it runs on and the repo's folder there.
Both are NULL for a project on this computer. For a remote project `path` is a local shell folder under
Kangentic's config folder, not the repo.

### ssh_hosts table

A Linux machine Kangentic runs agents on over SSH. Holds no password and no key material.

| Column | Type | Constraints | Default |
|--------|------|-------------|---------|
| id | TEXT | PRIMARY KEY | |
| name | TEXT | NOT NULL | |
| destination | TEXT | NOT NULL | |
| key_path | TEXT | | NULL |
| key_created | INTEGER | NOT NULL | 0 |
| created_at | TEXT | NOT NULL | |
| removed_at | TEXT | | NULL |
| reveal_pending | INTEGER | NOT NULL | 0 |

`destination` is what `ssh` is given. `key_path` names a private key file in Kangentic's own folder, or is
NULL when the host signs in through the user's SSH config. `key_created` is 1 when Kangentic made that key,
so removing the host also deletes it and its line on the host.

`removed_at` is NULL for a host in use. Removing a host sets it and keeps the row, which hides the host's
projects without deleting them: `ProjectRepository::list()`, `get_by_id()` and `get_last_opened()` leave them out,
and `list_including_hidden()`, `list_hidden()` and `list_on_host()` still find them. Adding the same address again
clears it, so each project's `remote_host_id` still points at the host, and sets `reveal_pending`. That is 1
until the host's first connection has ended what it still runs for those projects and started them, so a restart
in between does not resume an agent beside one a Remove could not stop.

### project_groups table

| Column | Type | Constraints | Default |
|--------|------|-------------|---------|
| id | TEXT | PRIMARY KEY | |
| name | TEXT | NOT NULL | |
| position | INTEGER | NOT NULL | |
| is_collapsed | INTEGER | NOT NULL | 0 |

### global_config table

| Column | Type | Constraints |
|--------|------|-------------|
| key | TEXT | PRIMARY KEY |
| value | TEXT | NOT NULL |

### dev_ports table

Dev-server port reservations. GLOBAL rather than per-project by necessity, not
by policy: ports are a machine-wide resource, so two projects both defaulting to
5173 is exactly the collision a per-project table could not see.

| Column | Type | Constraints |
|--------|------|-------------|
| port | INTEGER | PRIMARY KEY |
| project_id | TEXT | NOT NULL |
| task_id | TEXT | NOT NULL |
| allocated_at | TEXT | NOT NULL |

Indexes: `idx_dev_ports_project` on `project_id`, and `idx_dev_ports_task` on
`task_id`. The `task_id` index is deliberately **NOT unique** -- a task may hold
several ports (an API, a frontend, a mock server), reserved together so a
sibling task cannot be handed one in between. `port` stays the primary key, so a
PORT still cannot be held twice.

A row is ADVISORY, never authoritative: whether a port is actually usable is
answered by a bind-and-connect probe (`crates/main/dev-ports/src/lib.rs`),
which is what lets a stale reservation self-correct instead of permanently
burning a port. Rows are released when the task is deleted
(`TaskRepository::delete`) or its project is removed (`ProjectRepository::delete`);
there is no background reclaim.

### agent_accounts table

The accounts each agent runs on. Global because an account is a machine-wide login
that every project shares. `position` is the run order within one agent. Key-file rows hold the
path of the user's key file and the variable names in it, never a key. See
[Agent accounts](../integrations/accounts.md).

| Column | Type | Constraints | Default |
|--------|------|-------------|---------|
| id | TEXT | PRIMARY KEY | |
| agent | TEXT | NOT NULL | |
| kind | TEXT | NOT NULL, CHECK in (`default`, `folder`, `key-file`) | |
| folder_path | TEXT | | NULL |
| key_file_path | TEXT | | NULL |
| key_names | TEXT | NOT NULL | '[]' |
| email | TEXT | | NULL |
| org_id | TEXT | | NULL |
| plan | TEXT | | NULL |
| status | TEXT | NOT NULL | 'ok' |
| position | INTEGER | NOT NULL | |
| history_private | INTEGER | NOT NULL | 0 |
| last_usage_json | TEXT | | NULL |
| last_usage_at | TEXT | | NULL |
| created_at | TEXT | NOT NULL | |
| absent_windows_json | TEXT | | NULL |
| refused_at | TEXT | | NULL |
| refused_text | TEXT | | NULL |
| picked_at | TEXT | | NULL |
| hidden_at | TEXT | | NULL |
| usage_source | TEXT | | NULL |

Index: `idx_agent_accounts_agent` on `(agent, position)`. `org_id` is the organization the CLI
reports for the login, null until a sign-in read fills it. With `email` it names one login. `status`
is one of `ok`, `signed-out`, `no-subscription`, `not-found`, `link-failed` or `replaced`. A
`replaced` row keeps its email after another login took its home, and takes no session or usage.
`refused_at` is the UTC time the provider first refused a turn on the account for its plan (task
#1278). While it is set, a row whose stored `status` is `ok` reads `no-subscription`, so a sign-in read
that still reports the lapsed plan cannot clear it. `refused_text` is the provider's first sentence,
shown on the row. An answered check turn clears both.
`picked_at` is the UTC time Switch to picked the account under Automatic order (task #1279), set on
at most one row per agent. While the account has room, Automatic order keeps it first. It is cleared
by the first ranking that finds the account without room (at its limit, refused, signed out), with the row when it is removed, by a
drag and while Order is Manual, and it is not a field of `AgentAccount`.
`hidden_at` is the UTC time the user removed the agent's own login (task #1347), set only on a
`default` row. The row stays, since a spawn falls back on it, but it is not listed and gets no check
turn or usage read. It clears when the home takes a new login, Add account signs in its login, or it
is the agent's only account again ([agent accounts](../integrations/accounts.md)).
`history_private` is 1 when the account folder's
`history.jsonl` could not be hard linked to the agent's home, so that account keeps its own prompt
history. `last_usage_json` holds the account's last usage windows, read when no session runs on it.
`absent_windows_json` holds the ids of the agent's declared usage windows the account's plan does not
have (a Claude plan with no 5h limit), as a JSON array. Only an idle usage read writes it, a live
report of one of those windows takes it off, and `clear_usage` clears it with the usage.
`usage_source` says what stored the account's readings (task #1494): `idle` once an idle usage read
stored one, `live` when the first reading came from a running session's report and no idle read
stored one since. It never moves from `idle` back to `live`, and `clear_usage` clears it. A live
report on a row that held a reading before the column leaves it null, until an idle read sets it to
`idle`. It is not a field of `AgentAccount`: only the
`no-cache` usage report reads it (`usage_source_of`).
Each project database's `sessions.account_id` names the row of the home a session was spawned in,
written at insert. A live session whose home changes login follows the new login in memory only, so
the column keeps the spawn-time row.

### removed_agent_accounts table

The name each account removed from the list had, by its id (task #1248). A task's artifact links
store the account id they were published from (`TaskArtifact.account_id`), and the login can still
open them after the account's row is gone, so the artifacts menu keeps naming it.
`AgentAccountRepository::delete` writes the row in the same transaction as the delete, for an account
that has a name (`account_display_name`). `hide` writes it the same way for the own login it hides
(task #1347), and `reveal` deletes it again, since a listed account is not removed. Local only,
like the accounts.

| Column | Type | Constraints | Default |
|--------|------|-------------|---------|
| id | TEXT | PRIMARY KEY | |
| agent | TEXT | NOT NULL | |
| name | TEXT | NOT NULL | |
| removed_at | TEXT | NOT NULL | |

## Connection Management

`Databases` (`crates/main/config/src/databases/open.rs`) holds every open database of a process. All
queries are synchronous through `rusqlite`, and one thread at a time has the databases, so nothing gets
between two statements of one piece of work. The same thread can ask again while it holds a connection.

- `global()`: the global database, opened on first use.
- `project(id)`: a project's database, opened on first use and cached. In the core it creates, repairs
  and seeds. In the search worker (`ProjectAccess::Guest`) it only opens a file that is there.
- `existing_project(id)` reads an id another record stored (a workflow's home, a link's far end, a
  planned task's board), which can outlive its project. It returns the open connection, or opens one
  only when the file is there, and returns none otherwise. It never creates a file.
- `open_project(id)` returns the open connection and never opens one, for late work such as a last
  transcript write.
- `peek_project(id, read)` runs `read` on a connection it closes again: a 100 ms busy timeout, no
  repairs, not cached. It returns none when the file does not exist. The workflow engine looks at an
  unopened board through it. The connection is read-write but only reads, since closing a read-only
  connection to a WAL database leaves its `-wal` and `-shm` behind.
- `close_project(id)`: close and remove from the cache on project delete.
- `close_all()`: close all connections when the app quits.

A connection is cached only after the open succeeded. A failed one is closed, so a retry opens the file
again. The terminal host writes transcripts on a connection of its own.

## Default Seed Data

New projects are seeded with 7 default swimlanes, and so is a board that has no column when it opens:

1. **To Do** (role: `todo`)
2. **Planning** (`permission_mode = 'plan'`, `plan_exit_target_id` = Executing)
3. **Executing**
4. **Code Review**
5. **Testing**
6. **Merge**
7. **Done** (role: `done`, seeded `is_archived = 1`)

They are on the project's first board, its home board. That one gets its row in the `boards` table on the same open, see
[Board tables](board-tables.md).

Planning through Merge are seeded `auto_spawn = 1`, so a task moved into any of them starts an
agent; To Do and Done are seeded `auto_spawn = 0`. Every lane seeds `auto_command` as null and no
automations (`DEFAULT_SWIMLANES` in `crates/main/db/database/src/upkeep.rs`).

Done is the one lane seeded archived, and that is structural rather than a user choice: the board
renders it as the collapsed `DoneSwimlane` instead of a normal column, and
`crates/main/config/src/config/board/apply.rs` sets the flag from the `done` role on every board-config
apply. Anything that filters swimlanes on `is_archived` therefore drops Done unless it carves the role
out, which is why the MCP read tools have explicit done-column handling. See
[kangentic_list_columns](../integrations/mcp-server/column-tools.md#kangentic_list_columns).

No lane is seeded with a `description`: it is left empty for the user to fill in, because a
`description` round-trips into the project's committed `kangentic.json` and a prefilled one would
land in every user's repo.

**No automations are seeded, and no actions or transitions.** A fresh board starts with an empty
automations list on every column. Planning still opens its agent in plan mode, which comes from the
column's own `permission_mode`.
