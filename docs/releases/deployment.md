---
type: Reference
title: Deployment
description: "How an installer is made, how the app finds, checks and installs an update on each platform and why a package from this repository never looks for one, and what a release has to get right: one draft with every file, one macOS feed for both arches, signing, the Homebrew and winget channels, the SSH host program and rollback."
tags: [release, auto-update, ci, signing]
sources:
  - resource: crates/app/src/tooling/package.rs
  - resource: crates/app/src/tooling/package/signing.rs
  - resource: crates/main/program/src/shipped.rs
  - resource: crates/app/tauri.conf.json
  - resource: crates/main/updates/src/news.rs
    title: What connects the update engine to the app
  - resource: crates/main/startup/src/news.rs
    title: What the updater asks of the network and of this computer
  - resource: crates/main/updates/src/engine.rs
  - resource: crates/main/updates/src/feed.rs
  - resource: crates/main/updates/src/choice.rs
  - resource: crates/main/updates/src/look.rs
  - resource: crates/main/updates/src/net.rs
  - resource: crates/main/updates/src/download.rs
  - resource: crates/main/updates/src/install.rs
  - resource: crates/main/updates/src/home/unpack.rs
    title: The unpack of an update into the home folder on Linux
  - resource: crates/main/startup/src/updater/home_updates.rs
  - resource: crates/main/updates/src/launch_install.rs
    title: The install on Windows before the app opens
  - resource: crates/app/src/window/launch_install.rs
  - resource: crates/main/startup/src/updater/app_updater.rs
  - resource: crates/main/startup/src/updater/restart_waiter.rs
  - resource: crates/main/startup/src/updater/release_history.rs
  - resource: crates/main/startup/src/updater/linux_command.rs
  - resource: crates/main/startup/src/updater/mac_signing.rs
  - resource: crates/main/startup/src/updater/setting.rs
  - resource: crates/main/startup/src/updater/install_record.rs
    title: What began an install, for the next start
  - resource: crates/renderer/app/src/hooks/use_update_toasts.rs
  - resource: crates/renderer/components/workflows/src/updates/updates_page.rs
  - resource: crates/renderer/components/workflows/src/updates/release_sections.rs
  - resource: crates/renderer/components/workflows/src/updates/earlier_releases.rs
  - resource: crates/renderer/components/workflows/src/updates/baked_release_notes.rs
  - resource: crates/shared/domain/src/release.rs
  - resource: .github/workflows/release.yml
  - resource: scripts/release-assets.js
  - resource: scripts/verify-release-assets.js
  - resource: scripts/merge-mac-update-feeds.js
  - resource: scripts/patch-mac-update-info.js
  - resource: scripts/release-channels.js
  - resource: build/windowsSign.js
  - resource: build/verify-signed-team-id.js
---
# Deployment

