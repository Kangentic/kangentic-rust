# kangentic-charts

It stands in for Recharts 3.11, and for the smooth line of d3-shape. It has the part of them that the app's charts use:
bars that stack, a line with the area under it, and a ring. It knows nothing of the app.

- `layout` says where bars, lines, rings, marks and labels stand, `ticks` which marks an axis has, and `shapes` gives
  the outlines.
- `number` rounds and writes numbers as the outlines need them.
- `motion` moves a chart from one set of values to the next.
- `pointing` says what the pointer, a finger or the keyboard is on, and `tips` how large its tooltip is and where it
  stands.
- `stage` hears them in the page. It also draws the layers, the grid, the axes and their labels.

What the caller hands in:

- Its own data, through the traits `Valued`, `Stack` and `Slice` of `layout`.
- What the tooltip says of a bucket, and the function that draws it (`Tips`).
- Every color, and how a value is written (`Format`).
- The bars, lines and sectors themselves, drawn from the layout.

The margins, the room of the axes and the gaps between labels are the ones the app gives to Recharts. They stand in
`layout`.

The app's whole charts are in `crates/renderer/components/stats/src/charts/`.

## Tests

- `examples/original` is a page of Recharts, and `examples/pages` the same one of this part. Both draw
  `examples/cases.json`. `tests/page` plays with both in a browser.
- `tests/drawn.rs` and `tests/pointed.rs` draw the same charts with no browser, beside what the page of Recharts
  showed.
- `tests/recorded.rs` and `tests/layouts.rs` compare the plain functions with `fixtures/record.ts`. With
  `PORT_SAMPLES=3000` it makes a long random run. Record again without it afterwards.
- `tests/any.rs` hands in values no chart should get. `PROPTEST_CASES=100000` makes it a long run.

## Not as in Recharts

- It has only what the app draws: no lone bars, no legend, no brush, no zoom.
- Numbers in an outline never have an exponent. JavaScript writes one below 0.000001. The picture is the same.
- A mark of a fixed axis can differ in its last bit for a range of more than 13 digits.
