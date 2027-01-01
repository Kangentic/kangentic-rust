---
type: Guide
title: Making a release
description: "How a release of Kangentic is made in the desktop repo: what has to be true before, which settings and secrets it needs, how to start the workflow, what each of its jobs does and refuses, how to publish the draft, and what to do when a job fails."
tags: [release, signing, github]
sources:
  - resource: .github/workflows/rust-release.yml
  - resource: scripts/port-release.mjs
  - resource: scripts/port-release-files.mjs
  - resource: scripts/port-sign-windows.mjs
  - resource: scripts/port-sign-mac.mjs
  - resource: scripts/port-check-signed.mjs
  - resource: scripts/port-symbols.mjs
  - resource: scripts/port-version.mjs
  - resource: crates/main/program/build.rs
  - resource: crates/main/program/src/identity/choice.rs
---
# Making a release

`rust-release.yml` builds the app under the name that people know, signs it, and leaves one draft on GitHub with all its files. A person
publishes the draft. It works in the [desktop repo](https://github.com/Kangentic/kangentic) only, because the certificates are there. In any other repo its first job
says so and fails, and no other job starts.

No release was ever made with it. What a trial can show is tried by [the installers workflow](../contributing/github-checks.md#the-installers), with the same
commands and a certificate that nobody trusts. The accounts themselves first work in the first release.

## Before the first one

1. **Take out both limits of the port.** `crates/shared/run-guard` keeps the app away from the data and the projects of its users, so a released app would
   refuse to start. A maintainer decides that. The workflow refuses to build while the limits are in.
2. **Take the tag out of the triggers of `release.yml`.** Publishing a draft makes its tag, and that workflow builds the Electron app for each new tag `v*`.
3. **Set what is missing.** The secrets of the Electron app's release are used as they are: `APPLE_CERTIFICATE_BASE64`, `APPLE_CERTIFICATE_PASSWORD`, `APPLE_ID`,
   `APPLE_APP_SPECIFIC_PASSWORD`, `APPLE_TEAM_ID`, `AZURE_TENANT_ID`, `AZURE_CLIENT_ID` and `KANGENTIC_SENTRY_TOKEN`. New are three variables, which are
   no secrets: `KANGENTIC_SENTRY_ORG`, `KANGENTIC_SENTRY_PROJECT` and `KANGENTIC_ERROR_REPORT_ADDRESS`. The app needs a project of its own for its
   [error reports](../telemetry/rust-error-reports.md). They have to be there for the whole repo and not for one environment, because the first job looks at them.
4. **Look at the environments.** Azure lets in only a job of the environment `release-windows`. The Macs use `release-macos-arm64` and `release-macos-x64`.

## Each one

1. Set the version: `node scripts/port-version.mjs 0.78.0`. It has to be higher than the one people have, which is 0.77.0 or newer.
2. Write `RELEASE_NOTES.md`. The draft, the feeds and the Updates page take it from there.
3. Land both on `main`. Wait for a whole run of `rust-ci.yml` and one of `rust-nightly.yml` on that commit, or start both by hand.
4. Build the installers for users with `rust-installers.yml` and try them.
5. Start the release, before anything else lands on `main`: Actions, Release, Run workflow, with the version.
6. Look at the draft, install it on each system over an installed 0.77.0, and publish it. Until then no app sees it. The trials of `rust-installers.yml` start from that version too, but under
   the names of the port, so this is the only look at the real ones.

An installed Electron app finds it within 15 minutes and downloads it. 0.77.0 installs it when it is closed or opened the next time, or on Restart to update. 0.74.0 also does so by itself after 15 minutes without a key. The way back is in [Rollback](deployment.md#rollback).

## What it does

| Job | What it does | What stops it |
|---|---|---|
| `right-repo` | Asks for the name of the repo | Any other than the desktop repo |
| `ready` | Looks at the commit, the version and the accounts, in a minute | A test that did not pass, a version that is not higher, the limits of the port, no notes, a missing secret. It names all that is wrong at once |
| `pages` | Builds the page once for all systems | |
| `linux` | Builds the deb and the rpm for x64 and ARM, each on its own processor, and installs them on Debian, Ubuntu, Fedora and openSUSE. Nobody signs them, as nobody signs those of 0.74.0 | A file that is not in the list, or is missing, and a system that does not install its package |
| `windows` | Signs in at Azure, builds and signs the installer | A sign-in that gives no right to sign, and a file without a signature or a timestamp. The log names who signed each file |
| `macos` | Builds and signs the app for Apple silicon and Intel, and has Apple look at each | A file without a signature, a timestamp or the hardened runtime, a right that the app lost, another team, a no from Apple, a dmg whose window is not arranged |
| `draft` | Gives the files the names that 0.74.0 asks for, writes the four feeds and makes one draft | A file missing or too many, a release for this version that is there, a file that did not arrive whole |

Each job that builds also uploads the names for error reports, and fails when one does not arrive. No later job starts after a no.

GitHub signs in at Azure for the workflow, so there is no password. A sign-in ends after about an hour and a build takes longer, so
`port-sign-windows.mjs` makes a new one when little of the old is left.

**Only this workflow can build with the released names.** `KANGENTIC_IDENTITY=released` is refused by `crates/main/program/build.rs` everywhere else, and
`tests/unit/port-identity.test.ts` fails when any other script or workflow names that switch.

## When a job fails

- **Before `draft`** nobody can get anything. The names for error reports may be uploaded, and Apple may have seen the app, which does no harm. Mend it and run the
  failed jobs again, or land the fix and start anew.
- **In `draft`** a half draft can be there. Delete it on the page of the releases and run that job again. It never takes a draft that it did not make.
- **After you have published** take a higher version. Never change a file of a published release, because the feeds name its hash.

## What a release does not have yet

- **The program for an SSH host.** Nothing builds it for both processors in the same run, so Add host says that this build has none.
  See [The host program](deployment.md#the-host-program-ssh-projects).
- **Blockmaps.** An app loads the whole package and not only what changed.
- **What came after the release of the Electron app:** Homebrew, `npx kangentic`, the web demo and the posters. Those are steps of `release.yml`.
