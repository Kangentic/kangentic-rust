---
type: Reference
title: Migrations
description: What happens when the app opens a database, covering what it compares and refuses, the indexes, triggers and rows it repairs on each open, the rows of a new database, the schema_meta flags and how a table is changed later.
tags: [database, migrations, schema]
sources:
  - resource: crates/main/db/database/src/connection.rs
  - resource: crates/main/db/database/src/schema.rs
  - resource: crates/main/db/database/src/upkeep.rs
  - resource: crates/main/db/database/src/schema/global.sql
  - resource: crates/main/db/database/src/schema/project.sql
---
# Migrations

The app opens data of 0.74.0 and later, so it has no chain of older migrations and no version number.
The tables, indexes and triggers are two SQL scripts:
`crates/main/db/database/src/schema/global.sql` for `index.db`, which is that of 0.74.0 word for word, and
`schema/project.sql` for a project's database, which is that of 0.77.0. An open compares the file with its script,
then adds what came later, makes it, repairs it or refuses it (`crates/main/db/database/src/connection.rs`).
0.74.0, 0.77.0 and the app can read the same file, one at a time. 0.74.0 knows no boards, so it shows the
columns of all of them as one board.

## Opening a file

1. The connection waits up to 5 s for another connection's lock.
2. The file is compared with the script inside a read transaction. This writes nothing, and it comes
   before the switch to a write-ahead log, which would.
