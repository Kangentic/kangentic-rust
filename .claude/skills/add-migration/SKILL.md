---
name: add-migration
description: Change the tables of the Rust app's database, or the rows an older version left in it
allowed-tools: Read, Glob, Grep, Edit, Write, Bash(cargo:*), Bash(node:*), Agent
argument-hint: <what changes>
---

# Add a migration

**Usage:** `/add-migration Add a priority column to tasks`

**Arguments:** $ARGUMENTS

## May you?

**Not during the port.** The tables are those of 0.74.0, word for word, so that both programs can open one file.
`crates/main/db/database/tests/` compares them with the original. A table that seems wrong is ported as it is and named in the
report. When a task cannot be done without a change of a table, end on `Needs owner: <the change and why>`.

The rest of this page is for the time after parity.

## How a file is opened

`crates/main/db/database/src/connection.rs` compares the file with the schema, before it writes anything:

| Answer | What happens |
|--------|--------------|
| `Empty` | `Schema::create` runs the script. A project also gets `upkeep::seed` |
| `Current` | `Schema::restore` makes the missing indexes and triggers. A project also gets `upkeep::repair` |
| `Other` | the file is refused and stays as it was |

All of it is one `write_transaction`. There is no list of migrations and no version number, because the port reads
data from 0.74.0 and up only.

What a file may have beyond the schema: a column that may be left out in a new row. 0.74.0 reads such a file too. A new
column that must be filled is refused, because 0.74.0 could add no row.

## Which change

**A new column that may be empty.** The usual one, and the only one an older version survives.

1. Add it to `src/schema/project.sql` or `global.sql`.
2. A file from before has no such column, so `compare` calls it `Other`. Give `Schema` a list `added` of
   `(table, column, statement)`. `compare` takes a column of that list out of the differences, and `restore` runs its
   `ALTER TABLE .. ADD COLUMN`. The first change of this kind writes that list.
3. `restore` runs on each open, so it adds only what `compare` found missing. That is the guard.

**A new table or index.** Add it to the script. For a table, `compare` answers `Other` today, so it goes into `added`
too. A missing index is made again without more, unless it stands in `made_once`.

**Other rows.** Write the change as a function beside `upkeep::repair`. When it may run once only, put its key in
`changes_made`, write the key in the same transaction, and let `compare` tell a file without the key from a broken one.

**A column that goes away, or gets another type.** An older version can no longer open the file. Do not do it. Leave the
column, and stop writing it. When it has to be, make the new table, copy, drop, rename, make the indexes again, and
end on `Needs owner:` first.

## Rules

- **Safe to run twice.** Look before you change. Never depend on an error to tell you.
- **One transaction.** `write_transaction` of `transaction.rs`, never `BEGIN` by hand.
- **Times come from `Stamps`,** as UTC ISO 8601 text (`.claude/rules/utc-timestamps.md`). Never `CURRENT_TIMESTAMP`.
- **Defaults fit the type.** `Option` is `DEFAULT NULL`, a text `DEFAULT ''`, a number or a bool `DEFAULT 0`.
- **A row that cannot be read is skipped,** not a reason to refuse the board.
- The user's databases are never opened to try something out. Make one in a folder of the test.

## The rest of the change

1. The field in `crates/shared/types/src/`, with the JSON name the messages use.
2. The repository in `crates/main/db/repositories/src/`: the columns it reads, the row it builds, `INSERT` and `UPDATE`.
3. A column of the board that a team shares also goes to `kangentic.json` and the tools
   (`.claude/rules/rust-board-fields.md`).
4. The counts in `every_statement_of_a_script_is_read` of `schema.rs`.

## Check

- A test opens a file from before the change, and finds the rows whole and the column there. It opens it again, and nothing is
  written.
- A test that a file from before still opens in the version before, when that is promised.
- `cargo test -p kangentic-database -p kangentic-db-repositories`
- The `migration-safety` agent reads the change. Mend what it finds.
- `docs/database/migrations.md` and the page of the table, through `/sync-docs`.
