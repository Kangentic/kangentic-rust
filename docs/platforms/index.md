# Platforms

## Shells, paths and environment

* [Shells and paths](shells-and-paths.md) - Shell detection order per OS, how adapt_command_for_shell and quote_arg quote for PowerShell, cmd, bash, fish, nushell and WSL, npm .cmd shim launching, Windows cwd fixups, WSL interop limits and agent CLIs installed in a WSL distro (paths, WSLENV, the hook transport, which agents run there), PTY environment stripping (CLAUDE_CODE_*, NO_COLOR, TERM), and config directory locations.

## Packaging

* [Packaging and security](packaging-and-security.md) - What an installer of the Rust app holds and where each file comes from, how the package command compares the finished installer with that list, the C++ runtime on Windows, what the installer of each system does, the Linux deb and rpm dependencies, the auto-update platform guard, and what keeps a page of the app apart from the system.

## Per-OS behavior

* [The browser of the window](chromium.md) - The ready-made Chromium that draws the app and its Browser panes on Windows, Linux and in a package for macOS: which program holds it, how a page gets its files and speaks with the app without a port, the profile of the app's own pages, its sandbox, how it ends and starts again, where a checkout has it, and what it cannot play.
* [Windows](windows.md) - Windows-only behavior: the title bar and the upper edge that lie over the page, the taskbar identity, the variable Chromium uses to reach its crash handler and why children start without it, the newer console the app ships and what Windows 10's own sends for a clear and the alt screen, the node a bash profile adds, the MSVC runtime shipped beside onnxruntime, core.longpaths for worktrees, and why MAX_PATH rarely binds and where it does (ninja, CMake).
* [macOS](macos.md) - macOS-only behavior: the hidden title bar and traffic lights, the App Nap opt-out held while an agent works, the hardened runtime rights and the unsigned package, the two helpers that start terminals and shells, and the 1024-byte limit on a line typed into a shell that is still starting.
* [Linux](linux.md) - Linux-only behavior of the window: why it is one of X11 on Wayland too and what lies over the title bar, which page has the keyboard, why a side button of the mouse goes back once, how files dragged from another program reach a page, message boxes, what the browser asks of the keyring, and what its processes are called.

## Power

* [Stay awake](stay-awake.md) - How Stay awake keeps the computer from idle-sleeping while any agent session runs - the rule (task, Command Terminal and workflow agents, local or SSH, battery or not), the per-OS mechanism (a system-required power request on Windows, a NoIdleSleepAssertion on macOS, a desktop service over D-Bus on Linux), what each OS lists, which Linux desktops honor it, what still sleeps the computer, and how it relates to macOS App Nap.

## Remote machines

* [SSH remote hosts](ssh-remote.md) - Running agents on a Linux host over SSH: the trust model, adding a host without a terminal (fingerprint, password once, key file, SSH config), the program the app installs on the host (no installer carries it yet), how it is built and how a newer app replaces it once the host's agents are between turns, how a drop, a quit and a restart behave, how a remote project differs from a local one, how a dev server's port reaches this computer, which agents run there, and the known limits.

## Failure recovery

* [GPU process failures](gpu-failures.md) - What happens in the Rust app when the graphics process of its browser dies, why the core and the agents go on, how the setting graphicsAccelerationEnabled draws without the card on each system, when a terminal goes without WebGL, and what 0.74.0 taught about Chromium's fallback ladder and why --disable-gpu alone does not help.