3. The connection gets its settings (see [Storage model](storage-model.md#configuration)).
4. A new file gets its tables. An existing one gets [what came after 0.74.0](#what-came-after-0740) and its missing
   indexes and triggers, and a project's database also has its rows repaired. All of it is one write transaction. When another process
   changed the tables since step 2, the file is compared again. A global database that lacks nothing
   takes no write lock, so another program's long write does not hold up the start. A project's repairs
   take the lock on every open.

A second process that shares a project database, such as the search worker, attaches to it
(`attach_project`). It neither compares nor repairs, and the file has to be there.

## What is refused

A refused file is not changed. When a crash left writes in its write-ahead log, closing does not copy
them in either. The error reads "`<path>` does not hold the tables of Kangentic 0.74.0, and older data
is not updated", followed by the differences. For a project it shows as the toast "Couldn't open project".
For the project that opens at the start it stands in red at the foot of the window. For `index.db` it stands
there too, and the [dialog with Retry and Quit](storage-model.md#when-the-global-database-cannot-be-read) names it.
To bring an older file up to date, open it in 0.74.0 once.

A file is refused for any of these:

- A table of the script, or one of its columns, is missing, and it is none that [came after 0.74.0](#what-came-after-0740).
- A column has another type, default, `NOT NULL` or key, or a table refers to other rows or has other
  rules.
- A table has an unknown column that every new row would have to fill, so 0.74.0 could add no row.
- An index or trigger of the script has the same name and other SQL, or the full-text table differs.
- One of the indexes 0.74.0 makes once, with its table, is missing: `idx_task_attachments_task_id`,
  `idx_backlog_position`, `idx_backlog_external`, `idx_backlog_attachments_task_id` or
  `idx_tasks_display_id`. An index under an older name with the same columns counts.
- A project database lacks one of the [`schema_meta` flags](#flags-in-schema_meta). Its tables look right,
  but its rows were never changed.

Two differences are accepted. The columns can be in another order, as in every database that was
updated to 0.74.0. A later version can add a column that a new row may leave out.

0.74.0 finished a project database that a kill left half made. The app refuses it, and adding the
project again makes a new one. The app makes a database in one transaction, so it leaves no such file.

## What came after 0.74.0

A project file without these is not refused. The open adds them, in the same write transaction as the repairs:

| What | Since |
|------|-------|
| The table [`boards`](board-tables.md#boards-table) | 0.77.0 (migration 135) |
| `swimlanes.board_id`, which may be empty | 0.77.0 (migration 135) |

The list is `added_tables` and `added_columns` of `Schema` (`crates/main/db/database/src/schema.rs`). Only what the
comparison found missing is added, so a second open adds nothing.

## What is made again and dropped

A missing index or trigger is made again, as 0.74.0 did on each open. A project database also drops
what older versions made and would make again when they open the file:
`trg_sessions_delete_transcript`, `trg_sessions_delete_memory`, `trg_memory_chunks_ai`, `_ad` and
`_au`, `idx_memory_chunks_doc` and `idx_command_terminal_history_ended`. Why each went is in
[Knowledge Graph tables](knowledge-graph-tables.md) and [Session tables](session-tables.md).

## Repairs on each open of a project

A shared board file or an older version of the app can write old values into a current database, so
these run on every open, in this order (`repair` in `upkeep.rs`):

1. When no row of `swimlane_transitions` is from any column (`*`), the explicit ones are made so. The
   lowest order of each target and action stays.
2. A `spawn_agent` action loses its `permissionMode` key, and an old default prompt template, or any that has
   `Task: {{title}}` in it, becomes `{{task_xml}}{{attachments}}`. A template that lacks `{{attachments}}` gets it. A config that cannot
   be read stays as it is.
3. Old permission modes get their current names, on columns and sessions: `manual` becomes `default`,
   and `bypass-permissions` becomes `bypassPermissions`. On columns, `project-settings` also becomes
   `default`, and `dangerously-skip` becomes `bypassPermissions`.
4. A column with role `backlog` or `todo` that is still named "Backlog" or "Not Started" is renamed
   "To Do", and role `backlog` becomes `todo`. Then every role other than `todo` and `done` is cleared. The order matters: clearing first
   would leave the board with no To Do column. `role` is plain text with no constraint, and in 0.74.0
   an unknown role from a teammate's `kangentic.json` blanked the board.
5. The highest task number is recorded in `project_meta` when it is not there, so a deleted task's
   number is not given again.
6. A `spawn_agent` action that names `agent: 'claude'` loses it, because it would override the
   project's and the column's agent.
7. An empty `usage_history` is filled from the sessions that have a cost. These rows name no
   conversation, so two sessions of one conversation each count its whole cost. 0.74.0 does the same.
8. A board with no column gets the [default columns](storage-model.md#default-seed-data).
9. A project with no home board gets one, and each column with no board, or with a board that is gone, is put on it. 0.74.0
   inserts columns with no `board_id`, so this runs on every open. It writes only when a row is wrong.
10. A Design agent session that is missing from `usage_history` is added, and the per-session costs of
   those conversations are worked out again. This repairs a ledger write that failed.

## A new database

The script makes a new file. A project also gets the seed rows: the display id high water mark, the
default columns, the home board they are on, and every `schema_meta` flag, because no row of a new board needs a change.

## Flags in schema_meta

0.74.0 changed stored rows once and recorded each change under a key in `schema_meta`. The app runs
none of these changes. It requires the five keys, and it writes them into a new database.

| Key | What 0.74.0 changed |
|-----|---------------------|
| `automations_migrated_at` | Actions and transitions became column automations. |
| `artifacts_folded_at` | Artifact links that differed only in a Claude link's fragment were folded into one (migration 113). |
| `workflow_task_holds_released_at` | Workflow tasks lost their paused automations. |
| `text_match_not_stripped_at` | A leading `!` came off saved Text matches before `!` began to mean "not" (migration 107). |
| `task_filters_two_lists_at` | Task filters became the `{ "with", "without" }` form (migration 121). |

## Migration numbers on other pages

The table pages name a column's migration by the number the Electron app gave it. A row from before that
migration holds the column's default.

- **Migration 59.** Clears a column role that is neither `todo` nor `done` (repair 4 above).
- **Migration 95.** Dropped `handoffs.packet_json`.
- **Migration 96.** Keyed `session_messages_sent` on the task, so a message can be held for it.
- **Migration 97.** `sessions.start_head_sha`.
- **Migration 114.** `sessions.open_turn` and `carried_owner_turn`.
- **Migration 115.** `sessions.agent_never_ran_at`.
- **Migration 116.** `sessions.prompt_owed_swimlane_id`.
- **Migration 124.** `session_messages_sent.template`.
- **Migration 125.** `sessions.owed_messages`.
- **Migration 126.** `sessions.queued_at`.
- **Migration 132.** `sessions.conversation_missing_at`.
- **Migration 135.** The table `boards` and `swimlanes.board_id`.
- **Migration 136.** `idx_tasks_archived_by_column`.

## Work after the open

Some storage work is too slow for an open. The search worker does it: it builds the larger indexes on
`memory_chunks`, converts old terminal transcripts into chunk rows, and moves old vectors into the
current tables. It also makes the vector tables, which need an extension only it loads. See
[Knowledge Graph tables](knowledge-graph-tables.md).

## Changing a table

A file without a new table or column counts as another one, so it also goes into `added_tables` or
`added_columns` of `Schema`. A new table, and a column that may be empty, are the changes an older version still opens. A column that is removed or changes type shuts
older versions out. The steps are in `.claude/skills/add-migration/SKILL.md`.
