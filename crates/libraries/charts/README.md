# kangentic-charts

It stands in for Recharts 3.11, and for the smooth line of d3-shape. It has the part of them that the app's charts use:
bars that stack, a line with the area under it, and a ring. It knows nothing of the app.

- `layout` says where bars, lines, rings, marks and labels stand, `ticks` which marks an axis has, and `shapes` gives
  the outlines.
- `number` rounds and writes numbers as the outlines need them.
- `motion` moves a chart from one set of values to the next.
- `pointing` and `stage` hear the pointer, a finger and the keyboard, and place the tooltip. `stage` also draws the
  layers, the grid, the axes and their labels.

What the caller hands in:

- Its own data, through the traits `Valued`, `Stack` and `Slice` of `layout`.
- What the tooltip says of a bucket, and the function that draws it (`Tips`).
- Every color, and how a value is written (`Format`).
- The bars, lines and sectors themselves, drawn from the layout.

The margins, the room of the axes and the gaps between labels are the ones the app gives to Recharts. They stand in
`layout`.

The whole charts are in `crates/renderer/components/stats/src/charts/`, and so is the example page: `charts` of the
example `pages` of `kangentic-ui-stats`. Its tests compare every chart with what a browser drew of the original.
