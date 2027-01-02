# kangentic-diff-editor

A read-only diff editor, side by side or in one column. It stands in for `monaco-editor` 0.58, and parts of it are ported from
there (`LICENSE-monaco.txt`).

- `compare` finds the lines and words that differ, `tokens` colors code, `ranges` and `view` say what stands where, and
  `page` draws it and hears the user.
- **The caller hands in** both texts, the language and an `Options`, and hears of an `Event`.
- **The recordings** in `fixtures/` hold what monaco answers. Play them with
  `node scripts/port-record.mjs crates/libraries/diff-editor/fixtures/record.ts`. `examples/colors.rs` and `examples/history.rs` compare
  it with monaco on files and changes of a real repo.
- **Tests in a page** are in `tests/page/`. They play with a real mouse and real keys on `examples/page.rs` and on monaco in
  `examples/original`, which put the same functions on `window.stage`. `tests/page/helpers.ts` has what they share.
  `node scripts/port-page-tests.mjs --record diff-editor` keeps what monaco answers, and without `--record` ours is compared.

## Where it differs from monaco

Left out on purpose are the list of all commands, the color picker, and what needs a language worker, such as the paler color of a name
that nothing uses. Some keys do nothing here: `F7` and `Shift+F7` (the view for screen readers, or the next marked word when the caret
stands on one), `F8` (the next error), `Shift+Alt+Right` and `Left` (selecting by syntax), and all that begin with `Ctrl+K`. In the window
of a task the app takes `F7` itself, for the next change. Kangentic 0.74.0 did not take it in the changes window that a card's menu opens,
nor beside a Command Terminal, so there monaco got it. The differences below are smaller, and the tests leave out only what is named here.

- **Hatched rows beside long lines.** Monaco says how wide they are when it first draws them. When the comparison is done before
  it knows its longest line, as from the second diff on, they end where the view ends, and scrolling right shows a gap. Which
  comes first is chance, so ours are always as wide as the longest line.
- **The marks in the ruler after other texts were put in.** Monaco can draw them before the lines of both texts are aligned, and
  leaves them there until something else changes. Ours are drawn after that.
- **What is told.** Monaco says that it scrolled also when only a size changed, and says so for each step on the way. When two
  pairs of texts are put in at once, it says twice that they are compared, and ours says it once. The app does the same for all of
  these.
- **A diff that goes away while its sash is dragged.** Frames in the page take the mouse again at once, in monaco when the button
  is let go.
- **Two diffs at once.** Monaco has one place for the word that was marked last, and all its editors share it. Ours has one for
  each diff, so a click in one never marks a word in another.
- **Colors after another theme.** In one view monaco leaves deleted lines in the old colors, a few in a short text and more in one of
  thousands of lines. It also leaves the cursor in the ruler in its old color until one moves. Ours all change at once.
- **A word that was clicked, in the next texts.** Monaco goes on to mark the word that now stands where that one was, also when the
  focus is elsewhere. Ours marks none until one of the texts has the focus again.
- **A hidden line of the original text that a cursor goes to.** Monaco can leave it hidden, or show many more lines than needed. Ours
  shows the lines up to it from the closer end, as it does in the changed text.
- **Lines that stay at the top.** In monaco a block that goes to the end of the text never does. Ours does.
- **What is beside lines removed at the very top.** Monaco says that they stand below line 1. `Spot::ZoneMargin` says 0.
- **A color such as `rgba(255, 0, 0, 1.0)`.** Monaco knows a full alpha with a point only in `hsla`. Ours has its square in both.
- **A link after one that left a bracket open.** In monaco it goes on over blanks to the end of the line. Ours ends at the blank.

This looks like a difference and is none.

- **Boxes around characters like U+00A0.** The app sets no `unicodeHighlight`, so monaco draws them. But the app makes its viewer
  in a box with no width. With "inline when narrow" on, monaco then starts in one view, turns them off for the text on the left,
  and never on again. Ours starts the same way whatever its width is. With that option off, both texts have them.
