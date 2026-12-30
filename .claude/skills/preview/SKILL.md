---
name: preview
description: Open the Rust app from this worktree with live updates, in the background. With --electron it opens the original
allowed-tools: Bash(cargo:*), Bash(node:*), Bash(npm:*), Read, Write, mcp__kangentic__kangentic_get_current_task
argument-hint: "[--fresh] [--real-agents] [--no-watch] [--env KEY=VALUE]... | --status [--wait] | --restart | --stop | --electron [--terminal]"
---

# Preview

Open the Rust app from the current worktree and see each edit in it. It runs in the background with no terminal, and its window
opens minimized and never activated, so a preview never takes the user's foreground while they work or play. Never restore or
raise it yourself. The user opens it from the taskbar when they want to look. Drive it through the `kangentic_devtools_*` tools
while it stays minimized: screenshots, clicks, typing and key chords all work on a minimized window. `list_instances` finds it by its
worktree. A task's own preview is the one it means without a name.

`/preview --electron` opens the original instead. The checks compare with it. See the last section.

## Instructions

Before you open a preview, say which task it is of. The title bar and the taskbar then show `#164 - Its title`, and the user can tell several previews apart.
Not for `--electron`, `--status`, `--restart` or `--stop`.

- Call `kangentic_get_current_task` (load it with ToolSearch when you do not have it). Take the number behind the `#`, not the id, and the title.
- Write `.kangentic/task-of-preview.json` in the worktree with the Write tool: `{"number":164,"title":"Its title"}`. In JSON a `"` in the title is `\"`
  and a `\` is `\\`. Never write it with a shell command, because a title can hold what a shell acts on. When the file is there, read it first, and leave
  it when it says the same.
- Without the tool, or when it finds no task, go on without the file. The preview then shows `#164` for the worktree `164`, and the folder's name when that is no number.
- Never look the title up in a database or a data folder of the app.

1. Run `node scripts/port-preview.mjs`, with `--fresh` when the user passed it, and with every `--env KEY=VALUE` they passed,
   word for word. Add `--real-agents` only by the rule under "Agents and terminals" below. It takes seconds, because it starts a program that an
   earlier preview kept. With none on this computer yet, Cargo builds one first, which takes minutes, so give the call a long timeout.
2. Report the output: the port, the log file, the PID, and a `Watch:` command. The window opens a second or two later, and the board is there
   within about ten. It can show the page of an earlier build at first. Its title says so behind the name of the task then, and it changes to the new page by itself.
   Before you look at your own code in it, run `node scripts/port-preview.mjs --status --wait`.
3. If the command fails, report the error and stop. When it names a tool that is missing, it also prints how to get it.
4. Unless the user passed `--no-watch`, or the launcher reported `PID: unknown` (the watcher would exit `1` at once), run the
   printed `Watch:` command as a **separate Bash call with `run_in_background: true`**. Do not poll it, do not wrap it in a
   `Monitor`, and do not schedule a `ScheduleWakeup`. It blocks until the preview ends, and the harness then delivers a
   `<task-notification>` with its exit code.

   Run the `Watch:` line **exactly as printed**, `--kangentic-no-activity-hold` included. Kangentic's activity engine reads that
   flag out of the command and does not hold the session active for it. Drop it and the board shows this task as working for as long as
   the preview runs, so the user loses the signal that says which agent needs them. The line names a copy of the program, so
   `cargo` can still build while it watches.
5. When that notification arrives, tell the user what happened and stop offering a `--stop` command for that port:
   - exit `0`: it ended cleanly. The user closed the window, somebody ran `--stop`, or the task ended.
   - exit `2`: it crashed. Read the log that the message names and report what it says.
   - exit `3`: it is gone and left no word. Something ended it by force.
   - exit `1`: the watcher found nothing to watch. Unlikely right after a launch that worked.
   - **no exit code** (the notification says the command was `stopped`, with no completion record): the WATCHER died, usually
     with the session. This says nothing about the preview, so its state is UNKNOWN. Verify it before you say anything about it, or
     say nothing. Do not offer `--stop` again on the strength of such a notice.
6. **Offer the `--stop` command once, when you launch the preview.** Do not repeat it in later messages about other work. A preview
   the user already stopped leaves no notice that you will see, so the repeated offer is often wrong. Offer it again only when the
   user asks about the preview, or when you have verified in the same turn that it runs.
7. **Never state that a preview is running from memory.** The user can close the window, run `--stop` or restart the computer without a
   word to you. If it matters, check in that turn: `kangentic_devtools_list_instances`, or the process number.

## The loop: save, wait, look

1. Save your edit.
2. Run `node scripts/port-preview.mjs --status --wait`. It comes back when the save is on the screen, and never says so too early. Go by the exit code.
   Give the call a `timeout` of 330000 or more, and `--restart` too: both wait for up to 300 s, and a Bash call ends after 120 s by itself.
