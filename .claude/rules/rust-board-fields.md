---
paths:
  - "crates/main/config/src/config/board.rs"
  - "crates/main/config/src/config/board/**"
  - "crates/main/db/repositories/src/swimlanes*"
  - "crates/shared/types/src/swimlanes.rs"
  - "crates/main/agent/commands/**"
  - "crates/main/agent/mcp-http/**"
---
# Rule: a column's fields, and what a tool says about a place

A new setting of a column works at once on the computer it was written on. It does nothing for a team until it is in
`kangentic.json`, and nothing for an agent until a tool has it. The Electron app shipped both gaps
(`board-config-parity.md`, `mcp-column-field-parity.md`). A tool has a second trap: an agent on another computer cannot use a path of
this one (`mcp-tool-host-values.md`).

## The rule

**Each field of `Swimlane` is shared or says why not.**

- Shared: `BoardLanes::column` in `crates/main/config/src/config/board/columns.rs` writes it, without its default.
  `column_field_default` has that default, `read_column_field` reads it back, and `ROLE_PINNED_FIELDS` names it when To Do and Done have a
  fixed value. `apply.rs` writes it to a new column and to a known one.
- Kept on this computer: a state, an order or a time. It stands in the test's list with the reason.

**Each field of `Swimlane` is a parameter of both column tools, or says why not.** The tools are declared in
`crates/main/agent/mcp-http` and done in `crates/main/agent/commands/src/columns.rs`. The answer of a tool shows the field too.
The names are camelCase. A value that is not one of a list is refused with the list, and never becomes the default.

**A path, a process id and a port belong to a computer.**

- An answer has the value for where the agent works. `AgentPaths` turns a path of this computer into the host's.
- What belongs to this computer all the same says so with `location: "local"`. Each answer with such a value has a
  `location`.
- A path that an agent hands in is one of the computer it works on. For a project on a host, read it there and never
  here.

## Enforcement (self-maintaining)

- **Test:** `crates/app/tests/rules.rs` fails on a field of `Swimlane` that is neither shared nor listed, and on one that is
  neither a parameter nor listed.
- **Test:** the recordings of `config` and `agent-commands` compare the file and the answers with the original's.
- **Agent:** `migration-safety` compares schema, type, file and tools.
- **Gap:** no test sees a new answer that has a path and no `location`.

## Scope

The columns of a board, its file, and the answers of the `kangentic_*` tools.
