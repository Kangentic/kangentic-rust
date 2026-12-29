# kangentic-virtual-list

Long lists that draw only the rows in view. It stands in for TanStack Virtual (`@tanstack/virtual-core` 3.22.2, MIT) as
the app uses it: one column of rows in an element that scrolls. It has no dependency and never touches the page.

- `virtual_list` is the conversation's: rows with a key and an estimate, space above and below them, a reader who keeps the
  place when history comes in above (`anchorTo: 'end'`), a way to the end, and writes that wait while WebKit scrolls.
- `rows_while_scrolling` keeps more of its rows in the page during a scroll, so that fewer drawings are needed. TanStack
  has nothing like it.
- `measured_rows` is for a table, a dialog and the monitor: rows known by their place or a key, an estimate, and a scroll
  that follows when a row above the view turns out higher.

The caller hands in the rows (`ListRows`, or `Rows` with how many are drawn beyond the view) and the element that scrolls
(`ScrollPage`, `Scroller`). It tells of scrolls, sizes and rows that came into the page, and draws when the list says so.

`tests/recorded.rs` and `tests/measured_rows.rs` play the recordings of `fixtures/record.ts` and `fixtures/measured-rows.ts`, where
TanStack answers. `PORT_SAMPLES=10000` before the recorder makes the random part long. Record again without it afterwards. There is no
example page of its own. The page `conversation` of `kangentic-ui-conversation` shows the list at work.
