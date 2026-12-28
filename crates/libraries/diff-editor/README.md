# kangentic-diff-editor

A read-only diff editor, side by side or in one column. It stands in for `monaco-editor` 0.58, and parts of it are ported from
there (`LICENSE-monaco.txt`).

- `compare` finds the lines and words that differ, `tokens` colors code, `ranges` and `view` say what stands where, and
  `page` draws it and hears the user.
- **The caller hands in** both texts, the language and an `Options`, and hears of an `Event`.
- **The recordings** in `fixtures/` hold what monaco answers. Play them with
  `node scripts/port-record.mjs crates/libraries/diff-editor/fixtures/record.ts`. `examples/colors.rs` and `examples/history.rs` compare
  it with monaco on files and changes of a real repo.
- **Example page:** `examples/page.rs` hands it to a page's own script, beside monaco in `examples/original`. Its head says
  how to build it.
