---
type: Design
title: Activity marks
description: Why the fifteen activity glyphs live upstream in @kangentic/branding, how a question, an approval, a finished turn and a stopped card each get their own mark, why motion must be composited, the cascade and swallowed-click incidents, why the OS reduced-motion preference never stops motion, mark sizing, color, and what stays lucide.
tags: [activity-marks, branding, motion, design]
sources:
  - resource: crates/renderer/components/common/src/marks/activity_mark.rs
  - resource: crates/renderer/components/common/src/marks/data.rs
    title: The shapes, generated from @kangentic/branding
  - resource: crates/renderer/components/board/src/activity/agent_wait.rs
  - resource: crates/renderer/components/board/src/activity/use_activity_reason_tip.rs
  - resource: crates/renderer/components/terminal/panes/src/terminal_panel.rs
  - resource: crates/renderer/components/common/src/badges/icon_slot.rs
  - resource: crates/renderer/components/board/src/activity/activity_cell_content.rs
  - resource: crates/renderer/components/workflows/src/progress/workflow_progress_pill.rs
  - resource: crates/renderer/components/artifacts/src/artifacts/view/agent/artifact_agent_drawer.rs
  - resource: crates/renderer/components/artifacts/src/artifacts/view/designer_sign.rs
  - resource: crates/renderer/artifact-page/src/viewer/designer.rs
  - resource: crates/renderer/components/browser/src/page_cover.rs
  - resource: crates/shared/content/src/artifacts/designer_sign.rs
  - resource: crates/renderer/utils/text/src/look/icon_registry.rs
  - resource: crates/app/src/window/pages.rs
    title: What the app starts its browser with on Windows
  - resource: crates/main/browser/chromium/src/helper.rs
  - resource: crates/app/src/screen/desktop/page_motion.rs
    title: Motion on macOS
---
# Activity marks

The fifteen glyphs that express agent, terminal and workflow activity. This document records why they look
and move the way they do, and the measurements behind each choice. The prescriptive version,
which is what you need when editing a mark consumer, is
[`.claude/rules/activity-marks.md`](../../../.claude/rules/activity-marks.md).

## Why they live upstream

The marks are owned in `@kangentic/branding` (`assets/activity/`), not hand-authored in this
repo, so desktop, web, and mobile cannot drift from each other. Their shapes are in
`crates/renderer/components/common/src/marks/data.rs`, which `fixtures/marks.mjs` of that crate writes from branding 2.19.0.
Their motion is `crates/renderer/kit/styles/activity.css`, an unchanged copy of the package's file: a test
(`crates/renderer/kit/tests/styles.rs`) fails when either one changes.
`ActivityMark` (`crates/renderer/components/common/src/marks/activity_mark.rs`) is the only component that draws them. It puts the shapes into a `<g>`
inside an `<svg>` of its own.

That `<svg>` is the root, with no element around it, because it is
what a caller's Tooltip wraps: `TaskCard` shows the activity reason that way, so the root
takes the tip's handlers itself. It used to carry a native `<title>` child for the same job.

## Four waits, four marks

An agent waiting on the user used to wear one amber envelope whether it finished its turn, asked
a question or wanted a tool approved. Since branding 2.12.0 the shape says which (GitHub #452), and
since 2.13.0 a card the board has stopped has a mark of its own:

| The agent | Mark | Tooltip |
|-----------|------|---------|
| Finished its turn | `agent-idle`, the envelope | "Idle for 3m" |
| Finished, and the board will not move the card until a person acts | `agent-stopped`, a pennant | None |
| Not running, on a task its running workflow stalled on | `agent-stopped` | None |
| Asked a question | `agent-question`, a speech bubble | "Asking you a question for 2m" |
| Wants a tool or a plan approved | `agent-approval`, a quartered shield | "Waiting for your approval for 1m" |
| Waits, kind not reported | `agent-question` | "Waiting on you for 2m" |

The envelope alone cannot say a card has stopped, because it looks the same on a card a row moves
seconds later and on one nothing will move. Tasks 984 and 985 sat in Code Review that way, and their
stop read as an automation that did not fire. `agent-stopped` shows only when we know: a pass off a
workflow asks after its rows have run and none moved the card or messaged the agent
(`crates/main/automations/src/turn_end/column_stop.rs`), a workflow task shows it when it waits on its owner or
stalled, and `crates/main/automations/src/runner/stopped_mark.rs` reads the answer from the run log, so it survives a
restart. The core sets `stopped` on the idle reason, and the phone's wire reason carries it (protocol 0.28.0,
see [data feeds](../../integrations/mobile-bridge/data-feeds.md)). The mark
has no tooltip, because a person opens the task to read why, and its accessible name is "Stopped".

