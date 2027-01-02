---
type: Guide
title: Checks on GitHub
description: How the workflow that checks the Rust app on GitHub is built, how it chooses the jobs and crates that a pull request needs, what each of its jobs runs and how to run the same job on your own computer, how the screen tests are split by measured seconds, what the caches hold and who may write them, how to start only a part by hand, and what to keep when you change it.
tags: [contributing, testing, github, ci]
sources:
  - resource: .github/workflows/rust-ci.yml
  - resource: .github/workflows/rust-cache.yml
  - resource: .github/workflows/rust-part.yml
  - resource: .github/workflows/rust-nightly.yml
  - resource: .github/workflows/rust-installers.yml
  - resource: scripts/port-moves/windows.mjs
  - resource: scripts/port-moves/watched.mjs
  - resource: scripts/port-moves/mac.mjs
  - resource: scripts/port-moves/old-app.mjs
  - resource: scripts/port-moves/installed.mjs
  - resource: scripts/port-moves/starts.mjs
  - resource: scripts/port-moves/start-pictures.mjs
  - resource: scripts/port-moves/file-cache.mjs
  - resource: .github/actions/rust-setup/action.yml
  - resource: scripts/port-ci.mjs
  - resource: scripts/port-ci/steps.mjs
  - resource: scripts/port-ci/gate.mjs
  - resource: scripts/port-ci/plan.mjs
  - resource: scripts/port-ci/macos.mjs
  - resource: scripts/port-ci/programs.mjs
  - resource: scripts/port-ci/beside.mjs
  - resource: scripts/port-ci/annotate.mjs
  - resource: scripts/port-ci/screens.mjs
  - resource: scripts/port-spec/rust-screens.mjs
  - resource: scripts/port-spec/proof.mjs
  - resource: scripts/port-ci/libraries.mjs
  - resource: scripts/port-ci/only-libraries.rs
  - resource: scripts/port-ci/ours.mjs
  - resource: scripts/port-ci/before-sccache.rs
  - resource: scripts/port-ci/desktop.mjs
  - resource: scripts/port-ci/meter.mjs
  - resource: scripts/port-ci/mutants.mjs
  - resource: scripts/port-ci/may-ship.mjs
  - resource: scripts/port-ci/window.mjs
  - resource: scripts/port-ci/window-hand/at-a-desk.mjs
  - resource: scripts/port-chromium.mjs
  - resource: scripts/port-lines.mjs
  - resource: scripts/port-ci/watch.mjs
  - resource: scripts/port-box.mjs
  - resource: scripts/port-box/inside.mjs
  - resource: .claude/skills/run-on-github/SKILL.md
---
# Checks on GitHub

`.github/workflows/rust-ci.yml` checks each pull request for all that its change can break, and the whole Rust app each night. On a push to
`main` it tests again only when no pull request tested the same files. Three smaller files stand beside it: `rust-cache.yml` fills the caches on each push to
`main`, `rust-nightly.yml` does each night what is too long for a pull request, and `rust-part.yml` plays a part by hand. The [board test gate](board-test-gate.md) says who opens the
pull request and who merges it.

The file says where a job runs and what it waits for. What the job does is one command of `scripts/port-ci.mjs` or
`scripts/port-box.mjs`, and that command does the same on your computer.

## The jobs

| Job | Command | Waits for |
|---|---|---|
| Plan | `node scripts/port-ci/plan.mjs` | |
| Format, Licenses, Docs | `node scripts/port-ci.mjs checks`, and by night `desktop` | |
| Lint App and Lint UI | `node scripts/port-ci.mjs clippy programs`, or `page` | |
| Linux Unit Test and Windows Unit Test, in parts | `node scripts/port-ci.mjs tests core 1/5`, or `screens` or `tools` | |
| New Lines | `node scripts/port-ci.mjs new-lines` | |
| macOS Compile | `node scripts/port-ci.mjs macos` | |
| Build UI (for UI tests) | `node scripts/port-ci.mjs page` | |
| Build Tests (for UI and E2E tests) | `node scripts/port-ci.mjs screen-program` | |
| Build App (for E2E tests) | `node scripts/port-ci.mjs programs`, and `original` when `main` has none | |
| Build UI (for E2E tests) | `node scripts/port-ci.mjs app-pages`, which is `app-page` and `canvas-page` at once | |
| Integration Test, in the container, in three parts | `node scripts/port-box.mjs ignored 1/3` | |
| UI Test, in parts | `node scripts/port-ci.mjs screens 1/12` | the UI test page, the program of the tests in Rust and the app pages |
| E2E Test, in parts | `node scripts/port-ci.mjs end-to-end 1/8` | the app, the programs of the tests in Rust and the app pages |
| Complete | `node scripts/port-ci/gate.mjs` | all |