3. Act and look through the `kangentic_devtools_*` tools. They wait for the new page too, and answer `page-not-there-yet` when it takes longer.
   Load them with ToolSearch when you do not have them. `no-lockfile` right after a start or a restart means that the core is not there yet: call again.
4. Restart only when the exit code is 3.

| Exit code | What it means | What you do |
|---|---|---|
| 0 | The last save is on the screen, and after an edit of the core the new core has answered. For a screen alone the program may still be built behind it | Look |
| 1 | No preview of this worktree runs | Start one |
| 2 | It did not compile. The words of the compiler are printed, and the page goes on with what it had | Mend it and wait again |
| 3 | A restart is needed. It names the file and why. All else that you saved is there already | See below |
| 4 | It is still being built. With `--wait` that means 300 s are over, or the `--within=<seconds>` you gave | Wait again |

| You edited | What happens | How long |
|---|---|---|
| Markup, or a class written in it (`rsx!`) | It shows in the open page | 0.1 s |
| Logic of a screen (`crates/renderer`), a text in a `let` too | A patch goes into the open page | 6 to 32 s, `ui-common` 9 to 34 s |
| The core and its crates | A new core takes over behind the open page | 20 to 50 s, and up to 2 minutes right after an edit of `ui-common` |
| A `Cargo.toml` of the page | The page is built again and loads by itself | 1.5 to 4 minutes |
| The window's own code (`window*.rs`, `pages.rs`, `shipped.rs`, `preview/window.rs`) | Exit code 3, until you restart | The build, 20 to 90 s, then `--restart` in 3 to 6 s |
| What holds the preview together (the rest of `preview/`, `compiler*`, `page_step*`, `page_linker.rs`), and `.cargo/config.toml` | Exit code 3, and it says to end the preview and open it again | A new start |

The times are from a computer on which other tasks compile too. Four things to know:

- **An open dialog and what is typed in it stay,** unless your edit is in the dialog itself, or in a component or markup around it. `dioxus` makes
  such a part anew, with all that is in it. The dialog for a new task sits in its lane, so an edit of the lane closes it. A page that loads
  again and a restart close every dialog.
- **Markup goes back to what it was when you then edit logic in another crate.** No build has the markup yet. Any edit of logic in its own crate brings it back.
- **Just after a start it takes longer.** Edits wait until the builder of the page is ready, 1 to 6 minutes behind the window, and the page then loads
  again once. Exit code 0 before your first edit does not say that this is over. So open or type what has to stay only after your first edit is on the screen.
- **After a new page or a restart the board is drawn about a second after exit code 0.** Use `kangentic_devtools_wait` for what you want to see.

**To restart,** run `node scripts/port-preview.mjs --restart`. It builds first, keeps the board, its projects and its sessions, waits, and ends with one of the codes above.
A program that does not build leaves the running one alone. Do it only for the preview of your own worktree.

- The window is minimized: restart at once. On Windows `kangentic_devtools_eval` with `screenX < -30000` answers `true` then.
  `document.visibilityState` is no help: a minimized preview says `visible`.
- The window is on the screen: the user may be typing in it. Say that a restart is needed and why, and do it when they agree.

## Notes

- **Only in a worktree** below `.kangentic/worktrees/`. The command says so elsewhere. `node scripts/port-preview.mjs --live` is for any checkout. It is the app
  that somebody works in: its data stays, it stays in the terminal, and a new core waits for a click on Restart. Never start, restart or stop that one
  for a task. A preview shows your edits.
- **`--as-live`** makes a preview take changes as that app does: a new core and a whole new page wait, and the window offers a restart once they are built. Use it only for a
  change of that.
- **One preview for each worktree.** A second launch is refused while one runs, and waits for one that is still ending. Report the
  error and do not stop the running one yourself. Previews of different worktrees run side by side, each on its own port from 5174 on.
- **It has data of its own,** beside the checkout's own data folder, and deletes it at the end. What a crash leaves goes with the next
  preview of the worktree, or with `clean`. Its two projects are Git clones of the worktree, so nothing that is done in a preview changes
  the worktree. The log names the folder.
- **`--fresh`** opens no project and seeds no settings, so the Welcome screen shows. Without it a "Welcome to Kangentic" dialog sometimes covers
  the board after a start. Close it.
- **`--env KEY=VALUE`** (repeatable) sets a variable for the preview. It is printed and visible to other programs, so never a secret. Values
  may not contain quotes, newlines, or `& | < > ^ %`. It cannot set what a preview finds its data by, such as `TEMP` or `LOCALAPPDATA`, nor
  what an agent's session sets, such as `CLAUDE_CONFIG_DIR`.
- **A new core closes the windows that were popped out and the Browser panes.** Open them again when you need them. When the core does not
  start, the page waits for the next save. `docs/contributing/rust-app.md` has the rest of live updates.
- **A restart from inside the app keeps the board** (`Ctrl+Shift+F5`, or Settings, Performance, Graphics acceleration): the same projects, tasks
  and sessions. It builds the program first, so it also brings in what the window itself does. Test with it whatever has to survive a
  restart. A window that was minimized comes back minimized, and one that the user restored comes back shown.
