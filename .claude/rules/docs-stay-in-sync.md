---
paths:
  - "crates/**"
---
# Rule: the docs change with the code

`docs/` describes the Rust app. Each page names the files it documents in its `sources:`. A change of the code can make
a page wrong that nobody has open, and a list in a page can miss the item you add.

## The rule

- **What a page tells changes in the commit that changes the code:** a behavior, a default, an order, a setting, a message, a
  tool, a column, a command, a path, a number. `node scripts/docs-bundle.mjs sources <changed file>...` names the pages.
- **A new feature, setting or tool gets its place in a page,** and its file is added to that page's `sources:`.
- **A change that keeps all this owes the docs nothing,** such as most work on speed and tests.
- **The docs are done before the first push of a pull request.** Then one run of the checks sees the code and its pages, and nobody
  has to push once more. `/sync-docs` has the steps, and the lists a page has to hold completely are in its `references/anchors.md`.
- **A wrong sentence is mended where it is noticed,** in the change at hand. It is never only named in a report.

## Enforcement (self-maintaining)

- **Script:** `node scripts/port-docs.mjs`, a step of `node scripts/port-check.mjs`, fails on a page that names a file, setting,
  message, tool, table or command that is not there. It cannot tell whether a sentence is true.
- **Test:** `tests/unit/okf-docs-conformance.test.ts` fails on a `sources:` path that is gone, and on an index whose line no longer
  matches its page.
- **Agent:** `doc-auditor` compares the lists in the code with those in the docs. `/sync-docs` starts it.
- **Gap:** a sentence that became wrong is found only by reading the page beside the change. So the last look before the first push
  reads every page that the changed files name.

## Scope

`docs/` and the Documentation part of `README.md`. The code of 0.74.0 in `src/` is frozen, so nothing changes there.