**Releases come from the [desktop repo](https://github.com/Kangentic/kangentic), and this repository publishes none.** The Rust app can make
its own installer. Nobody whom a system trusts signs that one, and it never looks for an update. [Making a release](releasing.md) says how one of it is made there. `release.yml`
and `electron-builder.yml` belong to the releases of the Electron app. The second half of this page is about those.

## Making an installer

```bash
node scripts/port-chromium.mjs get
CEF_PATH=<folder> cargo run -p kangentic-app -- package
```

`package` takes libraries out of `node_modules`, so [install the packages of npm](../contributing/rust-app.md#from-a-clean-checkout-to-a-preview) before you run these. The first command
fetches Chromium and prints the folder for `CEF_PATH`. In PowerShell, run `$env:CEF_PATH = "<folder>"`, then the `cargo` command without the part before `cargo`. The installer is
written below `target/ship/bundle/`, and the command prints its path.

It builds the installer of the system it runs on (`crates/app/src/tooling/package.rs`): with Tauri's bundler an NSIS installer on
Windows and a dmg on macOS, and with `dpkg-deb` and `rpmbuild` a deb and an rpm on Linux. Then it opens the installer and compares every file in it with the list
in `crates/main/program/src/shipped.rs`, and fails on one that is missing, changed or too many. Without `--signed` it signs with nobody's name. It installs nothing. With `--signed` a server of Microsoft or Apple is asked for the time
([Who signs](../platforms/packaging-and-security.md#who-signs)). On macOS that leaves a zip beside the dmg, which an installed app updates itself with.

On Windows it adds Microsoft's C++ runtime and refuses to go on when the computer it runs on has none that is new enough. `--without-runtime`
builds all the same, for that computer only. What is in each package, and what its installer does, is in
[Packaging and security](../platforms/packaging-and-security.md).

On GitHub `rust-installers.yml` builds those of all three systems by hand, and one for users only from a commit on which every test passed. See
[The installers](../contributing/github-checks.md#the-installers).

## Updates

### Auto-Update Behavior

The rules of updating are in `crates/main/startup/src/updater/app_updater.rs`, the same as those of 0.74.0. The engine below them, which finds,
downloads and installs a version, is `crates/main/updates`. See [The update engine](#the-update-engine).

**A package from this repository never looks for an update.** The file `app-update.yml` in a package says where the releases are, and without it
the updater does not start. `package` writes it only for an app whose names have a repository (`updates` in `crates/main/program/identity.json`), and
the names of the port have none. Else such an app would fetch the one that people have. So its new version is installed by hand. The release
history of the Updates page works.

What follows is what an app with that file does:

**Finding a release.** The updater checks 5 seconds after the start, then every 15 minutes, and again when the computer wakes or unlocks and when the network comes back. A wake, an unlock or the network within a minute of the last check asks for none. Check for updates on the Updates page always checks. A found update downloads in the background. A later check that finds the version already downloaded changes nothing, so a blocked install stays blocked. The one exception is a full disk, which each check tries again. A download that fails twice puts the status back, so the next check tries again.

**What the user sees.** One status goes to every window: checking, downloading, ready, waiting, up to date, or blocked. The rail's Update item is always there, and its cloud is that status with no badge. A downloaded version raises one toast that stays, "A new update to Kangentic is available", with Restart to update, once per version (`lastSeenReleaseNotesVersion`). The button restarts at once. While it has to wait for agents it opens the Updates page, which shows the wait and Cancel, and after a Cancel the toast does not come back. A click beside the button opens that page too. Where installing asks for a password the button has a lock and the tip "Asks for your password", and the toast stays after the click, because a cancelled prompt leaves the app open. A newer version changes the toast in place, a blocked install closes it, and nothing toasts while the Updates page is open.

**The Updates page** has a card with the status, the version, the release date and one action: Restart to update (with a lock and "Asks for your password" where installing needs one), Cancel while it waits for agents, or Check for updates. Below are the release's notes in the changelog's sections and order (Breaking changes, Features, Fixes, Other), each with a count. A section longer than six lines shows five and Show N more. Earlier releases are closed rows. They come from GitHub's list of releases, asked once per run (`crates/main/startup/src/updater/release_history.rs`) and again only when a newer version appears. A failed load is not kept, so the next open of the page tries again. The Automatic updates switch in the header is the one of Settings > Behavior.

**Restart to update waits for agents that it would cut off.** The agents of tasks on this computer work on while the app is replaced, and the new version takes them over ([Agents work on through an update](../architecture/sessions/shutdown.md#agents-work-on-through-an-update)). They hold nothing up. With another agent working, such as one of a workflow or of a Design, the restart waits ("N agents are still working. Kangentic restarts when they finish.") and runs once every local agent is at a safe point and has stayed there for 3 seconds (`crates/main/startup/src/updater/restart_waiter.rs`). It counts again on each change of a session, on each task start's progress, and every 5 seconds, so a start that was given up cannot hold it. A session on an SSH host does not hold it, because a quit leaves those running. What does not work on ends with the core, and the next start resumes it. That also goes for an update that installs at a quit, as the window closes or as the app opens.

**Automatic updates** (`autoUpdate`, on by default). On: a quit installs on Windows and macOS, and so does closing the window when no agent runs or starts and no terminal runs, because the app would otherwise go on without a window for days. When the window is closed while an update is still downloaded, or macOS still unpacks it, the app ends as soon as that is done, unless a window is open again or an agent or a terminal runs. Off: it still checks and downloads, and installs only on Restart to update. Turning the setting on also takes in a version that was downloaded while it was off. The updater announces the package it has once more, and a quit installs it. The app never restarts by itself for an update. 0.74.0 did, after 15 minutes without input.

**An install as the app opens (Windows).** An end does not always install: the computer shuts down, or the app is killed. So a start that finds a downloaded update installs it first (`crates/main/updates/src/launch_install.rs`), before the window and the core. It asks the feed once and computes the hash and the signature of the package, with 4 seconds for all of that, and downloads nothing. While it looks, nothing shows. Then the installer's own window says "Updating Kangentic..." and opens the new version at its end.

- **Each version is tried once.** The try is in `update-install.json` before the installer starts, and a try that cannot be saved does not run. So an installer that fails costs one start that opens nothing. A quit or Restart to update can still install that version.
- **Nothing is installed while a part of the app runs.** After the window is closed the core can go on with the agents, and an installer would end them. Such a start opens the window again.
- **A feed that is offline, slow or already on a newer version opens the app** with no notice, and the normal check goes on from there.
- **Opening the app again while an installer runs** ends quietly for 2 minutes, because the installer ends each copy of the app it finds and the new version opens by itself. Only the installer of a quit opens nothing, so the start leaves the empty file `reopen-after-update` beside it ([Packaging](../platforms/packaging-and-security.md#in-the-place-of-the-electron-app-on-windows)). An installer that still runs after those 2 minutes hangs. The app opens then, and starts no second one.
- It is left out for a start that names a project or, with `--data-dir`, a data folder, in a build for developers, with Automatic updates off, and for a package that needs an administrator.

A start with no newer version on the disk reads the settings and that one small file for this. The second takes less than 0.1 ms.

**What began an install** is written to `update-install.json` in the data folder before it runs: `quit`, `restart` or `launch`, with the version. The next start can then say how people get their updates. The desktop app keeps the same file, so each of the two leaves alone what it does not know in it.

**After an update** the first start of a new version opens on the Updates page, however it was installed. The project, its windows and its agents come back underneath, and Escape, the rail's Projects, another page, the Command Terminal shortcut or opening a task leaves it. The version counts as seen when the user leaves the page (`lastWhatsNewShownVersion`, see [App config keys](../settings/app-config.md#top-level)), so a restart nobody watched opens on it again. A fresh install never does. Until the user leaves, or a check has answered, the header says Updated. Each earlier release newer than the version they came from is marked New to you, for the whole run. The board never shows ahead of the page. The running version's notes come from GitHub's list, or, when that cannot be read, from `RELEASE_NOTES.md`, which is compiled into the page (`crates/renderer/components/workflows/src/updates/baked_release_notes.rs`).

The sections that follow are failures that users of 0.74.0 met. The updater knows each of them.

### The update engine

A release has one set of files for this app and for the Electron app before it. So the engine reads the feeds that `electron-builder` writes, and
hands an installer the arguments that the Electron app hands it.

1. **It looks.** `app-update.yml` names a repository on GitHub or a folder on a server. The feed there is `latest.yml` on Windows,
   `latest-mac.yml` on macOS, and `latest-linux.yml` or `latest-linux-arm64.yml` on Linux. A version counts when it is higher than the running one
   and the system is new enough for it. Of the files it takes the one for this processor, and on Linux the deb for the [home folder](#linux-auto-update) or the kind of package that is installed. The file
   `package-type` beside the app names that kind.
2. **It downloads** into `<name>-updater/pending` in the user's folder for caches, which is where the Electron app downloads to. It goes through the
   proxy of the system. On Linux that is the one in the variables `HTTPS_PROXY`, `HTTP_PROXY`, `ALL_PROXY` and `NO_PROXY`. The proxy in the settings of a desktop is not read, and neither is one
   that a script names or that asks for a password. A file whose SHA-512 is not the one in the feed is deleted. One that is there from before is used again after its hash was
   computed again.
3. **It checks who signed it.** On Windows the installer needs a valid signature by the name that signed the running app. Names are compared, because a
   certificate of ours lasts three days. On macOS the new app has to satisfy the signing requirement of the running one. An app that nobody signed
   installs no update on either. On Linux no package is signed, and the hash is what is checked. macOS unpacks the package for that. With automatic
   updates off it does so at the click on Restart to update.
4. **It installs.** On Windows the installer starts with `--updated /S`, and with `--force-run` when the app comes back. On macOS a script
   waits until the app has ended, looks at the signature once more, swaps the two apps, puts the old one back when that fails, and opens the new one.
   Where a password was needed the new app belongs to the owner of the old one. An app that does not end within a minute is opened as it is. On Linux a version in the home folder needs no install, and the app only
   restarts. Any other one is installed by the package manager while the app runs, and then the app restarts. Nothing is downloaded while an update is installed.

An update does not begin while the system shuts down or signs the user out, because that would end an installer halfway.

### macOS read-only volumes

An app that cannot be written over cannot update. Starting it from the mounted dmg is the common way to end up there, and macOS
does the same to a quarantined app that runs from any folder. The status turns `blocked` and the page says "Move Kangentic to
Applications to keep it updated." It is one of the few failures the user is told about, because the app would stay on its version for ever and
say nothing. It is counted and never reported as a fault.

### A full disk

An update that the disk has no room for fails after it downloads. The status turns `blocked`, and the page says "Free up disk space
to install this update." This block ends by itself: each check that finds the same version tries again.

### macOS updates need an administrator

When the user cannot write to the app's folder, macOS asks for an administrator's password. The usual case is an app that an administrator put
into /Applications, run by another user. A Cancel says nothing, because the user just chose it. A refusal turns the
status `blocked`, because it would come back on every try. Such a Mac also counts as one that asks for a password, so Restart to update has the lock.

### macOS signature mismatch

macOS installs an update over a copy only when the update satisfies the signing requirement of the copy that runs. Every release signed by one team
does. A copy that somebody signed again does not, and then every download is refused. The app reads how the running copy is
signed (`crates/main/startup/src/updater/mac_signing.rs`, which has the Team ID it compares with). A copy that somebody changed turns the status `blocked`, and the page
links to the latest release. A copy with our signature is not blocked, because a fresh download would be the same one, and the release's signing is the suspect.

### Linux auto-update

**An update goes into the home folder and asks for no password.** The app downloads the deb on every system, an rpm system included, and unpacks it into a folder of its own beside the version that runs
(`crates/main/updates/src/home/unpack.rs`). Only then does the page say that the update is ready. Restart to update opens the installed package again, and that starts the new version. With automatic updates on, the next start
does so too. [Versions in the home folder on Linux](../platforms/packaging-and-security.md#versions-in-the-home-folder-on-linux) says how the package chooses.

- **`dpkg-deb` unpacks it,** and `tar` with `xz` where there is none. The app needs five times the size of the deb as free space, and asks for it first. A full disk blocks the update as [above](#a-full-disk).
- **The version gets its folder once all of it is there.** The package has to hold the version that the feed names, and a small program of it has to start, which fails in a home folder that runs no programs.
- **An unpack that was cut off is tried again** at the next check: after five minutes, by a signal, or when the computer was short of memory or files. The third time the version goes to the package manager.
- **Some versions go to the package manager.** One that asks for a newer package than is installed, one that cannot be unpacked, and one that never showed its board. Then the next points hold, and Restart to update has the lock.
  An rpm system has no use for the deb then, so it downloads the rpm at the next start of the app.
- **A version that this Linux is too old for goes nowhere.** `linux-base.json` names the glibc that the version needs. When the system has an older one, the app deletes what it unpacked, writes it into the log and shows nothing. It
  does not ask the package manager, which would want the password and then refuse. It tries that version again after its next start.

What the package manager installs, and every update of an app without `resources/linux-base.json`:

- **A system password prompt appears on install,** because the package manager always needs one. On a desktop with a polkit agent this is a normal dialog.
- **Nothing installs on quit.** A prompt that comes up as the window goes away is confusing, and can lose a race with the end of the sessions. The update waits until the user restarts.
- **A desktop with no graphical prompt installs from a terminal.** The updater runs `sudo -n true` to see whether `sudo` needs a password. If it does, the page says "No graphical password prompt, such as pkexec, is installed." with the command that installs the downloaded package and a Copy button (`crates/main/startup/src/updater/linux_command.rs`): `sudo apt install <file>` for a deb, or `dnf`, `zypper` or `yum` for an rpm. It finds the manager by its file in the system's folders. With no manager for the package, the page links the release.
- **A dismissed prompt is no fault.** Exit 126 and 127 of the prompt's program are counted and not reported.
- **An install that pacman owns never starts the updater.** An Arch package that repacks our deb looks like a deb. The updater reads `/var/lib/pacman/local` when it starts, and when a package named `kangentic` or `kangentic-*` has the running files, it stops, and the page says that this build does not update itself. It reads pacman's claim and not dpkg's absence on purpose: a wrong answer here changes nothing, and a wrong answer on a check for dpkg would end updates on every Debian and Ubuntu.

The updater of 0.74.0 fetches the feed over HTTPS and checks a Linux package against the SHA-512 in it. The rpm that `package` builds is not signed, and
from Fedora 45 on `rpm` installs it only with `--nosignature`.

### Rollback

Install the older version's installer over the newer one. From this app to the Electron app on Windows, uninstall this app first. On Linux `apt install`, `zypper install` and `rpm -U` refuse an older package, and
`dnf install` takes it. Use `sudo dpkg -i <file>.deb`, `sudo zypper install --oldpackage <file>.rpm` or `sudo rpm -Uvh --oldpackage <file>.rpm`. On Windows an update leaves files that the newer version had and the older one has not,
which does no harm. The databases need no step back, because the app changes no table ([Migrations](../database/migrations.md)). The
`npx kangentic@X.Y.Z` launcher takes the files of a release by their names, which a release of this app has too.

On Linux an older package drops every version in the home folder at its first start, so it opens itself. The npm launcher reads `state.json` there before it does anything:

- **A newer launcher only opens the app,** which updates itself. So `npx kangentic@latest` asks for no password. When the app gave an update up, the launcher installs the package.
- **An older one goes back.** When the package already is that version, the launcher leaves the empty file `discard` beside the versions, and the next start drops them. Else it installs the older package.
- **The launcher that ran last only opens the app,** because npx keeps it, and a second run must not take an update back. `--force` installs its version all the same.

`crates/main/updates/src/home/entry/launcher-cases.json` holds the cases in which the launcher and the package have to name the same version. The tests of both play it.

## What a release has to get right

The steps are those of `release.yml`, which releases the Electron app from the desktop repo, each with the reason it is there. None runs in this repository. Points 1 to 5 hold for the
[workflow of this app](releasing.md) too, but it makes its one draft after the builds, when all files are there.

1. **Notes come first.** `RELEASE_NOTES.md` is the one source for the update feed, the release's page on GitHub and the copy in the program, so all three read alike. Its headings are fixed (Breaking changes, Features, Fixes, Other), because the Updates page draws a section for each.
2. **Secrets are checked before anything builds.** A missing one that is found after the tag leaves a draft behind, or ships a Mac build that nobody notarized. v0.37.0 and v0.38.0 shipped with unreadable crash stacks that way, while every job said success.
3. **One draft, made before any build.** Every platform adds its files to it.
4. **Every platform builds on its own processor,** never across.
5. **The files are counted before the draft goes public,** and the notes go in with the same call, so no release is ever public and empty.
6. **Everything after that may fail without taking the release back:** the npm launcher, the web demo, the posters, Homebrew. The run goes red with the release live.
7. **The [smoke checklist](release-checklist.md)** is the only place where a real model answers. It does not hold a release up. What helps then is [Rollback](#rollback).

### Draft Releases Are Invisible to Auto-Updater

`electron-updater` only sees **published** releases. Draft releases are invisible to the auto-updater and to `npx kangentic`.

That invisibility is what made the v0.35.0 failure user-facing: the three platform jobs it had then each raced
to create their own draft for the same tag, the publish step resolved the tag to the Windows one,
and the macOS and Linux artifacts stayed on drafts nobody could download. Two things now prevent a
repeat. `create-draft-release` creates the single draft before any build starts, so every platform
job attaches to the same release. Then `scripts/verify-release-assets.js` runs before
`--draft=false` and fails the release unless the tag resolves to exactly one release object
carrying all 20 expected build assets, all fully uploaded, with a `latest-mac.yml` that lists both
macOS zips. A build that succeeds on every platform is not evidence that the release is complete;
only the asset check is.

v0.39.0 found the mirror image of that, a release for the tag that is already PUBLISHED and
missing assets. electron-builder's GitHub publisher uploads only into a draft: handed a published
release it logs `existing type not compatible with publishing type` and skips every artifact while
the build still exits 0. So `create-draft-release` decides between four states before any build
starts, rather than reusing whatever release it finds. No release for the tag creates the draft. An
existing draft is reused. A published release that still passes `scripts/verify-release-assets.js`
is left alone, which is what keeps an idempotent re-run of a finished release green. A published
release that does not pass fails the run in seconds with `::error::` lines naming the recovery,
instead of letting every platform build run and skip every upload.

### One macOS feed for both arches

Each macOS leg runs its own electron-builder, which writes a `latest-mac.yml` listing only that
leg's zip, and the second leg's upload deletes and replaces the first's on the release. Left
alone, whichever leg finished last would decide every Mac's updates: an Intel-only feed moves Apple
silicon Macs onto the Intel build under Rosetta, and an arm64-only feed leaves Intel Macs no zip.
`electron-updater`'s `MacUpdater` picks the zip whose URL names `arm64` on Apple silicon and the
other on Intel, so one feed listing both is right for both. `publish-release` builds it with
`scripts/merge-mac-update-feeds.js` before the minimumSystemVersion patch below. The script
downloads both arches' zip and dmg from the release and hashes them (sha512 in base64 and size,
the fields electron-builder writes), so the feed always describes the files a Mac downloads. The
version, release notes and release date come from whichever `latest-mac.yml` is on the release,
and the top-level `path` and `sha512` older clients read name the arm64 zip. Reading the release,
not anything the legs hand over, is what makes it hold on every re-run. Workflow artifacts do not
reliably carry across run attempts, and a re-run over a release that is already published rebuilds
binaries electron-builder never uploads. There the computed feed equals the published one and
nothing is uploaded, which was checked against v0.45.0's real files. The script fails, leaving a
draft, when a zip, a dmg or the feed is missing, or the feed names another version.
`scripts/verify-release-assets.js` then fails the release unless the feed lists every mac zip,
since a one-arch feed carries the right file name. `node scripts/merge-mac-update-feeds.js vX.Y.Z
--dry-run` prints the result without uploading.

Linux needs none of this: electron-updater reads `latest-linux.yml` on x64 and
`latest-linux-arm64.yml` on arm64, and each Linux leg writes its own.

### Macs below the minimum macOS are not offered the update

`electron-updater` skips an update only when `latest-mac.yml` carries `minimumSystemVersion`, and
electron-builder writes `mac.minimumSystemVersion` into `Info.plist` alone, never into the feed.
Without the field, a Mac on a macOS the new Electron dropped (Electron 44 dropped macOS 12)
downloads the update and macOS refuses to open the result. So `publish-release` runs
`scripts/patch-mac-update-info.js` before the asset check. It derives the floor from
`electron-builder.yml`, converts it to the Darwin version the updater compares against
`os.release()` (macOS 13 is `22.0.0`; the updater lets anything that is not full semver through),
replaces the draft's `latest-mac.yml` with `gh release upload --clobber`, and downloads it again to
prove the field landed. A failure leaves the release a draft. Those Macs stay on the last build
that runs on them. `node scripts/patch-mac-update-info.js vX.Y.Z --dry-run` prints the patched feed
for any release without uploading.

### Signing

| What | How 0.74.0 does it | Why |
|---|---|---|
| Windows | Azure Trusted Signing, through `build/windowsSign.js`. The job signs in with GitHub's OIDC token, so no secret can expire | The endpoint, the account and the profile are not secret. The federated credential names the job's environment exactly, so renaming the repository, the organization or that environment ends the sign-in |
| Windows, timestamp | Microsoft's timestamp server is named in the call | A Trusted Signing certificate lasts about three days. The timestamp keeps the signature good after that |
| macOS | A Developer ID certificate and notarization | macOS updates only signed apps. An unsigned one has to be allowed by hand on each install (see [Installation](../user-guide/installation.md#macos-gatekeeper)) |
| macOS, team | `build/verify-signed-team-id.js` compares the signed app's team with the one the app has | The app tells its own signature from another by it, so the two change together |

### The host program (SSH projects)

A project on another computer runs its agents through a small program that the app puts there (`crates/main/remote/host-program`). The app downloads the archive for that
computer's processor the first time it needs it, and refuses bytes whose SHA-256 is not the one in the manifest that its own installer has. So a release has to build both archives, for
Linux on x64 and arm64, **before** the installers, and put the manifest into each. `node scripts/port-host-asset.mjs` packs it for the computer it runs on. No
installer has a manifest yet, so its Add host says that the build has no host program. See [SSH remote](../platforms/ssh-remote.md).

The archive has to come out the same, byte for byte, when it is built again. Installers that are out already name the bytes of the first one.

### Install channels

These carry the released Electron app. None carries the Rust app, and what this section says about updating is what 0.74.0 does.

| Channel | Install command | Moved by | Lands |
|---------|-----------------|----------|-------|
| Homebrew | `brew install kangentic/tap/kangentic` | `bump-homebrew` commits to [Kangentic/homebrew-tap](https://github.com/Kangentic/homebrew-tap) | At once |
| winget | `winget install Kangentic.Kangentic` | The community [Dumplings](https://github.com/SpecterShell/Dumplings) bot opens a PR to `microsoft/winget-pkgs` | When the bot sees the release and that PR merges, usually within a day |

A package manager and the in-app updater can fight over one install, so each channel has a fixed answer:

| Channel | In-app updater | Why they do not fight |
|---------|----------------|-----------------------|
| Homebrew | On, and it is the update path | The cask sets `auto_updates true`, so `brew upgrade` leaves the app alone unless the installed copy is older, or `--greedy` is passed. The update replaces the app in place. |
| winget | On | An in-app update runs the same NSIS installer, which rewrites the `DisplayVersion` winget reads from Apps and Features on every install, so `winget upgrade` sees the version that is really there. |
| pacman | Off | pacman owns the files. See [Linux auto-update](#linux-auto-update). |

A stale channel therefore costs little. A new install starts a few versions back, and the app downloads the current version after its first launch and installs it as [Auto-Update Behavior](#auto-update-behavior) describes.

**How `bump-homebrew` fails.** Nothing lists it in `needs:`, so a failure cannot block the release. It carries no `continue-on-error`, which would hide the failure. The run goes red with the release live, and a missing secret fails inside the job, never in a preflight. Repeat just this job with `gh run rerun <runId> --job <jobId>`. That is the opposite of a draft that failed to publish, whose recovery is a full re-run: this job runs against a release that is already complete, and it is idempotent. `scripts/release-channels.js` prints which way it went on every run. It exits 0 when the tap already has this version, and leaves the cask alone when the tag is older than the tap or is not a plain `vX.Y.Z`, so a re-run of an old tag cannot move the tap back. SHA-256 comes from the `digest` the GitHub API reports for each asset, and a missing digest fails the job. `node scripts/release-channels.js homebrew vX.Y.Z --tap-dir <path> --dry-run` prints the cask for any release without writing it.

**Why a tap.** `homebrew/cask` takes a self-submission at 225 stars, 90 forks or 90 watchers, and this repo had 140, 24 and 3 when the tap was set up. Past that bar, submit the cask there, point the docs at it, and retire the tap.

**Why no winget job.** Opening a PR to `microsoft/winget-pkgs` needs a classic personal token on a user account. Fine-grained tokens cannot open it, and a GitHub App cannot be installed on Microsoft's repo. A job of ours would mean a machine account or a personal token in the release secrets, plus a credential to look after. Dumplings needs neither. It is a community project whose `Tasks` folder holds a task per app it watches, Cursor, Claude, Notion and Slack among them, and it opens the PR for each new release. We add one task to it and run nothing. It reads our release, so renaming the installer in `scripts/release-assets.js` means updating that task. Its work is not visible in our release run. If it stops, `winget install` serves an older build, which then updates itself in the app.

**Why no AUR job.** A community-maintained AUR package already exists under the only sensible name, and the AUR does not take a second package for one app, so a job of ours would have nowhere to push. New AUR accounts were also closed when this was decided. The app side works without us, as [Linux auto-update](#linux-auto-update) describes.

**Setting a channel up:**

1. **Homebrew.** Create the public repo `Kangentic/homebrew-tap`. Seed it with the current cask, since `actions/checkout` cannot check out an empty repo and the install command works only once a cask is there: run `node scripts/release-channels.js homebrew vX.Y.Z --tap-dir <clone>`, then commit and push. Turn on deploy keys for the org (Settings > Member privileges), which GitHub leaves off for a new org. Add a deploy key with write access to the tap and store the private half in the `KANGENTIC_HOMEBREW_TAP_DEPLOY_KEY` repository secret. A deploy key does not expire, so nothing needs rotating unless it leaks.
2. **winget's first version.** Submit it once by hand, because winget has no listing for a bot to update until then. It is three small YAML files under `manifests/k/Kangentic/Kangentic/<version>/`, written from any NSIS package such as `Bruno.Bruno`, checked with `winget validate --manifest <path>`, and opened as one PR from a personal fork that can be deleted once it merges. The installer entry is `nullsoft`, `user` scope, `x64`. Its `ProductCode` is the Uninstall key's GUID, because the app's `DisplayName` carries the version and winget needs the key to recognize the install across versions. This needs no token in the repo, and it is already done for 0.55.0.
3. **winget updates.** Add a `Tasks/Kangentic.Kangentic` task to Dumplings with a PR. A task is a `Config.yaml` and a `Script.ps1`, and `Tasks/watchexec.watchexec` there is a recent GitHub Releases example.

### Commit Conventions

All commits must use [Conventional Commits](https://www.conventionalcommits.org/) format. A husky commit-msg hook runs commitlint to enforce this. The config in `package.json` extends `@commitlint/config-conventional` with one change: footer lines have no length cap, because a `/code-review` commit carries its `Refuted:` and `Decisions:` ledger as one trailer-shaped line per item, and a later pass reads each item back from that one line. The commit skills (`/commit`, `/pull-request`, `/merge-pull-request`) write such messages from the diff.

The skills write the message to `.kangentic/COMMIT_MSG.tmp` and run `git commit -F` on it. After a compaction, Claude Code's Write tool refuses to overwrite a file it has not read, so a leftover file once committed under the previous commit's message. Two hooks stop that. `.husky/post-commit` deletes the file after every commit, so a failed Write leaves `git commit -F` nothing to read. The commit-msg hook also refuses a message identical to HEAD's. An amend that keeps HEAD's author date, a merge, and a cherry-pick being finished pass, and a rebase never runs the hook. An amend with `--reset-author` or `--date` is refused, so reword it or pass `--no-verify`.

Common prefixes: `feat:`, `fix:`, `refactor:`, `chore:`, `docs:`, `test:`, `perf:`, `ci:`, `build:`. Add `!` after the type for breaking changes (e.g., `feat!:`).

### GitHub Actions Workflows

`rust-ci.yml` checks the Rust app for each pull request ([checks on GitHub](../contributing/github-checks.md)). The others are the Electron app's, and in this
repository they start only by hand or from another workflow. The workflows that the desktop repo runs on a schedule are in
[Scheduled checks](scheduled-checks.md). `release.yml` is described above, and each other file says at its top what it proves and why.