`page`, `app-page`, `programs` and `canvas-page` need Linux, because their tools are fetched for Linux. On another system `node scripts/port-spec.mjs <file>`
and `cargo run -p kangentic-app -- screens` build the same pages.

- **A part has a number, and its test step says what it plays.** `Windows Unit Test (6/10)` has the step `Test (screens 1/4)`.
- **`Complete` is the one check a merge needs.** It asks each job how it ended. A job that `Plan` asked for and that was skipped
  is red, because GitHub itself counts a skipped job as passed. Keep the name: the skills and `scripts/tested-tree.mjs` look for it.
- **A step that fails does not hide the next one.** Each job ends on the names of the tests that failed, and says
  why in an annotation. `gh run view <run-id>` prints those as soon as the job has ended, and the log only once the whole run has. Each job
  then says the memory, disk and minutes it used. A computer of GitHub has 4 processors, 16 GB of memory and at least 80 GB of free disk.
- **Tests that start agents or end processes run in the container only,** on GitHub as anywhere else. No command of `port-ci.mjs`
  passes `--ignored` on.
- **`Format, Licenses, Docs` asks the package of the phone app for its answers again.** `packages/protocol` is not frozen and follows the crate. So the
  job plays its recordings, compares it with `crates/protocol/fixtures/package-types.json`, checks its types and plays its unit tests
  ([Changing the phone protocol](../integrations/mobile-bridge/changing-the-protocol.md)).
- **No job asks the frozen Electron code for its answers again.** The unit tests compare the Rust code with the saved answers, the
  recordings, on both systems. `port-check.mjs --short` in Code Review looks before that whether a recording is what the Electron code says, and so does
  a run of some `crates` by hand on Windows. A recording that changes after Code Review is not compared again by itself:
  `node scripts/port-record.mjs <record.ts> --check` does it. A recording that names a `commit` was made from a clone of the desktop repo, and only
  a clone at that commit can compare it. `port-check.mjs` takes the one that `PORT_ORIGINAL` names. Without one its step says "not compared" and passes.
  It never plays a folder `fixtures/newer/`, so nothing compares those recordings but the command by hand, with `--original <folder>`.
- **`New Lines` fails when no test runs a line that the pull request brings.** It compiles the changed crates with counters in them, on Windows, and
  for a line that is still open the crates that use its crate. A change over fifty crates takes it up to 25 minutes, and it is the slowest job then.
  A run of `main` leaves it out, because it would compare `main` with itself. So nothing asks for the new lines of a push straight to `main`.
  Code that only moved is not new: five or more lines that stood elsewhere before, alike but for the way to a name and `pub`.
- **`Format, Licenses, Docs` also fails on any change of the Electron app's code,** because that is the frozen reference.
- **`macOS Compile` compiles and builds no program.** A pull request plays it when a changed file has a condition that is true on a Mac, when a
  library changed, and when the job itself did. It takes the app as a package has it, with Chromium in it. The night compiles the one with WebKit, which only a preview has.
  So a green job says nothing about a line under `cfg(webkit)`. The account has
  five of these computers. The tests run there each night, without those that start agents, and no merge waits for them.
- **The merge with the desktop repo is tried by night and never fails.** The log names the files in conflict, for the day of that merge.
- **No test gets a second try.**
- **`node scripts/port-ci/watch.mjs pr <number>` waits for the checks,** and `run <run-id>` for one run. It says each result once and ends on
  `Checks: green`, `Checks: red` or `Checks: still running`.
