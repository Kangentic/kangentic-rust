---
paths:
  - "crates/app/tauri*.conf.json"
  - "crates/main/agent/adapters/**"
  - "crates/main/agent/commands/**"
  - "crates/main/agent/mcp-http/**"
  - "crates/main/automations/**"
  - "crates/main/boards/**"
  - "crates/main/pr/**"
  - "crates/renderer/components/settings/panel/src/settings/mcp_tool_manifest.rs"
  - "crates/shared/content/src/automations/**"
---
# Rule: what a new board service, automation, tool or model brings with it

Each of these is a list with one entry for each kind, and most code only walks through the list. An entry that brings only half of what it
needs works on the day it is written. The rest is missed weeks later by a user: a sign-in that ran out, a tool that Settings does not show, a package that does not install.

## The rule

**A board service** (`crates/main/boards/adapters/`).

- Its row in the table of `docs/integrations/boards.md` says how one signs in.
- A sign-in in the browser stands beside a pasted key or token, never in its place. Its id is one constant. No secret is in the app.
- **A sign-in that can run out answers `keep_sign_in_alive`.** The daily pass (`crates/main/boards/registry/src/sign_in_keep_alive.rs`) skips an adapter
  without it and says nothing, and the user is signed out after some weeks. Only a token that never ends needs none.
- A new sign-in in the browser gets a check in `scripts/check-integrations.mjs`, which asks each service whether it still knows our ids. The script reads them from
  the Electron code below `src/main/boards/`, so an id that was changed in `crates/` alone is not asked about.

**A service's own words stay with it.** What asks a service about issues and pull requests, or reads its answers, belongs in `crates/main/pr` and `crates/main/boards`. What reads
a link to an issue is `crates/shared/domain/src/issue_links.rs`. A connector turns the words of its service into our types, and what differs is asked of the connector.

**An automation** (`crates/main/automations`).

- Its fields, its time limit, its number of tries and how its text is escaped are its entry in `crates/shared/content/src/automations/manifest.rs`. The runner
  (`runner.rs`) puts the values in, escapes them, ends a run that takes too long and tries again. An adapter that puts a value into a command by itself skips the escaping.
- A failure says whether another try can help, through the kind of `AutomationError`.
- What differs between types comes from the manifest. Each place that asks for a type by name is one that the next type has to be added to by hand.

**A tool for agents** (`crates/main/agent/mcp-http`).

- It is in `mcp_tool_manifest.rs` of the settings panel too, or nobody sees it in Settings and the docs check does not know it.
- It has a heading in `docs/integrations/mcp-server/`. `rust-board-fields.md` says what an answer with a path has to say.

**An agent's own program decides.** Its models, its permission questions and its commands are asked of it. A list of models written down here is wrong as soon as
the program is updated, and offers what is no longer there.

**A package for Linux** (`crates/app/tauri.linux.conf.json`). What the rpm needs is written as the name of a library file, such as `libgtk-3.so.0()(64bit)`. A name of a package
is another one on Fedora and on openSUSE, and the install fails there. The same goes for a new library that the program is linked with.

## Enforcement (self-maintaining)

- **Test:** `has_the_same_manifest` compares the automations with the original's, and the recordings of `crates/main/agent/mcp-http` the tools and their descriptions.
- **Test:** `crates/app/tests/rules.rs` fails on an agent's name outside its crate. It does not look for the name of a service.
- **Script:** `cargo tools docs` fails on a tool of the manifest without a heading.
- **Gap:** nothing compares the registered tools with the manifest, and nothing sees a service without `keep_sign_in_alive`, a branch on a type or a service, or a name of a package in the
  rpm. `/code-review` reads for these.

## Scope

The adapters of board services, pull requests, automations and agents, the tools for agents, and the settings of the Linux packages. The original's rules have the history: `board-adapter-coverage.md`,
`automation-adapters.md`, `mcp-tool-list-parity.md`, `cli-features-over-custom-layers.md`, `agent-adapters-boundary.md` and `linux-package-dependencies.md`.
