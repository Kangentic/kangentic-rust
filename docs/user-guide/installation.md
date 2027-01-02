---
type: Guide
title: Installation
description: Installing the app from an installer you build yourself (NSIS, DMG, deb, rpm), since it has no release yet, with the prerequisites, the Intel Mac Knowledge Graph gap, SmartScreen, macOS Gatekeeper, running from source, uninstalling, and KANGENTIC_DATA_DIR.
tags: [install, packaging, uninstall]
sources:
  - resource: crates/app/src/tooling/package.rs
  - resource: crates/app/tauri.conf.json
  - resource: crates/app/tauri.linux.conf.json
  - resource: crates/app/tauri.macos.conf.json
  - resource: crates/app/installer/
  - resource: crates/main/config/src/config/paths.rs
    title: Where the data folder is
  - resource: crates/main/program/src/place.rs
    title: KANGENTIC_DATA_DIR
  - resource: crates/shared/domain/src/git.rs
    title: The oldest Git for worktrees
---
# Installation

**The app has no release yet.** You build the installer yourself, on the system it is for.
`npx kangentic`, Homebrew, winget and the downloads on GitHub install the Electron app, and
none of them knows this one. [Deployment](../releases/deployment.md) has what a release needs.

**An installed build is for looking at the app today.** Until this app replaces 0.74.0 it starts no agent and no terminal,
and opens only projects in the `test-projects` folder of its data folder. Agents run in a preview on Windows, see
[Agents and terminals in a preview](../contributing/rust-app.md#agents-and-terminals-in-a-preview).

## Prerequisites

- **At least one agent CLI**, such as Claude Code, Codex CLI, or Gemini CLI, installed, signed in, and on your PATH. The app opens without one but needs one to run tasks. See [supported agents](../../README.md#supported-agents).
- **Git 2.26 or later** for worktrees. Run `git --version` to check.
- **Windows 10 or 11.** The installer brings all that the app needs.
- **macOS 13 (Ventura) or later.** So far the package has been installed, updated and started only by a script, on GitHub's Macs with macOS 15 and Apple silicon.
- **Linux:** glibc 2.34 or later, as in Ubuntu 22.04, Debian 12 and RHEL 9. An older system refuses the package. Run `ldd --version` to check. A package that you build on a newer system needs that system's version. The command is `kangentic-port`. A desktop with Wayland needs XWayland.

The app needs no Node.js, and neither do the hooks it gives your agents. Some agent CLIs need Node themselves.

## Build and install

```bash
cargo run -p kangentic-app -- package
```

This makes the installer of the system you run it on. The build needs Rust, the two tools that build the
screens, and `npm install` run once in the checkout, so it needs Node.js where the app does not. The steps are in
[Working on the Rust app](../contributing/rust-app.md#from-a-clean-checkout-to-a-preview) and
[Packaging and security](../platforms/packaging-and-security.md).

| Platform | Installer | Notes |
|----------|-----------|-------|
| Windows | `.exe` (NSIS) | Installs for your user alone. |
| macOS | `.dmg` | Drag to Applications. On an Intel Mac the Knowledge Graph is unavailable, see [below](#intel-macs). |
| Debian, Ubuntu | `.deb` | `sudo apt install ./<file>.deb` |
| Fedora, RHEL | `.rpm` | `sudo dnf install ./<file>.rpm` |
| openSUSE | `.rpm` | `sudo zypper install ./<file>.rpm` |

**An app built from this repository does not update itself.** To move to a newer version, install it over the old one.
The Updates page shows the release history.

### Windows

1. Run the `.exe`. It shows no pages. It asks only when the app is still running, and opens the app at the end.
2. The installer is not signed. If Windows SmartScreen warns about an unrecognized app, click **More info** then **Run anyway**.

### macOS

Open the `.dmg` and drag the app to your Applications folder. The build is signed for the Mac that made
it and for no other.

#### Intel Macs

Everything works on an Intel Mac except the Knowledge Graph. Its local model runs on
onnxruntime, which ships no Intel macOS build, so Settings > Knowledge Graph shows the feature as
unavailable and the app never downloads the model. The index and Quick Find still search your
conversations, tasks and commits by keyword.

#### macOS Gatekeeper

A build you made yourself is not notarized, and macOS blocks it on another Mac:

1. Open **System Settings > Privacy & Security**.
2. Scroll to the bottom. You'll see a message about the app being blocked.
3. Click **Open Anyway**.

### Linux

`apt install` and `dnf install` resolve and fetch missing dependencies automatically. `dpkg -i`
and `rpm -i` do not: a missing library fails with a dependency error instead of being installed.

### WSL Note

If you use WSL, install the **Windows** version. It runs as a Windows app and can use WSL shells for agent sessions. Do not install the Linux version inside WSL. An agent CLI installed inside a distro runs there when you set its path in Settings > Agent to the distro path, such as `\\wsl.localhost\Ubuntu\home\dev\.local\bin\claude`. Which agents support that is listed in [WSL Support](../platforms/shells-and-paths.md#wsl-support).

## From Source

[Working on the Rust app](../contributing/rust-app.md) has the tools, the commands and live updates.

## Troubleshooting

### Agent CLI not found

Kangentic finds each agent CLI on your PATH and offers only the ones it finds. Check that the CLI you want answers its version command:

```bash
claude --version
codex --version
```

If the CLI is installed somewhere PATH does not reach, set its location in **Settings > Agent > CLI path**.

### macOS "app is damaged" error

If you see "app is damaged and can't be opened", the quarantine attribute needs to be removed:

```bash
xattr -cr /Applications/<app>.app
```

## Uninstall

- **Windows:** open **Settings > Apps > Installed apps**, find the app and click **Uninstall**.
- **macOS:** drag the app from Applications to the Trash.
- **Linux:** remove the package with `apt`, `dnf` or `zypper`. Updates lie in your home folder, so delete `~/.local/share/<command>/` too, where `<command>` is what you type to start the app.

To go back to the Electron app on Windows, uninstall this one first. The installer of the Electron app does not remove it.

Your data stays. To remove it too, delete the app's data folder. **Do not delete a folder of the table below for that:** until this
app replaces 0.74.0, those hold the data of 0.74.0. [Data, and what the app refuses](../contributing/rust-app.md#data-and-what-the-app-refuses)
names this app's own.

## Custom Data Directory

0.74.0 stores its global database, its settings and the projects' databases in:

| Platform | Default path |
|----------|-------------|
| Windows | `%APPDATA%\kangentic\` |
| macOS | `~/Library/Application Support/kangentic/` |
| Linux | `$XDG_CONFIG_HOME/kangentic/`, or `~/.config/kangentic/` |

Until this app replaces 0.74.0 it keeps out of that folder and uses one of its own
([Data, and what the app refuses](../contributing/rust-app.md#data-and-what-the-app-refuses)).

To use another location, set the `KANGENTIC_DATA_DIR` environment variable before you start the app.
For one start only, give the app `--data-dir=<folder>`. The variable goes before it.