- **A red job stops no other job.** Its reason can be read as soon as it has ended, so mending begins at once. The others go on meanwhile,
  because one push can then mend what they show too. When the mend is tested and nothing else is red, the agent pushes at once, and that push
  ends the old run. What needs a build that failed never
  begins. Only code that does not compile is worth a stop. The agent does that with `gh run cancel`, because the workflow may only read.

## What a pull request plays

`Plan` reads the changed files and gives one of three answers. Its log says which one, and why.

| Answer | When | What runs |
|---|---|---|
| Documents | Only documents changed, and no crate compiles one of them in | The small checks |
| Crates | Only files of crates changed | Clippy and tests for those crates and for all that is built from them. The screens when the page, or the program that plays them, is built from a changed crate. The container and end to end when the app is, or the program that plays them |
| Everything | All else: another library in the lockfile, a script, a workflow, a spec. Any doubt and any error too | All jobs |

- **No list is kept by hand.** Cargo says what is built from what. What Cargo does not know, such as a test that reads a file of another
  crate, is read from the paths in the source. A crate that no other is built from is started by some script, so it plays all levels.
- **Two states count as good:** `main`, and the pull request at its last green check. The one that leaves less to play decides. So a pull
  request that only caught up plays what `main` brought. `Complete` keeps the name of the commit it was green on as the name of an
  artifact, `tested-<commit>`, and the next run reads it.
- **The whole check runs on `main` each night.** When it finds what a pull request let through, mend the choice in the same change.

## What the night does

`rust-nightly.yml` runs on `main` once a night and by hand. No merge waits for it.

- **`macOS Unit Test`** plays the tests of `core` and `screens` on a Mac.
- **`Lines`** counts which lines the tests run. The container counts Linux, with the tests that start agents, and a second job counts Windows,
  because each system compiles lines that the other does not. The last job joins both line by line and fails when the share is below `LEAST_SHARE` in
  `scripts/port-lines.mjs`, or when one of the two counts is missing or from another commit. A line in `tests/app/lines-not-run.json` counts as run. The
  number only goes up: the job says when it can be raised. New lines are held before that, by the job `New Lines` of the pull request.
- **`Breaks`** takes the crate that grew most in the last day, leaves out screens, files that call the browser and files that its container does not
  compile, breaks its three largest changed files in one place after the other, and plays its tests each time. It takes as many breaks as fit in about
  an hour, and another share the next night. A break that no test noticed is a notice at the job and no failure. The job fails when not one of ten or
  more breaks was noticed, because then nothing was tried. `node scripts/port-box.mjs mutants <crate>` does it for any crate.
- **`Own Parts`** plays the tests of the parts that stand in for a library, such as `drag` and `charts`, those in a page too. It fails
  when no test of a part runs one of its lines. It runs on Windows, where the answers of the libraries were recorded: Linux has other fonts. A pull request does not play the ones in a page. Whoever changes such a part does: `node scripts/port-own-parts.mjs <part>`.
- **`Electron`** plays the frozen app's own unit tests, and on that app the shared specs of `tests/app/` and the screen tests in Rust,
  whose program each of its four screen jobs compiles. Its code never changes, and the specs, the
  helpers and the packages do. A spec that no longer tells what 0.74.0 does fails only here. The unit tests get a newer Node than all other
  jobs, because on Linux an older one hears no change beside a folder it may not read.
- **`Web Demo`** builds the demo of the website and plays its tests in a browser. It puts nothing online.
- **`Window (Windows)`** opens the app's real window on the desktop of GitHub's computer and plays all parts of `node scripts/port-ci.mjs window` that end in a few
  minutes. One of them, `hand`, uses the mouse and the keyboard of that computer, so it plays nowhere else. The windows of `covered` come in front of all others, so
  on your own computer it plays only with `--in-front`. The other parts play with a screen of 1920 x 1080
  and another program in front, as at a person's desk, so a window that takes the keyboard is noticed. Linux builds the page first.
