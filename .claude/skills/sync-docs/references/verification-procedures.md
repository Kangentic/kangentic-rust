# How to compare a list with its doc

For the `doc-auditor` agent. The files and the docs of each anchor are in [anchors.md](anchors.md).

## In general

1. Read the source file and take out every item, with its line.
2. Read the target doc and find the table or list that holds these items.
3. Report what is in the source and not in the doc (missing), and what is in the doc and not in the source (extra).
4. Where `src/` still has the original, compare the Rust list with it too. A difference there is a finding of its own.

**Several docs.** One is marked as canonical and holds the whole list. The others link to it. Where the anchor says that
another doc holds the same values too, both have to be complete.

**A folder as the target** (`architecture/ipc/`, `integrations/mcp-server/`). Glob its `*.md`, leave out `index.md`, and read each concept that
the anchor names, or whose `sources:` names the file. What is specific to an agent is in that agent's own concept. The
YAML at the top of a concept is never part of the list.

## An enum

1. Find `enum <Name>` in the file.
2. Take the text of each variant, and not its Rust name. In `crates/shared/types` it stands beside the variant.
3. Compare with the doc.

## A struct or the settings

1. Find `struct <Name>`. A field's name in a file or message is the Rust name, unless a `serde` attribute gives another, such as
   `#[serde(rename_all = "camelCase")]` above the struct.
2. For `AppConfig` go into each nested struct and write its fields as a path, such as `terminal.fontSize`.
3. Take the default of each from the `Default` in the same file.
4. Compare the paths and the defaults with the tables of `docs/settings/app-config.md`. For `BoardConfig` and `BoardColumnConfig` it is
   `docs/settings/board-config.md`.

## Messages

1. Read `channels!` in `crates/shared/types/src/ipc.rs`. A comment such as `// Projects` begins a group. The `artifacts:` channels are a group
   without a comment, inside `// Tasks`. All other channels up to the next comment belong to Tasks.
2. Count the texts of each group.
3. Find the group in one of the three concepts of `docs/architecture/ipc/`.
4. Compare the texts, and the count in the group's heading.

## The database

**Tables.** `project.sql` and `global.sql` hold each table as it is now. Take the columns of each `CREATE TABLE` with type and
constraints, and compare them with the table's section in `docs/database/`.

**First rows.** `upkeep.rs` puts in the default columns (name, role, position, `is_archived`). No action, transition or automation is among them. Compare with
Default Seed Data in `docs/database/storage-model.md`.

**Repairs.** Compare what each open does to a file with `docs/database/migrations.md`: `upkeep.rs` repairs rows, and `schema.rs` makes indexes and triggers
again and drops old ones.

## Settings

**Tabs.** Take the label, `category` and `tier` of each tab in `settings_tabs.rs`, in order. Compare with `docs/user-guide/settings.md` and
`docs/settings/settings-panel.md`, the split between a project's tabs and the others included.

**Registered settings.** Take the key, label and tab of each entry in `settings_registry.rs`, and compare the keys with `docs/settings/app-config.md`.

## Template variables

**Shortcuts.** Take the names from `template_vars.rs` and compare them with Shortcuts in `docs/settings/board-config.md`. No other doc lists them.

**Tasks.** Take the names from `crates/shared/domain/src/templates/vars.rs`. Compare them with Template Variables in
`docs/architecture/automations/transition-engine.md` and with the line "Template variables available" in `docs/architecture/system-overview.md`. Read the text beside each
name too: `{{baseBranch}}` falls back to the project's default and is not empty.
