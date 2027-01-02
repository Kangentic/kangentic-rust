---
type: Reference
title: Packaging and security
description: "What an installer of the Rust app holds and where each file comes from, how the package command compares the finished installer with that list, the C++ runtime on Windows, what the installer of each system does, the Linux deb and rpm dependencies, the auto-update platform guard, and what keeps a page of the app apart from the system."
tags: [packaging, installer, linux, auto-update, security]
sources:
  - resource: crates/main/program/src/shipped.rs
  - resource: crates/main/program/identity.json
    title: The names of the app, those of this repo and those of a release
  - resource: crates/main/program/src/identity.rs
  - resource: crates/app/src/tooling/package.rs
  - resource: crates/app/src/tooling/package/libraries.rs
  - resource: crates/app/src/tooling/package/linux.rs
  - resource: crates/app/src/tooling/package/chromium.rs
  - resource: crates/app/src/tooling/package/windows.rs
  - resource: crates/app/src/tooling/package/signing.rs
  - resource: scripts/port-sign-windows.mjs
  - resource: scripts/port-sign-mac.mjs
  - resource: scripts/port-check-signed.mjs
  - resource: crates/app/tauri.conf.json
  - resource: crates/app/tauri.linux.conf.json
  - resource: crates/app/src/tooling/package/oldest_system.rs
    title: The oldest Linux a package runs on
  - resource: scripts/port-box/refuse.sh
  - resource: crates/app/tauri.macos.conf.json
  - resource: crates/app/installer/
  - resource: crates/main/startup/src/updater.rs
  - resource: crates/main/updates/src/home/entry.rs
  - resource: crates/main/updates/src/home/install.rs
  - resource: crates/main/updates/src/home/record.rs
  - resource: crates/main/core/src/startup/home_install.rs
---
# Packaging and security