- **`Chromium Age`** fails when a newer version of [the Chromium we ship](../platforms/chromium.md) has been out for more than seven days: one of our line, or of a
  later line when ours gets no more fixes. The head of `scripts/port-chromium.mjs` says how to take a new version. Until then no installer for users is built.

## The installers

`rust-installers.yml` runs by hand only. It builds the installers of Windows, macOS and Linux, opens each and compares its files with
the list. They stay at the run for a week. Those of Windows and macOS are signed by a certificate that the computer makes for itself and nobody else trusts, and the build fails on a
file without a signature or a timestamp. A job on Linux builds the page for all of them.
The packages for Linux on ARM and for a Mac with Intel are built and opened, and nothing updates to them. A real release is made by
[another workflow](../releases/releasing.md), in the desktop repo, with the same commands.
The program comes in parts there, because as one piece it needs 12 to 16 GB to build and the Macs of GitHub have 7. It starts a little later so.

It also shows that people with the Electron app get the Rust app. The job checks out the public desktop repo at 0.77.0, the last version of that app, and
`scripts/port-old-app.mjs` builds it with the name and the ID of the port. Four names stand in its code, where it looks into a newer package and where it keeps the
versions it unpacks. The script replaces them, and fails when one is there never or twice. So the app under trial differs from the released one by its names alone. The
packages are built once more with a version that is newer than both. Then `node scripts/port-box.mjs moves` installs the old app in a container of each system,
fills it with a paused task, a sign-in and a paired phone, and lets it update itself. The Rust app has to open by itself with all of that, and
nothing of the old app may be left. 0.77.0 first wants to unpack a deb into the home folder, on every system, and has to find out from ours that it needs the
package manager. An rpm system cannot use the deb for that, so there the old app is closed and opened once, and then loads the rpm. No agent and no link to a phone starts in the installed app. So a small program of its own, `phone_after_update`, opens the keys
that the update left, and the same phone connects to it with no new pairing. On Ubuntu 22.04 and Debian 12 that program does not start, because it is
built on Ubuntu 24.04.

`node scripts/port-moves/watched.mjs` does the same on GitHub's computer with Windows, and nowhere else, because it installs programs. It reads the window as a
screen reader does. It also looks at the signature of each installed file, and takes the Rust app away and installs the old one again.
Both apps install an update there when the person asks for it and as they are opened. This version also does it after it was closed, and 0.77.0 is opened while it does that, which has
to end with the new version open.
During each update and the removal a program of somebody else has the app's file open, and it has to live on.
A locked file has to stop the installer before it changes anything. A double click on it while the app runs has to ask, and Cancel leaves the app running.
In the end an agent works while this version updates itself (`working-agent.mjs`). An installed app starts no agent, so a small program, `holds_a_preview`, puts the
app and its installer into the job of a preview, where the mock agent may start. The installer opens the new version outside of that job. So the script closes it and opens it again inside,
and then the one agent still has to be at work, in its old host, with its tools at the old address.
The steps are in `windows.mjs`. When they stand still, `watched.mjs` says which programs run and keeps pictures of the screen at the run.

`node scripts/port-moves/mac.mjs` does it on GitHub's Mac. A Mac takes an update only from who signed the installed app, so the script looks at the packages and then signs all
three apps with one certificate. Nothing there reads the window for it. It reads the steps of the start, in which the page says that its board can be used, and keeps pictures of the
screen at the run. A sign-in and a phone are left out, because their keys lie in the keychain, which asks a person before a second program may read them.

`node scripts/port-moves/home-start.mjs` starts a copy of the Linux app from the home folder, on GitHub's computer itself, because a container has no AppArmor of its
own. Ubuntu holds programs back that want to shut their pages in, so the script tries each way that could help the copy and reads what the kernel says of its pages.

All three also install this version and let it update itself to the next one. No package of the port says where its updates
are, so the script writes that file into the installed app, with an address of the computer itself.

On Linux that is `scripts/port-box/update.mjs`, and it goes two ways. First the next version is unpacked in the home folder, where the disk is full at the first try, and nobody may be asked for a
password. Its window is closed and the installed package is started again, which has to open the version that still runs. Then that version updates itself once more, to
the same program under a higher number. The second way is a version that says it needs a newer package, so the package manager installs it and asks for the password
once. An rpm system tries the deb first here too, and loads the rpm at its next start.