A stall outlives the agent it happened to, so a stalled task's card keeps the pennant while its
session is paused or ended, and wears it when no session ever started (`is_stall_flagged` in
`crates/renderer/components/board/src/activity/agent_wait.rs`, fed by the workflow's own `stall_reason`). It replaced a warning
triangle on the card's strip and in the open workflow's header, which said the same thing twice
(#1432). A running session keeps the mark its own reason gives it, so a stalled task whose agent
works shows the ring and its card and its session tab agree. The cost: an agent that hung and
ignored the interrupt can still read as working, and then only the rail's amber Workflows icon and
the stall notice say it stalled.

All four stay amber. The kind comes from the engine's permission reason (`wait_kind`, see
[the activity engine](../activity/activity-engine.md)), and one function picks the mark for every
place that draws an agent's: `agent_activity_mark` in the same `agent_wait.rs`, read by
`TaskCard`, the Workflows inspector and agent pane, `monitor_activity_mark` (the Agent Monitor's
cards and list), and the bottom panel's session tab, which asks it through `title_row_mark` over the
card's own display state, so a tab draws exactly what its card draws. The state decides a wait is open and the reason only what it is for, because the
reason can lag the state. A wait of unknown kind takes
the bubble, the general "waiting on your answer", as its notification falls back to "Agent needs
your input".

The sidebar's count and the Monitor's Idle tile do not split. They keep one envelope count for all
four waits; opening the project shows which is which on the cards. A Command Terminal keeps its
terminal chip, since the terminal family has no wait marks.

The shield's ink is 18 wide by 20 tall, a unit taller than its siblings on purpose: its pointed
base is a silhouette no other mark has at the sidebar's 12px. It renders at the same `size` as every
other indicator. On a card the swap is a mark flip inside one `ActivityMark`, so it needs no
`IconSlot`; a reason's tooltip leads with the same mark at 12px, where the lucide `Lock` used to be.

## The paused mark

Branding 2.18.0 added `agent-paused` (#1366): the r=9 agent ring closed, with two still bars inside.
It is static and gray, since a paused agent is at rest and waits on nobody. A card's Paused footer
and the project sidebar's paused count draw it at 16px. In the sidebar row it comes last, after
every live indicator. The footer first drew it at 12, the size of the lucide glyph it replaced, and
in use the bars were hard to make out. At 16 it sits on the footer's 16px text line without growing
the bar. The sidebar counts a card whose latest session is suspended with no `start_blocked_reason`,
the same rule the footer follows, so the two never disagree.

Branding 2.19.0 redrew the bars for 16px: 3 units wide and 9 tall, at x 7.5 and 13.5. At 16 one
pixel is 1.5 units, so those edges land on whole pixels and each bar draws as two fully inked
columns. The 2.18.0 bars (2 wide at x 8 and 14) fell between pixels and drew as two columns at
two-thirds strength, faint in the muted gray. The new bars are soft at 125% and 150% display
scaling, where their edges land half a pixel off.

The Agent Monitor draws it too, for a paused or queued session: the Paused summary tile, a card's
state glyph (in `MonitorCard`'s `IconSlot`) and the table's Activity cell (`ActivityCellContent`), each at the size of the
marks beside it. The workflow Paused chip and the waiting bar still draw lucide's `CIRCLE_PAUSE`,
because a paused workflow is not a paused agent. The Pause and Resume controls stay lucide too.

## Motion has to be composited

A browser engine moves only `transform` and `opacity` without the page's help. Any other animation stops producing
frames for exactly as long as the page is busy. Measured on a real session of the Electron app:
194 stalls in 3.6 hours, worst 703ms, and the indicators visibly hitched.

Which primitive a mark gets is decided by its geometry, not by taste. To travel a dash along a
perimeter, a transform must map the shape onto itself while advancing arc length, which is the
shape's symmetry group.

- A circle's symmetry group is continuous, so the three round working marks rotate
  (`.kng-spin`). This is the same image the old march produced: `pathLength` 100 makes a dash
  shift of d exactly a rotation of d percent of 360 degrees.
- A rounded square's is discrete (four 90-degree rotations, nothing between), so
  `terminal-working` cannot travel a dash at all. Its working state is a solid outline with a
  blinking prompt (`.kng-blink`, an `opacity`), and its rest strategy is `static` rather than
  `drop-dash`, since there is no dash left to drop.

`.kng-march` still ships but no mark uses it. The travelling dash ran until 2026-08-07; a
rounded rect cannot carry a composited one, so the working chip was redesigned rather than left
stalling.

All primitives share a 1400ms period, which is what keeps a rotating agent ring in lockstep with
a blinking chip in the same sidebar row. `ActivityMark` ties each animation to the page's own timeline, so a mark is in
step whenever it came.

### A mark out of view rests

Beside 80 agents most marks are outside the picture, or cut off by the strip or the column they are in. A single
one that turns there makes the browser sort all layers of the page again for every frame. So a mark watches whether it is in
view, carries `data-out-of-view` while it is not, and starts to move again when it comes back, in step.
`content-visibility: auto` is not enough for that, because the browser counts a wide margin around the window as in view.
0.74.0 moved every mark.

### Which element blinks

Settled at the 16px sidebar size, not at review size. 2.8.0 blinked the 4-unit prompt bar alone,
which draws 2.7px there against the 15.6px of perimeter the march had put in motion, and read as
no motion at all. The whole prompt is 7.9px, so the whole prompt blinks. Blinking the outline
too moves more ink but fades the tone that carries working against resting, so the outline stays
solid.

### The cascade incident

The marks' styles are imported beside Tailwind's (`crates/renderer/kit/styles/app.css`), so `.kng-spin` is unlayered and
outranks every Tailwind utility, which compile into `@layer utilities`. An un-important override
loses the cascade outright and does nothing.

`MonitorSummaryCards`' zero-state Active tile is the only consumer that freezes motion, with `[animation:none]!`. Without
the `!` it did nothing at all from the day it adopted the shared marks until a rendered test caught it.

Two related traps: `ActivityMark`'s timeline anchor must select every motion class, because none
of the primitives is phase-invariant (the rotating arc is dashed, and a restarted blink can land
mid-off); and the packaged CSS must ship no animation fill mode, or a stopped blink rests at its
0.06 trough instead of visible.

## The OS preference never stops motion

The packaged `activity.css` sets `animation: none` on every motion class under
`prefers-reduced-motion: reduce`. On 2026-10-20 that froze every mark of the running 0.74.0 at once:
board cards, the sidebar project row, and the Command Terminal header. Its page reported
`reduce` while Windows had Animation effects on. The browser engine held a stale value for the whole process, and only a
relaunch cleared it.

The decision is that Kangentic's motion does not depend on the OS preference. The preference, real
or stale, does not stop it, and the only off switch is Settings > Performance > Animations
(`.no-motion` on `<html>`).

Each system needs its own way to hold that:

- **Windows and Linux.** Chromium starts with `--force-prefers-no-reduced-motion` (`SWITCHES` in
  `crates/main/browser/chromium/src/helper.rs`). The switch beats whatever value the engine holds. The test
  `motion_never_follows_the_system` keeps it there.
- **macOS.** In a package Chromium draws the window there too, with the same switch. Outside of one `WKWebView` does, which has
  neither a switch nor a setting. So the page answers its own question with no: it wraps `matchMedia` and changes the media rules of its style sheets (`crates/app/src/screen/desktop/page_motion.rs`).

It reaches further than Kangentic's own code. **Browser pane pages and agent browser lanes** report no preference
either: on Windows and Linux they run in the same browser, and the Chromium of macOS gets the same switch. The cost is that a user whose OS really asks for reduced
motion does not see it in their own dev server inside the pane. An agent or the page's developer tools can still
emulate it.

Kangentic's own readers are unchanged: `motion_reduced()`, the reduced-motion blocks in
`crates/renderer/kit/styles/original.css`, `OverseerMascot`, and the branding CSS still read the query, which
never matches. Pop-out windows get `.no-motion` too, since every one boots through
`use_pop_out_bootstrap`, which loads the config the class follows.

One consequence for `.no-motion`: it zeroes `animation-duration` for every element, but it does
not touch transitions. Every transition the reduced-motion styles stopped needs its own
`.no-motion` line, or the app has no way to stop it at all.

## The click the mark ate

The injected `<g>` is `pointer-events: none`, and that is load-bearing for any mark inside a
button. A `mark` change replaces what is in it, which destroys the node the cursor is over, and
Chromium then drops the click outright. This shipped as "the first Stop click never registers".
Measured: the injected ink covered 15% of the pause button, and the stop control's filled square
covers the exact centre.

Hits have to land on the root `<svg>`, which survives a `mark` change. So the
`pointer-events: none` never moves up to the root, which `TaskCard`'s Tooltip needs
hit-testable, and the `<g>` never gets a `key` of the mark.

That covers a mark FLIP only. An icon that changes element type between states (lucide at rest,
`ActivityMark` when active) unmounts the `<svg>` too, which no change inside `ActivityMark` can
reach. Those render every branch through `IconSlot` (`crates/renderer/components/common/src/badges/icon_slot.rs`), a fixed-size `<span>` (a minimum
width with `grow`) all branches share: the one span stays in place across the swap, so the node under the
pointer survives, and the span absorbs the pointer on the glyph's behalf.

Adopted by `StopButtonIcon`, `PauseButtonIcon`, the mark in the Designer's bar (`ArtifactAgentDrawer`), `MonitorCard`'s `StateGlyph`,
`ActivityCellContent` (the Activity cell of the Agent Monitor's table and a Workflows row), and the Command Terminal
control, whose glyph turns into a spinner while the panel waits to open. The
Workflows tab in `ViewToggle` was one until #1351 moved Workflows to the app rail, whose item is
always an `ActivityMark` (`workflow-idle` or `workflow-working`), a mark flip. `StateGlyph` is why the neutralization is scoped
to the glyph rather than put on the button, since its clickable is a whole card carrying other
interactive children. It also shows where a tip goes on a slotted mark: the card's `Tooltip` wraps
the `IconSlot`, which passes on the pointer, focus and `aria-description` attributes the Tooltip gives
it, because the mark inside takes no pointer and a tip around it would never open.
`TerminalPanel`'s session tab left the unwrapped list when it moved from a lucide spinner and a
dot to one `ActivityMark` in every state (#1135): it is a mark flip, like `TaskCard`.

A Workflows progress pill's working dot is not a mark, but it moves beside one, so it keeps the
marks' clock. `.kng-pill-breathe` (`crates/renderer/kit/styles/original.css`) fades the dot to 35% and back over 2800ms, twice
the shared 1400ms period, so it never beats against a working mark in the same row.
`WorkflowProgressPill` anchors each animation's `startTime` to 0 on the document timeline, as
`PrLink` does for its pulse, so every dot in the app breathes in phase and a project switch never
restarts it. `.no-motion` and `prefers-reduced-motion` stop it with the dot at full strength.

The sign of a Designer at work is no mark either: an edge around the canvas of the Artifacts view and dots in
the accent color (`.kng-designer-sign` in `crates/renderer/kit/styles/app.css`). One breath takes 5000ms, between full strength
and 65%, because the sign is on screen for minutes beside what the person reads.

Which page draws it depends on what is open. The overview is the app's page and has both. An open canvas is a window
of the system that lies over the app's page, so its own page draws both (`crates/renderer/artifact-page/src/viewer/designer.rs`).
The app asks that page for the edge (`setDesignerEdge`), and draws none of its own while it has one. In the web demo a canvas is an
element, so there the app draws the edge over it. A live page of a link is a window too, and the app puts nothing into it. Of the
edge only the line shows there, through holes along the page's sides (`has_edge` in `page_cover.rs`), and its glow does not. When
the turn ends these holes close at once, so there the line does not fade. The picture of the canvas that goes to an agent
with a message is taken without the edge.

The timelines of two pages begin at different moments. So each breath starts at a
whole number of breaths on the wall clock (`designer_breath_start`), and not at 0. It is set again when
Animations are turned on, since a breath that was not drawn has no start. The breath runs on for the 500ms of the fade out,
and a hidden window does not draw the sign at all.

## Geometry and sizing

The set's grid is a width keyline, not a square ink box: each mark fills its slot's width and
takes the height its form needs. Width is the advance that shifts a row; height is absorbed by
`align-items: center`. Two keylines, one per role: 18 for indicators, 20 for controls. Size
floors are 12 for indicators and 16 for controls. Indicators render at 16 beside 14px text (the
board card's title row, the sidebar) and at 14 in the bottom panel's session tabs and the Designer's bar, beside 12px
text. A 16px mark there read as bigger than its label: the ring is 12px across against 9px
capitals, where 14 gives 10.5px, about the Activity tab's lucide glyph beside it. Both sizes keep
the 28px tab at its height; 18 grows it to 30px (measured in a live tab, #1135).

Upstream geometry has moved three times:

| Version | Change |
|---------|--------|
| 2.5.0 | Squared the envelope to 18 x 18 and shrank the controls to r=9 |
| 2.6.0 | Reversed both, to 18 x 14.4 |
| 2.7.1 | Moved the envelope to 18 x 16 so its y edges sit on the integer lattice at 4 and 20 |

A new version of the package changes nothing here until `fixtures/marks.mjs` writes the shapes again, so a reshape
upstream shows as a diff of `marks/data.rs`.

The envelope's height is load-bearing beyond legibility. A card swaps idle for working in place,
so what the eye judges is apparent size. At 18 x 18 the envelope enclosed 26% more than the ring
and visibly grew on every state change. 18 x 14.4 held that to +0.5%. 18 x 16 gives that parity
up at +11.8% (284.6 units against the r=9 ring's 254), accepted upstream as the price of the
hinting fix and checked on a rendered idle/working swap strip.

Control marks render at size 20: their r=10 ring draws 18.33px, a pixel match for the lucide
`Circle` they replaced.

Indicators render at 16 (`TaskCard` and the sidebar's three indicator components), not the 14 the lucide glyphs
used. The app rail's Workflows mark is a control, at 20. The branding envelope is 18 wide where lucide's `Mail` was 20, so a same-number swap
silently shrinks it about 10%. 15 restored the drawn size production shipped; 16 is a deliberate
one-step legibility bump on top of that. Move the sidebar's three indicator components together or
the row goes ragged.

## Color

Marks are `currentColor` only, so the call site supplies `text-active` / `text-attention` /
`text-fg-muted`. Never hardcode a hex: `--kng-active` and `--kng-attention` are desktop-only
values that mobile and web deliberately diverge from.

There is no `-rest` mark. Rest is the `-idle` geometry in a muted tone. `data-rest` on the root
is the reduced-motion strategy (`static` / `keep-dash` / `drop-dash`), not a tone; test selectors
key off `data-mark`. The app never applies it, since it never matches the
reduced-motion query.

## What stays lucide

Everything else. Column and shortcut icons are persisted as kebab-case names in
the DB, so any lucide glyph can come back by name. `crates/renderer/utils/text/src/look/icon_registry.rs` resolves the ones a
stock board names from a small list. The catalog with every glyph is a text in the app, half a megabyte, and is read
only when the icon picker opens, when an Icon button in the Board Manager or the Shortcuts
settings is hovered or focused, or when a persisted name outside that list has to paint.
