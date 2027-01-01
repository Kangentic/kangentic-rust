---
name: cross-platform
description: Cross-platform pitfalls of the Rust app for shell handling, paths, processes and file operations
---

# Cross-platform pitfalls

Windows, macOS and Linux get the same app. This is what differs under it, and where the Rust code deals with it.
Read it before you touch a shell, a path, a process, a terminal or the removal of files.

There is no second computer. A Windows rule is tested on Linux and the other way round, because of the first rule
here.

## The platform is an argument

A function takes a `Platform` (`crates/main/agent/common/src/platform.rs`) and never asks for the running one. So one
test tells all three stories, and the recordings hold them too.

- `cfg!(windows)`, `#[cfg(windows)]` and `std::env::consts::OS` belong in the thin type that calls the system, and
  where the app starts and picks its `Platform`.
- `#[cfg(windows)]` code does not compile in the container. `#[cfg(unix)]` code does not compile here. Keep those
  modules small, and name in your report what you could not run.
- **`std::path::Path` follows the running system.** On Linux `\` is a letter of a name, so `Path::new(r"C:\a\b")`
  has no parent there. For a path that may come from Windows, call `to_forward_slash` first and split the text, or
  use the functions of `crates/main/agent/common/src/shared/paths.rs`.
- `Path::canonicalize` answers with `\\?\C:\...` on Windows. Never show, save or compare that.

## Shells

`available_shells` and `default_shell` in `crates/main/pty/lifecycle/src/spawn/shell_resolver.rs`:

| System | Order |
|--------|-------|
| Windows | PowerShell 7, PowerShell 5, Git Bash, cmd, then each WSL distro. Docker's own are left out |
| macOS | zsh, bash, fish, nushell, sh |
| Linux | bash, zsh, fish, dash, nushell, ksh, sh |

On macOS and Linux `$SHELL` comes first for the default.

| Shell | What it needs | Where |
|-------|---------------|-------|
| PowerShell | `& ` before the command | `adapt_command_for_shell` |
| nushell | `^` before a quoted command, no `--login` | `adapt_command_for_shell`, `resolve_shell_args` |
| fish | no `--login`, and `FISH_START_ARGS`. Without them fish 4.1 waits 10 s for an answer | `resolve_shell_args` |
| WSL | `wsl.exe` and its arguments apart. The command is typed in later, its program as `/mnt/c/...` | `resolve_shell_args`, `convert_windows_exe_path` |
| Git Bash | the program as `/c/...` | `convert_windows_exe_path` |
| cmd | cannot start in a network folder, so `pushd` is typed first | `resolve_spawn_cwd` |

Ask `is_powershell_shell`, `is_cmd_shell`, `is_fish_shell`, `is_nushell_shell` or `is_unix_like_shell` of
`shared-domain`. Never compare the name yourself.

**A long command goes through a file.** A terminal on macOS and Linux keeps about 1000 bytes of a line typed while
its shell starts, and cmd refuses more than 8190 characters. `typed_launch.rs` writes the file.
`crates/main/pty/lifecycle/tests/typed_launch_round_trip.rs` proves it with real shells.

## Quoting

`quote_arg` and `quote_multiline_arg` in `paths.rs`. **The target shell decides, not the system:**

- bash, zsh, WSL: single quotes, `'` as `'\''`.
- PowerShell: double quotes, with a backtick before `$` and a backtick. A bare `--` is written `"--"`, or
  PowerShell eats it before a `.ps1`.
- cmd: double quotes, and `%` as `"^%"`, or cmd puts a variable there.
- fish and nushell have their own.
- A prompt keeps its lines in every shell but cmd, where it becomes one line.

`sanitize_for_pty` makes a text one line. A line end typed into a terminal is Enter. Use it for anything typed that
is not one of these launches. The Claude adapter also puts single quotes for double ones in a PowerShell prompt, and
`--` before it, so `->` is no option.

## Agents that npm installed, on Windows

They are a `.cmd`. cmd ends a command at the first line end, so the agent would read `<task>` and nothing else. Two
answers, in this order:

1. `npm_shim_target` in `crates/main/agent/common/src/agent/` reads the `.cmd` and starts its program directly. It gives
   up with a reason when it is not sure.
2. `crates/main/agent/launch/src/launch/shim.rs` takes the script npm puts beside it: `.ps1` for PowerShell, if the
   computer allows scripts, and the one without an ending for Git Bash. With neither, the prompt becomes one line.

The whole contract is in `docs/platforms/shells-and-paths.md`.

## Processes

- **Ending a child does not end what it started.** `kill` of `crates/main/agent/common/src/process/` ends one process. Its job
  object on Windows ends the direct children together with the app, as Node's does, and nothing below them. A whole tree needs
  a job of its own on Windows and a process group elsewhere: `crates/app/src/tooling/preview/children.rs` has both.
- A child inherits the environment. `child_process_env` and `build_spawn_env` take out what belongs to another agent.
  Never hand a child the app's environment as it is.
- **A console program opens a window on Windows** unless it is started with `CREATE_NO_WINDOW`.
- A program that runs cannot be replaced or deleted on Windows. It can be renamed.
- Code that starts agents or ends processes runs in the container only: `node scripts/port-box.mjs`.

## Files

- **Windows keeps a file for a while after its program ended.** `remove_with_retry` in
  `crates/main/git/worktrees/src/removal/rm_with_retry.rs` tries again. Use it for a folder that a program just used.
- **Never enter a link.** A worktree's `node_modules` can be a junction to the main checkout, and following it empties
  that one. `prepare_worktree_for_removal` takes the links out first.
- Write a file beside the target and rename it over, so a reader never sees half of it.
- Names differ in case on Linux only. `is_same_path` compares two paths.
- `\r\n` comes from Windows files and from a terminal. Split a text with `lines()`.

`assert_removable_worktree_path` in `worktree_removal.rs` refuses to remove anything that is not in
`.kangentic/worktrees/`.

## Terminals on screen

`crates/libraries/terminal-view` draws them, with WebGL (`web/gl.rs`) and, when that is missing or lost, on a plain canvas
(`web/flat.rs`). `crates/renderer/app/src/hooks/use_terminal.rs` connects one to its session.

- The terminal is told of a new size 200 ms after the last change (`PTY_RESIZE_DEBOUNCE_MS`). Without that, dragging
  a panel edge makes the agent draw again and again, and lines get lost.
- The font is loaded before the first cell is measured.
- A terminal that comes back gets its text first, then its size.
- Windows sends keys and draws through ConPTY, which answers some questions itself and draws a screen again on a new
  size. A Linux recording does not show that.

## Text

No long dash anywhere (`.claude/rules/writing-style.md`). A Windows console shows it as wrong characters.

## Check

- `cargo test -p kangentic-agent-common -p kangentic-pty-lifecycle -p kangentic-git-worktrees`
- `node scripts/port-box.mjs test <crate>` for the same tests on Linux.
- The `platform-guard` agent reads a change for all of this.