The job that builds the Linux packages also runs `node scripts/port-box.mjs refuse`. Ubuntu 20.04 and AlmaLinux 8 are too old for the app, and have to refuse the packages for that reason.

A trial can be of one system: `-f system=linux`, `windows` or `macos`. That takes a third of the computers, so take it while you mend one of them. For users it
is always all three.

A trial with `-f packages_of=<number of a run>` builds nothing. It takes the packages of that run, which GitHub keeps for a week, and updates to them. So take it while you
mend a script that updates: it answers in about ten minutes, and a build takes one to two hours. An installer for users never comes from another run.

A trial with `-f starts=all` measures how long the installed app takes from its start to its board, beside 0.77.0, and updates nothing. Each program
gets eight new computers with Windows, because only a computer that never ran the app shows its first start. The scripts switch on the virus scanner of Windows, which people have and GitHub switches off.
`-f starts=pilot` takes two for each program, one with the scanner and one without, and each of the two gets tables of its own. The system has to be `all` or `windows`. Give it `packages_of` too, or it builds all packages first. One job fills a board of 100 tasks, and the others open it: after the install, again, with nothing of it in the
memory of Windows, after an install over it, and with a new data folder of its browser. No installed app says when its board shows, so the clock is the screen. The computers have no graphics card. So the
numbers compare the two programs, and say nothing of how long a person waits. `gh run download` gets the numbers and the pictures, and
`node scripts/port-moves/starts.mjs table <folder>` makes the tables.

It asks for whom they are:

- **`trial`** builds from any commit.
- **`users`** builds only from a commit of `main` on which a whole run of `rust-ci.yml` and one of `rust-nightly.yml` passed. So every level
  passed on that commit, and the share of lines held. The green check of a pull request does not count, because it leaves out what the pull request
  cannot break. `scripts/port-ci/may-ship.mjs` asks GitHub, and says no when a run is missing, is not over or cannot be read. GitHub starts a run by hand only on
  the newest commit of `main`. So when a night left one of the two out, start both by hand, and then this one before anything else lands.

## Which crate is in which group

`GROUPS` in `scripts/port-ci/steps.mjs` names folders. A crate goes to the group with the longest folder that holds it, and to `core`
when none does, so a new crate needs no entry. The third group, `tools`, is the app once more with its tools for developers. Each job
compiles what it tests: with the caches that is less work than one job that compiles everything and hands gigabytes of test programs to
the others. The matrix of the workflow says into how many parts a group is cut. Linux has five jobs: two for `core`, two for `screens` and one for `tools`.
Windows has ten, because it links slower: five, four and one. The cut goes by the seconds in
`scripts/port-ci/seconds.json`, plus a few for linking each program. The app has 160 seconds more and its core 140, because each is
compiled when all it is built from is. A crate with `doctest = false`, such as the core, is left out of the tests in the docs, which would
compile it once more.

## What the end to end parts get ready

A part compiles nothing. It loads the image of the container, takes four artifacts of the same run, and plays its files.

- **The programs.** They stand where the container does while they are built, and the compiler gets the same words. `PORT_BOX_PROGRAMS` names
  the folder for `port-box.mjs specs`, which puts the programs where a build would have left them. Without that variable the container
  compiles them itself, as it does on your computer, and in a run by hand.
- **The page of the app,** from a job of its own. The tests play it from its folder, in Chromium beside the real core, and never open the
  window of the program. So these programs have no page inside, and both are built at the same time.
- **The page for canvases,** from the same job. The screen tests have files for it, and take the same artifact. Both pages are built at once, each in
  a target folder of its own, because Cargo lets one build at a time into a folder.
- **The frozen Electron code,** in `.vite/build`, from the job of the programs. The helpers of the tests do not start without it. `main` keeps it
  in a cache, and the job builds it when what it is made of is not the same.

## What the UI parts get ready