`cargo run -p kangentic-app -- package` builds the installer of the system it runs on ([Deployment](../releases/deployment.md#making-an-installer)).
The screens, the texts of every language, the sounds and SQLite are inside the program. Everything else is a file beside it.

## Native Modules

`list` in `crates/main/program/src/shipped.rs` is the only list of the files beside the program. One more file is one more line there.

| Files | Systems | Where they come from |
|--------|---------|----------------------|
| `agent-hook` | All | Built in this workspace. The agent CLIs start it for their hooks, the status line and the tool relay. It replaces the bridge scripts of 0.74.0, so a hook needs no Node. On Windows the hooks run a copy in `agent-hooks/` of the data folder, which an update does not touch. |
| The two plugins for OpenCode, in `plugins/opencode/` | All | The checkout. OpenCode loads a plugin as JavaScript. |
| `artifact-viewer/` | All | Built by the command: the page that shows an artifact in the user's own browser. |
| `speech/`: sherpa-onnx and its ONNX Runtime | All | The npm package `sherpa-onnx-<system>-<processor>` ([Dictation](../architecture/dictation.md)). |
| `search/`: ONNX Runtime, on Windows with `DirectML.dll` | All but a Mac with Intel, for which `onnxruntime-node` has none | The npm package `onnxruntime-node` ([Knowledge Graph](../architecture/knowledge-graph.md)). |
| `conpty/`: `conpty.dll` and `OpenConsole.exe` | Windows | Microsoft's newer console, out of `node-pty`. The two are a pair, and a test knows their hashes. Without them the terminals keep the console of Windows. |
| `spawn-helper` | macOS | Compiled by the command from the original's own source. |
| `chromium/`: the program with Chromium, and Chromium itself | Windows, Linux | [The browser of the window](chromium.md). Built in this workspace, and the Chromium Embedded Framework in the folder that `CEF_PATH` names. It is some 130 MB of a Windows installer. On macOS it is a framework inside the app. `CREDITS.html` has the licenses of all that is in Chromium: in this folder, and among the resources of the app on macOS. |
| `icon.ico`, `icon.png`, `LICENSE`, `THIRD-PARTY-NOTICES.txt` | All | The checkout. `cargo tools notices` writes the last one. |

The npm packages are taken as files. No JavaScript of them runs, and only the two OpenCode plugins are JavaScript that ships. The models for dictation and search
are downloaded when a person picks one.

On Windows the files lie beside the program, on macOS in `Contents/Resources`, and on Linux in `/usr/lib/<product>`, with the program among them. There `/usr/bin/<command>` is a link to the program, and so is
`/opt/<product>/<command>`, where the Electron app has its own.

### The installer is opened and compared

The command finds what is missing before it builds the screens, which takes minutes. When the bundler is done it opens the installer
(7-Zip, `dpkg-deb`, `rpm2archive` or `hdiutil`) and compares every file with the list by its hash. It fails on a file that is missing, that is
another one, or that nobody listed. On macOS and Linux a program that lost the right to run counts as another file, and a deb or rpm fails when `chrome-sandbox` does not run as root in it. That last check is why it opens the
installer at all: 0.38.0 and 0.39.0 shipped without two packages that the search needs, and every build had been green.

### The C++ runtime on Windows

ONNX Runtime asks for Microsoft's C++ runtime, which a computer may not have. A build machine always has it, so a try there proves nothing. The command
puts the runtime beside each library that asks for it, reads out of every program and library what it asks for, and fails when something is neither there nor a
part of Windows (`crates/app/src/tooling/package/libraries.rs`). Dictation and the search worker open their library so that Windows looks beside it first. So a copy
that is older than the library's own tools is worse than none, and the command refuses it. The app's own program and `agent-hook` carry the runtime inside. More is in
[Windows](windows.md#the-msvc-runtime-beside-onnxruntime).

## Packaging

Tauri's bundler makes the installers of Windows and macOS from `crates/app/tauri.conf.json` and the file of each system beside it. The deb and the rpm are made by the command itself with
`dpkg-deb` and `rpmbuild` (`crates/app/src/tooling/package/linux.rs`), because Tauri's bundler puts WebKitGTK among the dependencies of every package. The program is built with the profile `ship` of the root
`Cargo.toml`, whose first start is some 300 ms shorter than that of `release`.

| Platform | Format | What its installer does |
|----------|--------|---------|
| Windows | NSIS installer | Installs for the user alone, with no pages, and opens the app at the end. It asks only when the app still runs. It downloads nothing. |
| macOS | DMG | macOS 13 or newer, with the hardened runtime and the four rights of `crates/app/installer/entitlements.plist`. |
| Linux | deb, rpm | Runs one short script after the files are there. It puts the link in `/usr/bin` back, which the removal script of the Electron app takes away. `chrome-sandbox` lies in the package as root's file that runs as root, which Chromium needs to shut its pages in. |

**Nobody whom a system trusts signs an installer that this repository gives out.** Without `--signed` an app on a Mac gets a signature that counts on that Mac alone,
because an app with parts of Chromium does not start without one.

### Who signs

`package --signed` signs every program and library. The names of the app decide who does. Those of a release take the accounts that sign 0.74.0, and such a build is
refused without `--signed`. Nobody signs a package of Linux, as nobody signs one of 0.74.0. The names of this repository take a certificate that a computer of GitHub makes for a trial and that nobody else trusts.

- **On Windows** `scripts/port-sign-windows.mjs` signs the files beside the program first. Then Tauri's bundler calls it for the program, the uninstaller, the parts of
  the installer and the installer itself. A library that Microsoft signed keeps its signature.
- **On macOS** `scripts/port-sign-mac.mjs` signs the files beside the program, and after the bundler all of the app, from the inside out: each library, the helper apps
  of Chromium, its framework, and the app last. Each part keeps its rights, and the script stops when the app has lost one. Every helper app may compile scripts (`allow-jit`), because Chromium runs its pages in the plain one, and without that right the window stays empty. The bundler could sign the app too, but it leaves out the files beside the program, asks for no timestamp, and goes on
  without a word when nobody set the account of Apple. From the signed app the script makes the zip that an update takes, and the dmg once more. For a release it has
  Apple look at the app and at the dmg, and puts Apple's ticket on both.

At the end `scripts/port-check-signed.mjs` reads the signature of the installer and of every file in it. It fails on a file without a valid one, on one
without a timestamp and on a signer that is neither we nor, on Windows, Microsoft. The signature has to lie in the file: one from the catalog of the Windows it runs on says nothing of another computer. A timestamp keeps a signature good after its certificate has ended, which for ours on Windows is
after three days. On macOS it also fails on a program without the hardened runtime and on another team than ours.

0.74.0 was one archive (`app.asar`) with an unpacked half for native modules. Here there is none, and no list of unpacked files.

### The names

`crates/main/program/identity.json` has every name that a system knows the app by, in two sets: the product, the app ID, the publisher, the command, the ID under which
Windows lists the Electron app, and the Apple team. Every build in this repo has the set `port`: the product `KangenticPort` and the command `kangentic-port`. The set `released` is that of 0.74.0.
An installer with it takes the place of the app that people have, so `crates/main/program/build.rs` refuses it everywhere but in the release workflow of the desktop repo.

### In the place of the Electron app on Windows

The app installs to `%LOCALAPPDATA%\Programs\<command>`, where the Electron app is. When that one is there, the installer (`crates/app/installer/one-click.nsh`) takes its place:

1. It stops when another installer of the app is open, and shows that one. The installer of 0.74.0 counts too, because both take the same lock.
2. It waits up to half a minute until the app that started it has ended, and then ends every program that still runs from the folder.
3. It waits up to half a minute until each program and library there can be written, and each file in the folders that the app makes. When somebody else keeps one locked, it
   stops, and nothing has changed.
4. It has the uninstaller of 0.74.0 remove that app, called as the installer of 0.74.0 calls it. The data stays. When that fails, everything is put back and the installer stops.
5. It keeps the shortcuts, which lead to a program of the same name. One that the person took away stays away.
6. It gives all Windows app containers (`ALL APPLICATION PACKAGES`) the right to read the folder, as the installer of 0.74.0 does. Chromium shows no page when a folder has such a right for one
   container and none for all. An installation goes on when Windows does not take it.

**It ends no program of somebody else.** Installer and uninstaller look at what each process runs, and end only one whose program lies in the folder of the app, or in
`chromium` or `conpty` there (`crates/app/installer/end-programs.nsh`). That takes the place of Tauri's own check. Tauri's asks the Restart Manager of Windows, which
ends whatever has a file of the app open, such as a scanner or a backup. The terminal host and the hook program run from copies in the data folder, so an update leaves the agents at work
([Agents work on through an update](../architecture/sessions/shutdown.md#agents-work-on-through-an-update)).

An update starts it with `--updated /S`, and with `--force-run` when the app has to open again. Those are the words of the Electron app. This app, and that one from 0.77.0 on, also install while
somebody opens them, without `/S`. Then the window of the installer says "Updating Kangentic..." in the language of Windows, for each language the app has.

Somebody may open the app while the installer of a quit still runs. The app then writes the empty file `reopen-after-update` beside the installer and ends. The installer
deletes that file at its end and opens the new app. With `--force-run` it opens the app once, whether the file is there or not.

**The way back is not another install on top.** The installer of the Electron app does not know this app and would leave it listed in Windows. So remove this app first and
install the Electron app then. The data stays through both.

The uninstaller has a box "Delete the application data", which comes with Tauri. The app keeps no data in the folders it deletes, so the data stays either way.
`node scripts/port-moves/watched.mjs` plays all of this on a computer of GitHub ([The installers](../contributing/github-checks.md#the-installers)).

### In the place of the Electron app on Linux

The package replaces that of the Electron app, and its links in `/usr/bin` and `/opt/<product>` lead to this program.

- **Nothing but the link lies in `/opt/<product>` of the deb.** From 0.77.0 on the Electron app looks in a downloaded deb for `opt/<product>/resources/linux-base.json`. With that file it would
  unpack this app into the home folder and keep its own package. Without it, it asks for the password and has the package manager install the deb.
- **The deb is packed with xz.** Every `dpkg` reads that. 0.77.0 also opens the deb on a system without `dpkg`, and there it looks for `data.tar.xz` alone.
- **Its copies in the home folder go,** as [every old version there](#versions-in-the-home-folder-on-linux). The prune waits a minute because a hook of an agent can lead through that folder until the agent has started
  again. A project that is not opened keeps such a hook until its next agent starts.
- **A sandbox helper that is gone is not asked for.** 0.77.0 names its helper in `CHROME_DEVEL_SANDBOX`, and the app it opens after an update inherits that. When the file is missing, Chromium
  is started without the variable and takes the `chrome-sandbox` beside it.

### Versions in the home folder on Linux

An update is unpacked into `~/.local/share/<command>/versions`, or below `XDG_DATA_HOME`, and runs from there ([Linux auto-update](../releases/deployment.md#linux-auto-update)). No password is needed for that. The installed package stays the way in:
it starts the newest version that works, and is called the base here.

- **Only a package with `resources/linux-base.json` is a base.** The file says by a revision number what the package can start. A checkout has none, so it never touches that folder.
- **The base names its own `chrome-sandbox`** to the version in `CHROME_DEVEL_SANDBOX`. Ubuntu since 23.10 lets no program shut its pages in by itself, and a copy in the home folder cannot have a helper that runs
  as root. No agent, terminal or other program that the core starts gets that variable (`crates/main/agent/common/src/shared/child_env.rs`). What the system opens for a link or a file still gets it, as in the Electron app.
- **A core that runs decides first.** It goes on with the agents after its window was closed, and a window of another version would end it. So the app opens with the version of that core.
- **Else `state.json` decides.** The base writes each start down before it starts the version, and the version says when its board can be used. One that ends before that gives way to the one before it in the same
  start. After three starts without a board it is never tried again. With automatic updates off, only a version that has run or was chosen starts.
- **A version opens the app again through the base,** after an update and after every other restart, because a version cannot name the helper itself.
- **Agents get paths through the link `current`.** It lies beside the versions and leads to the one that runs, or to the folder of the base. An agent may keep the path of [`agent-hook`](../integrations/agents/bridge-scripts.md) in a file of the
  project, and that has to work after the version is deleted (`crates/main/updates/src/home/current.rs`).
- **The versions belong to one package.** After an update or a downgrade of it through the package manager, all of them are forgotten.
- **A minute after the board can be used, old ones are deleted.** The running one stays, the last one that worked, one that waits for its first start, and each one that a program still runs from. The
  record forgets a version before its folder goes, so none that is half gone is started.

The code of the entry (`crates/main/updates/src/home/entry.rs`) stays in the installed package while newer versions come and go. So the form of `state.json`, and how a version is started, are a promise to every later
release. 0.77.0 wrote the same file, and what this app does not know in it is written back as it was.

## Linux System Dependencies

`crates/app/tauri.linux.conf.json` has them for both packages. They are what GTK and [Chromium](chromium.md) load.

- **The deb names packages,** with both names where Ubuntu 24.04 renamed one (`libasound2t64 | libasound2`).
- **A package needs about the C library of its build.** One built on Ubuntu 22.04, which has glibc 2.35, needs 2.34. It runs on RHEL 9 and its rebuilds, on Debian 12 and on
  everything newer. One built on Ubuntu 24.04 needs glibc 2.38 and runs on none of these. `node scripts/port-box.mjs package` builds on Ubuntu 22.04. The one function that asked
  for 2.35 is in the program itself (`crates/app/src/own_hypot.rs`).
- **A system that is too old refuses both packages.** `package` reads what each program and library in the package asks of glibc and of the C++ library
  (`crates/app/src/tooling/package/oldest_system.rs`), and nobody writes that down by hand. The deb has it as `Pre-Depends`, so `dpkg -i` refuses before it touches the version that is there. Under
  `Depends` the steps of an update would overwrite that version and then remove it. The rpm asks for each library of glibc by itself, because the `libc.so.6` of RHEL 9 says that it has
  2.35 and its `libm.so.6` has only 2.34. The last way to install an rpm, `rpm -Uvh --nodeps`, asks for nothing. The app takes it only where `zypper`, `dnf` and `yum` are missing.
- **The npm launcher refuses too,** before it downloads. It has the number for itself. `node scripts/port-box.mjs refuse` fails when the packages ask for another one, and tries them on Ubuntu 20.04 and AlmaLinux 8.
- **The rpm names the libraries themselves** (`libnss3.so()(64bit)`), because the names of packages differ between Fedora and openSUSE, and every rpm says by itself which
  libraries it has. `.claude/rules/linux-package-dependencies.md` has the rule.

Neither package depends on a font. The interface in Chinese, Japanese or Korean needs a CJK font on the system. The Ubuntu desktop installs one. A
minimal install or a container may have none, and then that text shows as empty boxes. The app names no font for its interface, so the browser picks the CJK font by the page's
`<html lang>` ([Display language and i18n](../architecture/i18n.md)).

## Auto-Update Platform Guard

The updater (`crates/main/startup/src/updater.rs`) names no platform in its guard. It stops in three cases: a development build, a package without the file that names its
feed, and an install that pacman owns, whose updates come through pacman ([Linux auto-update](../releases/deployment.md#linux-auto-update)). A package
from this repository has no such file ([Deployment](../releases/deployment.md#auto-update-behavior)). Each Linux package says in `package-type` whether it is a deb or an rpm,
because an update has to be of the same kind.

What differs by system is told by the error and not by the system. On Linux a password prompt that somebody dismissed is no fault, and an install without a package manager never
updates. The updater of 0.74.0 opens the new app on a Mac through a program inside it, `Contents/Frameworks/Squirrel.framework/Resources/ShipIt`, which was its own helper. So the signer puts a small script there.
On macOS an app on a read-only volume never updates, and neither does a copy that somebody signed again after the download. See
[macOS read-only volumes](../releases/deployment.md#macos-read-only-volumes) and [macOS signature mismatch](../releases/deployment.md#macos-signature-mismatch).

## What a page may do

0.74.0 set nine fuses in the Electron program, so that nobody could use it as a Node program or swap the code in its archive. The Rust app has no Node, no such archive
and no fuses. What is left to keep apart is a page and the system:

- **The app's own page has no way to the system but the core's messages.** They are the table in `crates/shared/window-api/src/messages/table.rs`, and the
  core checks what each one asks.
- **A page in the Browser pane gets none of them.** It is another view with a cookie jar for each task ([Browser pane](../architecture/embedded-browser/browser-pane.md)).
- **The tools for developers are a feature of the build.** A build for users has no inspection server in it (`.claude/rules/rust-dev-tools.md`).
