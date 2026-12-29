---
name: sync-docs
description: Review and update docs/ after a change, for the Rust app and the behavior it shares with 0.74.0
allowed-tools: Read, Edit, Write, Glob, Grep, Bash(git:*), Bash(node scripts/docs-bundle.mjs:*), Bash(npx vitest run:*), Agent
---

# Sync docs

How a changed file finds its docs, how the docs are written, and the steps that keep them true. Doc paths below are
relative to `docs/`.

## What the docs describe in this repo

`docs/` describes the Rust app, and `sources:` name its files under `crates/`. So:

- **A change of what a page tells changes the page,** in the same commit as the code.
- **A change that keeps all a page tells owes it nothing.** Most work on speed and tests is of that kind.
- **A page and the code differ, and nobody changed that on purpose:** find out which one is right before you change either.
  As long as the app has to do what 0.74.0 does, the frozen code in `src/` decides.
- **A paragraph that says "0.74.0"** tells about the Electron app and names files under `src/`. It stays as it is.
- Building, previews and tests of the Rust app are in `contributing/rust-app.md`.

Nothing here tells the website that a doc changed.

## From a file to its docs

`docs/` is one Open Knowledge Format bundle. Each concept names the code it documents in `sources:`, a file or a
folder that ends in `/`:

```
node scripts/docs-bundle.mjs sources <changed file>...
```

It prints the concepts of each file. For a file under `crates/` it adds the originals it ports, each with its
concepts. They come from the crate's `[package.metadata.port]`, and from the file's own `//!` lines when those name
one, so a module that names its original gets a short answer.

A concept with brackets lists the file only for those parts, as in
`docs/settings/app-config.md [AppConfig, DEFAULT_CONFIG]`. Check first the ones that name what you changed. A title can
miss a name the concept documents, so grep every other bracketed concept for what your change renamed before you skip
it. When no concept lists a file that does something a page should tell, decide which one documents it and add it to that
`sources:`.

A page can be wrong about a change without naming the file. When you change an order, a default, a fallback or where a value
comes from, grep `docs/` for the names in it.

Two things are found by judgment. What a user sees is in the `user-guide/` concept for the feature, found from
`user-guide/index.md`. `README.md` and the large features are in `user-guide/overview.md`.

## How a concept is written

`tests/unit/okf-docs-conformance.test.ts` checks the shape. The reasons are in `research/okf-knowledge-format.md`.

- Every markdown file but `index.md` and `log.md` is a concept with frontmatter: `type` (one of `CONCEPT_TYPES` in
  `scripts/docs-bundle.mjs`), `title`, a one-line `description`, `tags` and `sources:`.
- An agent picks a concept by its `description`. Name what only this one holds. No two may share one.
- `sources:` stay narrow. A folder is right only when every file in it is documented there. For a shared file, name the
  parts in `title`, so a change to other parts skips the concept.
- Each folder has an `index.md` with `* [Title](file.md) - description`, the exact description, and a link to each
  subfolder's index. Only `docs/index.md` has frontmatter.
- The H1 is the `title`. A heading can be searched for (`## kangentic_move_task`, not `## Usage`).
- `log.md` holds dated changes to the layout, newest first.
- Never name a doc like an agent's instruction file (`claude.md`, `agents.md`, `gemini.md`, `warp.md`). On Windows and
  macOS the agent loads it as one.
- Links between concepts are relative. Tables for columns, keys and constants.

Add a concept for a new part of the app, or when one passes about 40 KB and its headings are two topics. Remove one
when its part is gone or its text moved. Both ways, update the folder's `index.md` and every link to it.

## Anchors

An anchor is a list in the code that a doc has to hold completely, such as the columns of a table. The tables, their
place in Rust and the reason for each are in [references/anchors.md](references/anchors.md). How to read each kind is
in [references/verification-procedures.md](references/verification-procedures.md).

A list that changed in the code changes in the doc. As long as the app has to do what 0.74.0 does, a Rust list that differs from
the original for no known reason is a bug as well. Name it in your report.

Lists catch most of what goes stale. The rest is text: what an algorithm does, a default and why, a flag, the order
shells are tried in. That needs reading.

## Steps

### 1. What changed

- The base is the local `main`: `git diff --name-only main...HEAD`. On `main` itself that
  is empty: name the commit from before the change in place of `main`.
- Leave out `docs/`, `.claude/` and `tests/`.
- Map the rest with `docs-bundle.mjs sources`.
- A change to how the app is built, previewed or tested maps to `contributing/rust-app.md`.
- Nothing left: say "No source changes that docs describe" and stop.

### 2. Lists

When a file of `references/anchors.md` changed, in either column, give the changed files to one `doc-auditor` agent. It
answers with what is missing and what is extra. Check each against the code before you believe it.

### 3. Text

Read each concept from step 1 beside its sources and beside the change. Sort what you find by the first section.

### 4. Change the docs

Only `docs/` and the Documentation part of `README.md`. Never code, a test or a setting. When a concept holds
something else than before, change its `description`, its line in `index.md` and its `sources:` too.

### 5. Check

```
npx vitest run tests/unit/okf-docs-conformance.test.ts tests/unit/docs-path-citations.test.ts tests/unit/docs-links.test.ts tests/unit/writing-style-characters.test.ts
```

Then `node scripts/port-docs.mjs`, which names what a page speaks of and is not there.

### 6. Report

Which lists were checked and what they lacked, which concepts changed and why, each place where the port differs from
its doc, and what needs a person. "No changes needed" when all of it is true.