A part plays its files in Rust first and then those in TypeScript, each with its own browser. The files in Rust are one program, which one job
builds and the parts take as an artifact. Each part would otherwise compile it for itself. `PORT_SPEC_TESTS` names it, and
a part whose program is missing fails. Both kinds take the Chromium that Playwright installs, so there is one version of it. Only the files in
TypeScript have Node beside it. What drives the browser for the files in Rust can report its use to its makers. Our build has no code for that, and
the workflow sets `DO_NOT_TRACK` and `DISABLE_TELEMETRY` for every job as well.

## How the tests are split

By seconds and not by number of files, with the cut of `scripts/ui-shard-plan.mjs`. The seconds are in `scripts/port-ci/seconds.json`,
from runs on GitHub, because another computer gets the proportions wrong. An end to end file is in no part when `tests/app/specs-left-out.json`
has each of its cases, since none of them can fail a run. Each of these jobs keeps its times for a week as
`screens-<n>` or `end-to-end-<n>`. Get all their `cases.jsonl` files and write the list anew, in a shell that fills in the `*`, such as Bash:

```
node scripts/port-ci.mjs seconds screens-*/cases.jsonl end-to-end-*/cases.jsonl
```

The seconds of the crates come from the log of a whole run. Save it as a file that ends in `.log`, and name that file
in the same command. `gh run view <run-id> --log` gives up on a run with this many jobs, so take the log of each job with
`gh run view --job <job-id> --log` and join them.

The longest file is the least that any part can take, so past ten parts end to end needs a shorter file and not another part.

Write the seconds anew when one part takes a quarter longer than the others. A file that the list does not know is weighed by its number of cases.

The tests that start agents are cut by name. Each part compiles all of them, asks the test programs which tests with `#[ignore]` they have, and
cuts that answer. So a new test is in exactly one part, and nobody adds it to a list. A part fails when it has no test, and when one of its
tests did not run. It compares names and not numbers, because a test can start its own program once more. The few tests that take more than ten seconds are in `LONG_TESTS` of `scripts/port-box/inside.mjs`
with their seconds, and any other counts as three. The longest takes a minute, and no part can be faster than that. Tests begin in the order of their names, so a long one belongs in a module
whose name comes early. One that begins last is waited for alone. Without a part
`node scripts/port-box.mjs ignored` plays all.

## How a computer is set up

`.github/actions/rust-setup` puts on it what the job asks for, and nothing else. The npm packages and the compiler are fetched while the caches
come down, because each of them waits for the network and not for the others. `scripts/port-ci/beside.mjs` begins them, and a later step waits for
each and prints what it said. One that failed is tried three times, and then the job is red. The Linux packages are installed the same way, as
soon as their files came out of the cache. apt gets no list of packages then, because with one it asks a server for files it was given. The browser
of the screen tests comes beside the npm packages too, with a Playwright of its own. A job that plays the test container fetches its npm packages and its browser while the image loads.

## The caches

| Cache | What is in it | Made anew when |
|---|---|---|
| `rust-libraries-<system>` | `target` with the outside libraries and none of our crates | the lockfile, the features or how they are built changed |
| `rust-ours-<system>` | what the compiler answered for each of our libraries | any crate changed |
| `rust-ours-pages` | the same for the page, outside libraries included | any crate changed |
| `electron-code` | the frozen Electron code as `scripts/build.js` builds it | its sources, packages, settings or the scripts of its build changed |
| `port-box-image` | the image of the test container | `scripts/port-box/setup.sh` or `docker.mjs` changed |
| `chromium-windows` | Chromium's archive for Windows, 143 MB | `chromium.json` names another version |
| `linux-packages` | the files of the Linux packages | `scripts/port-box/setup.sh` or GitHub's computers changed |

- **Only `rust-cache.yml` saves them,** on each push to `main`. A pull request cannot read what another one saved, so a cache saved there
  would only take room of the 10 GB. Started by hand it fills those of its own branch.
- **A job takes the newest one of `main` when the very one is not there,** and compiles what differs.
- **All of them together are about 6 GB, and each landing adds 3.** Above 10 GB GitHub throws out what was read longest ago, and once that was
  the image. So `port-ci.mjs drop-unused` takes out each answer that a job did not use before the folder is saved.
