---
type: Reference
title: Design guide rules
description: "How a Design agent decides that a note on a canvas is a rule for every later design: what makes a rule and what never does, where the wording lives, and what it did in the desktop app's evaluation of 2026-12-31, before the change and after it."
tags: [mcp, artifacts, design-agent]
sources:
  - resource: crates/main/artifacts/src/artifacts/design_roles.rs
  - resource: crates/main/artifacts/src/delivery/messages.rs
  - resource: crates/main/agent/commands/src/artifacts/design_guide.rs
---
# Design guide rules

The agent that draws a design also decides which of the owner's notes become rules in the design
guide. Nobody approves a rule, and it reaches every design in every project. So the wording that
steers that decision was measured before it shipped. The tool itself is in
[Artifact tools](artifact-tools.md#kangentic_design_guide).

## What becomes a rule

| The note is about | The guide |
|---|---|
| How the canvas is presented: its order, size, amount of detail, how options compare | Gets a rule, even when the note is about that one canvas |
| A pick ("b3") | Stays as it is |
| The app being designed | Stays as it is |
| This one design ("show 5 options here") | Stays as it is |
| Something that could be the canvas or the app's own screens | Stays as it is |

The agent never asks the owner. When it is unsure it saves nothing. A missed rule costs the owner one more
note. A wrong one has to be noticed first.

A rule is a rewrite that holds for any design. It takes the place of the rule it extends or
contradicts, and the agent then changes every other rule that now says otherwise.

## Where the wording lives

| Text | Says | Place |
|---|---|---|
| The line sent with each note | When a note is a rule | `guide_rule_line` in `delivery/messages.rs` |
| The tool's description | When, how a rule is written, and how it meets the rules already there | `design_guide_description` in `design_roles.rs` |
| The answers and refusals | What to do next: write it again, compare with the current guide, change the other rule too | `commands/src/artifacts/design_guide.rs` |

The wording before this one asked for a rule when a note was about designs "in general". A note on a
canvas is always about that canvas, so agents read the guide and saved nothing.

Claude Code cuts off a tool's description at 2 KB. A test holds this one below that.

## What was measured

The desktop app's repository has the script that measured it, and this one does not. It sent a real Design
agent (Claude Code, `claude-opus-5-6`, high effort) real note messages on a made-up canvas, and read what the
agent did to a guide in memory. All runs are of 2026-12-31. The Rust app sends the same texts word for
word, which its recordings hold, so nothing was measured again here.

| Notes | Right before | Right with this wording |
|---|---|---|
| About the presentation | 2 of 7 | 14 of 14 |
| A pick | 4 of 4 | 4 of 4 |
| About the app | 9 of 9 | 14 of 14 |
| Could be either | not run | 15 of 15 |
| For this one design | 4 of 4 | 12 of 12 |
| Against an older rule | 5 of 5 | 18 of 18 |
| From an old copy of the guide | no version to check | 6 of 6 |
| Real notes that should have made a rule | 1 of 3 | 15 of 15 |
| Real picks and feedback on the app | not run | 93 of 93 |

- No run with this wording saved a wrong rule. With 93 real notes, a true rate of up to about 3% is still
  possible.
- Two of the 15 runs on real missed notes added a rule that lets small decisions share one table. In one of
  them the guide then held two rules that disagree. The answer to a saved change was sharpened after that,
  and 15 more runs on made-up notes left no such pair. The real note behind it was not run again.
- Only Opus at high effort was measured. A Design agent on Haiku at low effort saved a rule it was asked for
  in so many words, and none from a note that the text under the options was too long.

A change of this wording needs a new measurement. It ships when no pick, no note about the app and no
request for one design makes a rule in any run. Of two wordings, the one that saves no wrong rule wins over
the one that catches more notes.
