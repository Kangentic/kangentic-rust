---
type: Guide
title: Changing the phone protocol
description: "How to change what the desktop and the phone app say to each other: the Rust crate first, then the npm package, the recordings and the list of types that hold the two together, when the protocol version goes up, what an older phone or desktop does with something new, and how the package is released."
tags: [mobile, bridge, protocol, contributing]
sources:
  - resource: crates/protocol/src/
  - resource: crates/protocol/tests/package.rs
  - resource: crates/protocol/fixtures/record.ts
  - resource: packages/protocol/src/
  - resource: scripts/port-protocol-types.mjs
  - resource: scripts/port-ci/steps.mjs
    title: protocolSteps
---
# Changing the phone protocol

The protocol is written twice. The desktop uses the Rust crate `crates/protocol`. The phone app uses the npm package
`@kangentic/protocol`, whose source is in `packages/protocol`. The crate is the source, and the package follows it.

## The steps

1. **Change the crate.** The messages are in `crates/protocol/src/wire/`, `events/` and `capabilities/`.
2. **Make the same change in the package.** Same member name, same limits, same answer to a value that is wrong.
3. **Give it samples.** Add the message, and a wrong one, to `crates/protocol/fixtures/record-payloads.ts`. A new form of a message
   always needs a sample, or the crate's test says that only the package has it. The same test asks for the name of the form's type in the package.
4. **Write the answers of the package down:** `node scripts/port-record.mjs crates/protocol/fixtures/record.ts` and
   `node scripts/port-protocol-types.mjs`. Never edit these files by hand.
5. **Compare:** `cargo test -p kangentic-protocol`. The crate has to give the same answers, and have the same members.
6. **Say what the phone sees** in [Scope and protocol history](scope.md), and in the page of the part you changed.

Both sides land in one pull request.

## What holds the two together

| What | Where | What it notices |
|---|---|---|
| Recordings | `crates/protocol/fixtures/*.json` | the package or the crate answers something else: a parser, a limit, a key, an encrypted frame |
| List of types | `crates/protocol/fixtures/package-types.json` | a member, a form of a message, a verb, an answer to a verb or a text of a list that only one side has, a member that only one side can leave out, an exported number that the crate lacks or has in another size |
| Unit tests of the package | `tests/unit/protocol/` | the package breaks a rule of its own, or a column role differs from the desktop's |

The tests of the crate compare it with the first two files. The job `Format, Licenses, Docs` of each pull request asks the package whether both
files are still what it says. So a change of the package alone fails in that job, and a change of the crate alone fails in the job that
plays the crate's tests. None of this reads the frozen code of the Electron app.

What the list of types does not notice:

- A new enum in the crate that no message uses yet, until a message has it.
- A new public number in the crate alone. The crate has some that the package keeps to itself.
- A member whose type in the package takes more than before, such as a fixed text that becomes any text, as long as the package's parser answers as before.
- A new function of the package that reads no message. The recorder has to play it.

No check builds the crate for a phone. After a new dependency of the crate, try `cargo check -p kangentic-protocol` with
`--target aarch64-apple-ios` and with `--target aarch64-linux-android`.

## The version

`PROTOCOL_VERSION` is part of each handshake, so two sides with different versions cannot connect at all. It goes up only when an older side would
read a message wrongly or never meet the other one: another frame, another handshake, another way to work out a slot. Then each user has to
update both programs.

Everything else is added so that both sides can do without it, and keeps the version:

| New thing | What an older side does |
|---|---|
| A member of a message | It leaves the member out. So a new member can always be missing, and its comment says what a missing one means. |
| A verb | A desktop from protocol 0.15.0 on refuses with the code `unsupported-verb`. An older one says nothing, and the phone's request times out. |
| An event | A phone cannot read it and drops it. The next event is read as usual. |
| A text in a list | Its parser decides. Most read it as missing or draw the plain state. Some refuse the whole message, so read that parser first. |
| A code of a refusal | It is read as a plain refusal, with its text. |
| A kind of push message | The phone shows it as one without a kind. |

A new verb also needs a grant. A phone with Full control gets it by itself at the next start of the desktop app. A phone with View only or Custom does
not ([Permission levels](pairing-and-roster.md#permission-levels)). An action on a verb that phones already hold needs none.

## The release of the package

Nothing is published from this repo, and no tag is set here. The package is released from the repo of the desktop app, by its own
steps. A change goes there with the merge of the two repos. Until then the phone app takes the last released package, so the desktop has to work with a phone that
does not know the change yet.

The release gives the package its own version, which is not the app's and not `PROTOCOL_VERSION`, and an entry in
`packages/protocol/CHANGELOG.md`. An additive change raises the second number. The entry says what a phone gains, what a missing member means, and
whether `PROTOCOL_VERSION` stays. The rule is `.claude/rules/protocol-release-parity.md`.

After that the phone app raises its dependency. It has a second copy of one part, which no package reaches: the iPhone's notification
extension opens push messages in Swift. A change of the push envelope has to be made there too.