- **`sccache` asks its folder before it asks the compiler.** So a pull request compiles the crates it changed and those above them, and takes
  the rest as `main` compiled it. Programs and tests are never kept, because each is linked and large.
- **No cache decides over a result.** A job that finds none compiles everything and takes longer. So does one whose `sccache` cannot be
  fetched or started, and that one shows a warning. `rust-cache.yml` fails then, because it would have nothing to save. Each tool gets
  three tries to come (`tools.mjs`). A fetched file with another checksum gets one, and stops every job.
- **A stand-in for the compiler** (`scripts/port-ci/only-libraries.rs`) refuses our crates when the first cache is made, and our programs
  when the second is. So Cargo builds what lies below them and nothing else.
- **`scripts/port-ci/before-sccache.rs` stands before `sccache`,** which takes each variable of Cargo for a part of its question. That
  program leaves out the ones that say only how Cargo was called, or an answer from one job would not be found in the next.
- **The unpacked source of `aws-lc-sys` lies in the first cache too.** Its build script names two folders. Unpacked anew they are newer than what was
  built from them, so Cargo built it again in each job, and with it every crate of ours above it.
- **`dx` calls the compiler by itself,** past the setting that names `sccache`. So the same program stands in the path as `rustc`.
- **A library has the same features whichever crates are built,** or it would be compiled once for each job.
  `node scripts/port-check-features.mjs` checks that for Windows, Linux and the page.
- **All of Linux compiles in `/box/work/source`,** the folder the test container has, because an answer of the compiler can name the folder it
  was made in. That way one cache serves the container and the jobs beside it.

## Starting a part by hand

`/run-on-github` does this from a branch without a pull request, waits for the run and says what failed.

`rust-ci.yml` started by hand plays the whole check. `rust-part.yml` takes `run` (`crates`, `screens`, `container`, `end-to-end`, `proof` or `window`), `names` for the
crates or files, and for crates `system` and `parts`. `parts` cuts many crates by measured seconds over three or six Windows computers. A word in `id` names the run, and runs of one branch with different words go side by side. `crates`, `screens` and `proof` need at least one name, and for the others no name means all. The last job of
the whole check is called `Result` then, and a part has no such job. So neither can pass for the check of a pull request.

`window` opens the app's real window, with the ready-made Chromium that draws it, and plays the parts that `names` has. `system=linux` does it in the test container, and
`system=windows` on the desktop of the computer itself, with the parts in the head of `scripts/port-ci/window.mjs`. Linux builds the page for Windows with the
script of the pull request, without the program. The part `front` starts and restarts the app minimized while no window is in front, and fails when the app gets the
front or hears a key. It plays only when it is named. Without a name `window` plays `drive` on Linux. The head of `scripts/port-box/window.mjs` says what each part does. `package` as the only name builds the deb and the rpm in place of that, installs them on five systems and opens one.
The pictures stay at the run for three days. No pull request starts either, because one part takes longer than the whole check may.

`proof` shows that end to end files in Rust can take the place of those in TypeScript. [The Rust app](rust-app.md) says what it plays. Three jobs
build the pages, both apps and the tests in Rust, with the commands of the whole check. Four parts share the files by their
seconds and play them in the test container, and the last job makes one list, which stays at the run for 14 days. So a proof takes four computers at most. A part is red only
when it could not play, and its files are `not played` in the list. A file that differs makes the last job red.

## Changing it

`tests/unit/port-ci.test.ts` holds what is easy to break: actions of others by their full hash, a token that only reads, no text
of a person inside a command, every job in the last one, and the same cache name on both sides. `actionlint` finds mistakes in the file
itself. It is not part of the check, so run it by hand after a change.

The head of the workflow says how many jobs a pull request starts and how many the account runs at once. Before you add a job, measure
what the slowest one spends its time on: that job alone decides how long a pull request waits. A job runs on a standard computer, by its
plain name. A larger one costs money in a public repo too, and `tests/unit/port-workflow-computers.test.ts` refuses it.