- **The log** is printed as `Log:`. It lies in the temp folder of the system (`kangentic-preview/<hash>-<port>.log`), so it outlives the
  preview. Each launch on the same port starts it over.
- **Stopping.** `node scripts/port-preview.mjs --stop --port=<port>`, or without `--port` for every preview of this worktree. The window
  closes as if the user closed it, the core ends its sessions in order, and then the builders end. A `preview-sweep` process deletes its data for up to a minute after that. Never use `taskkill`: it skips all of that.
  `--stop` ends no process by force. When one does not end in 45 seconds it says so and names the log, and then the user decides.
- **The end of the task stops it.** Moving the task to Done or To Do, or deleting it, stops the preview before the worktree goes. The app that
  runs the board does that when it is a development build with "Stop leftover processes" on.
- **Watching only observes.** Do not run `/preview` again because a watcher fired. A notice right after your own `--stop` confirms it and
  is no news for the user.
- If the session restarts, the notice is lost, and the state of the preview is unknown from then on. Attach again with the same `Watch:`
  command. The log has it in its first lines. Never watch with `cargo run`: that keeps the program in the build folder running, and then
  Windows lets no build replace it.
- It takes 2 to 7 GB of memory while it runs, so stop it when nobody looks at it any more.
- A line `[page] The page waits:` in the log is no failure. The start needs 12 to 15 GB for a minute or two, so previews take turns with it and wait
  until 20 GB are free, for at most 10 minutes. It goes on by itself.

## Agents and terminals

On Windows a preview opens terminals and starts agents. On macOS and Linux it starts neither.

- **The agent is a mock one,** `tests/fixtures/mock-claude.js`. It costs nothing, answers each message with a made-up turn, keeps its
  conversation, and leaves by itself after two minutes. Use it for whatever a preview has to show: a start, a pause, a resume, a move to
  Done, a live update of the core. With `--fresh` there is none, because no settings name it.
- **`--real-agents` starts the user's own Claude, on their sign-in and their tokens.** Pass it only when the user asked for it, or when
  the check is about what a real Claude does (its screen, its hooks, its own files) and the mock one cannot show that. Say so in your
  report. Never use it to look at the app. One short message is enough. Stop the preview as soon as you have seen it.
- **The app holds a real one to `--model haiku --effort low`, in Accept Edits or Don't Ask.** Claude answers with Sonnet in plan mode, so the
  Planning column of such a preview is on Accept Edits. Another command line, a third agent at once, and a `/model`, `/effort` or `/plan`
  from the app are refused, whoever set it. The log of the core says why. Do not change the model or the mode by hand. Titles and
  summaries are not made in such a preview. When Claude shows a dialog about a setting, leave it, because the answer changes the user's own.
- **All that a preview starts is in one Windows job,** except a program of the Microsoft Store. It ends with the preview, also after a crash. The app asks Windows whether a program
  is in that job before it ends it, so the user's agents and servers are out of its reach. A line `[fence]` in the log is a refusal. Report it.
- **Not in a preview:** WSL, SSH hosts, phones, other agents, `gh`, a project's own scripts, and programs of the Microsoft Store, which is what PowerShell 7
  often is. They count as not installed, so a terminal may open Windows PowerShell where the user's app opens PowerShell 7.
- **"Base fetch failed" on a card is normal here.** The remote of a clone is this worktree, and Git may not fetch from it.
- What somebody types in a terminal runs as typed. So never type the name of an agent there, nor the whole path of a Store program, which
  would outlive the preview.

## The original: `/preview --electron`

Run `node scripts/worktree-preview.js`, with `--fresh`, `--terminal` and `--env` as the user passed them. Steps 2 to 7 hold for it too. Its
commands are other ones:

- Watch: `node scripts/worktree-preview.js --wait --port=<port> --kangentic-no-activity-hold`, exactly as the launcher prints it.
- After the session restarted, attach again with `node scripts/worktree-preview.js --wait --port=<port> --kangentic-no-activity-hold`.
- Stop: `node scripts/worktree-preview.js --stop --port=<port>`. This one does end a preview by force after 45 seconds.
- `--terminal` opens a terminal window, which takes the foreground. Pass it only when the user asks for it.
- It keeps its data in the worktree's `.kangentic/`, and both kinds of preview count as the one that a worktree may have. Its agents are real ones,
  on the user's own sign-in, and its projects start them with the cheapest Claude model. So start none in it: a check uses mock agents.
- It links `node_modules` to the root checkout. Never run `npm ci` in such a worktree. A branch with another `package-lock.json` needs its
  own `npm install`, and the launcher says so.

## Allowed tools

`Bash` for the commands, one for each call, from the worktree. `kangentic_get_current_task`, `Read` and `Write` for the file that names the task. The `kangentic_devtools_*` tools to look and act.
