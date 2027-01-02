---
type: Reference
title: Stores
description: "The page's stores: how a store holds state and redraws what reads it, what is read again after another core, board store open board, optimistic moves, move generations, lane pins and the move-confirm queue, session store dialog_session_ids terminal ownership and project-switch cleanup, config store theme and agent inventory, and the project, backlog and toast stores."
tags: [renderer, stores, state, live-update]
sources:
  - resource: crates/renderer/stores/board/src/store.rs
  - resource: crates/renderer/stores/board/src/screen.rs
    title: show_store, use_shown, Screens
  - resource: crates/renderer/stores/app/src/handle.rs
  - resource: crates/app/src/screen/reload.rs
    title: reload_lists
  - resource: crates/renderer/stores/board/src/board.rs
  - resource: crates/renderer/stores/board/src/board/state.rs
    title: BoardState
  - resource: crates/renderer/stores/board/src/board/open_board.rs
  - resource: crates/renderer/stores/board/src/board/tasks.rs
  - resource: crates/renderer/stores/board/src/board/hydration.rs
  - resource: crates/renderer/stores/board/src/board/automations.rs
  - resource: crates/renderer/stores/board/src/board/lane_pins.rs
  - resource: crates/renderer/stores/board/src/board/move_confirm.rs
  - resource: crates/renderer/stores/board/src/board/task_completion.rs
  - resource: crates/renderer/app/src/hooks/use_agent_driven_invalidation.rs
  - resource: crates/renderer/stores/board/src/sessions/state.rs
    title: SessionState
  - resource: crates/renderer/stores/app/src/sessions.rs
    title: SessionReplica
  - resource: crates/renderer/window-manager/src/bridge/use_window_session_claims.rs
  - resource: crates/renderer/app/src/hooks/use_project_switch_effect.rs
  - resource: crates/shared/domain/src/sessions/queue_place.rs
  - resource: crates/renderer/stores/app/src/session_lifecycle_hooks.rs
  - resource: crates/renderer/stores/app/src/config.rs
  - resource: crates/renderer/stores/app/src/projects.rs
  - resource: crates/renderer/stores/app/src/backlog.rs
  - resource: crates/renderer/hooks/src/tasks/use_label_usage.rs
  - resource: crates/shared/content/src/board/label_usage.rs
  - resource: crates/renderer/stores/app/src/toasts.rs
---
# Stores

A store holds what the page shows and asks the core for it. The board store and `Sessions` are in
`crates/renderer/stores/board/`, all others in `crates/renderer/stores/app/`, `SessionReplica` too.

## How a store works

- **State and logic know no screen library.** `Store` (`crates/renderer/stores/board/src/store.rs`) holds one state. `set()` changes it and says which fields changed, and `subscribe()` hears of a change. Each store asks the core through a trait (`BoardWindow`, `ConfigWindow`, `SessionReplicaWindow`, `ProjectWindow`), which `crates/renderer/app/src/app_window/` fills in. So a test runs a store with no browser and no core.
- **The screen reads one part.** `show_store` puts a store's state in a `GlobalSignal` after each change. `use_shown` draws a component again only when the part it picked has changed.
- **A live update keeps the state.** During development the code of a page changes while it runs. That resets every `static` cell, every `use_signal` and the root's context. Only a `GlobalSignal` stays, so the stores live in one (`APP` in `crates/app/src/screen/app.rs`). The rule is under "State" in `.claude/rules/rust-screens.md`.
- **Another core means every list is read again.** The page follows what the core pushes. When it missed pushes, because a new core started or the page fell behind, `reload_lists` (`crates/app/src/screen/reload.rs`) loads every list of every store again. It runs for each whole state the core sends after the first. A new store that asks the core for a list belongs in it.
- **An answer can be out of date.** `Latest` (`crates/renderer/stores/app/src/handle.rs`) counts the calls, so the answer to an older one is dropped.

## Board store

State (`BoardState`): `tasks`, `swimlanes`, `automations`, `automations_loaded`, `board_profiles`, `board_profiles_loaded`, `archived_tasks`, `archived_total_count`, `older_label_counts`, `older_count_by_board`, `archived_fully_loaded`, `loading`, `completing_task`, `completing_task_ids`, `completion_gates`, `recently_archived_id`, `open_board_id`, `lane_pins`, `pending_move_confirms` (with `pending_move_confirm` as its head), and the filters and shortcuts.

- **Optimistic updates.** A change shows at once, then goes to the core. An error reverts it through a full `load_board()`.
- **Stale move protection.** `MoveGenerations` counts the moves of each task, so an older reload cannot undo a newer move of the same task.
- **Several boards.** `tasks` and `swimlanes` hold the whole project. `open_board_id` names the board on the screen, and `open_board()` reads it, because that board may be gone. What draws one board reads `open_lanes()`, `open_tasks()`, `open_archived_tasks()` and `open_archived_count()`, never the raw lists (`crates/renderer/stores/board/src/board/open_board.rs`). So another board shows at once, with no question to the core, and an open task window or its Browser pane stays. `show_board()` saves the board per project in `openBoardByProject`. The first paint after a start draws that board too.
- **Lane pins.** `load_board()` has no staleness guard and `task_contents_match` compares `swimlane_id`, so a task list asked for before a move was written reverts the optimistic lane when it arrives. A pin in `lane_pins` holds the card at its destination until a list reports the task at neither the lane nor the `updated_at` it had before the move. Pins are read only where `KanbanBoard` sorts the tasks into lanes, as `completing_task_ids` is. Every task list goes through `apply_task_list`, which checks the pins in the same change. See `.claude/rules/board-completing-task-chokepoint.md`.
- **Move confirmations queue.** `pending_move_confirms` is first in, first out. With a single slot, a second confirmation overwrote the first, whose move had already returned `ok` without asking the core. That left a card in a place nothing had written.
- **Sessions after a move.** After a task moves, the sessions are read again to find what the move started or ended. A new session becomes the active one, with a toast.
- **Changes by an agent.** When an agent changes the board, `use_agent_driven_invalidation` loads it at once, and once more when the changes have rested for 250 ms. 0.74.0 only waited the 250 ms.
- **Icon loading.** `load_board()` and `load_shortcuts()` await `ensure_icons()` before they publish columns or shortcuts. The wait happens only when a saved icon name is outside the core set (`crates/renderer/utils/text/assets/core-icons.txt`, which `IconRegistry` in `crates/renderer/utils/text/src/look/icon_registry.rs` reads). So a stock board never loads the full set, and a project switch paints each icon on its first frame.
- **Completion animation.** `set_completing_task()` mounts the FlyingCard with the place the card was dropped. Each task has a completion gate that waits for two things: the end of the flight (`mark_completion_animation_done`), and the approval of the move (`approve_completion`, after a clean worktree check or a confirmed dialog). `save_completion` runs the move once both are there.
- **Automations** (`crates/renderer/stores/board/src/board/automations.rs`). `load_automations()` reads every column's list. `replace_automations_for_column()` writes one column's whole list and reads again. `run_automation_again()` runs one row for the failure toast's Run again, in the failure's project and not in the one open at the click, and returns the result. `select_automation_counts()` derives the runnable enter, turn-end and exit counts that the rail, the board glyph and the overview all read, so the same number cannot mean three things.
- **Board profiles across a project switch.** The Column Manager saves the whole profile list, so a list from another board would overwrite the open one's. The switch snapshot (`project_cache.rs`) carries `board_profiles`. A warm switch shows them at once, then reads the profiles, the automations and the shortcuts again. A cold switch clears all three. `board_profiles_loaded` is false until that read lands, and the Column Manager's profile controls are disabled while it is. The reads ask for a project by id and drop an answer that lands after another switch. The writes of profiles, automations and columns take the id the Column Manager opened on, and the core refuses a column write once another board is open. A switch closes the Column Manager, and its unsaved edits go with it.

## Session store

State (`SessionState`): `sessions`, `active_session_id`, `detail_task_id`, `dialog_session_ids`, `session_usage`, `session_activity`, `session_activity_reason`, `session_events`, and more.

`Sessions` has the actions of the panels and the Command Terminal. `SessionReplica` (`crates/renderer/stores/app/src/sessions.rs`) keeps the copy of the core's sessions.

- **One terminal per session.** `dialog_session_ids` lists every session an open task window shows, so the bottom panel never draws a terminal for it too. Two terminals on one session would each tell it a size. When a window claims a session, the panel takes its terminal away, and on release the panel builds it again from scrollback. The list is for the whole page: `use_window_session_claims` compares it with every layer of windows on the page (board, Command Terminal, Agent Monitor). It finds each window's task through its layer (`task_id_of`), since the board names a window by task id and the monitor by `projectId:taskId`. A check of one layer would treat the others' claims as stale and erase them.
- **Syncing.** `sync_sessions()` asks the core for the list, usage, activity, reasons, events and the rest at once. A change that arrives during the ask survives it. Usage and events are of the open project. Activity is of every project, so the sidebar's badges work.
- **No cycle with the project store.** The project store ends a project's Command Terminals through `crates/renderer/stores/app/src/session_lifecycle_hooks.rs`, without knowing the session store.
- **Project switch cleanup.** A switch clears `active_session_id`, `dialog_session_ids`, `detail_task_id`, `session_usage` and `session_events` before it syncs again. The events of Command Terminals stay. A counter drops the syncs of the previous project that are still running. `session_activity` and `sessions` stay for the sidebar's badges. After the sync, a waiting `pending_open_task_id`, set by a click on a notification, is applied and cleared.
- **Event cap.** At most 500 events are kept per session, to bound the size of the activity log.
- **Queue place.** `queue_snapshot` is the core's report of who waits for a slot and why, since only the core sees columns, order and other projects' titles. `use_queue_place()` reads a session's place through `queue_place_of` (`crates/shared/domain/src/sessions/queue_place.rs`). Both counts are of waiting tasks. A task its column does not hold back waits for a free agent slot. That line leaves out what a column holds back, because the queue skips those tasks.

## Config store

State (`ConfigState`): `config`, `global_config`, `config_loaded`, `app_version`, `agent_list`, `git_info`, `settings_open`, `project_overrides`, and more.

- **Theme.** `shown_theme` is the Theme tab's preview while the pointer rests on one, else `resolved_theme`: the chosen `theme`, or with `themeFollowsSystem` on, the one of the pair for the system's light or dark side. The page swaps the `theme-*` class on `<html>` (none for `dark`). It keeps the resolved theme, never a preview, in local storage, so the next start has the right color from its first frame. A listener keeps `system_prefers_dark` current, so the app repaints when the system changes sides, with no restart and no config write.
- **First load.** `config_loaded` turns true when a config from the core lands and is never cleared. Until then `config` holds the defaults, so `use_dictation` sends the dictation worker no warm and no release. A page that loaded again and released on the default config ended a warm worker in 0.74.0. `loading` cannot be that gate, because each reload sets it.
- **Workspaces of this page.** `workspace_seeded` says that the places of the windows were taken from the saved config once. A later load keeps the page's own, and reads only the monitor's again, since the monitor's own window also writes it. `save_command_terminal_panel_places` merges the panel's places per grid shape. It changes `config` and `global_config` before the write, so a move or resize never snaps back.
- **Agent inventory.** `load_agent_list()` reads the core's inventory into `agent_list`: per agent whether it is found, its path, version and display name. The core builds it with one entry per registered adapter. It keeps it with no time limit until an agent setting changes, a forced refresh, or a late capability read lands, such as Claude's cold wait or OpenCode 2's first model read (`crates/main/agent/core/src/agent_list.rs`, see [Agent inventory cache](../../integrations/agents/adapter-types.md#agent-inventory-cache)). `update_config` loads it again, unforced, when `agent` or `discoveredModelsByAgent` is written. The core labels model ids learned from telemetry on each call (`name_learned_models`). An agent nothing has started this launch is listed as its CLI last answered, with no process started. When nothing was kept for it (a first launch, a replaced binary), it is read from its CLI. An agent in use is read from its CLI once the launch has settled, and a forced refresh reads every agent. `rescan_models` does that at most once a minute. Each window that lists agents loads the list again when the core says it changed (`AGENT_LIST_CHANGED`).
- **Git detection.** `detect_git()` checks that git is installed, its version, and the least version the app needs.
- **Project overrides.** `load_project_overrides()` and `update_project_override()` handle per-project settings by folder. A write goes to the project the Settings panel is editing, unless the caller names another. A handler that awaits before it writes takes the project at the click, so a move of the project switcher cannot redirect it. Writes run one after another.

## Project store

State (`ProjectsState`): `projects`, `groups`, `current_project`, `loading`, `paused_tasks_by_project`, `boards_by_project`, and more.

`paused_tasks_by_project` is the core's map of every project's paused cards, for the sidebar's paused count. `load_paused_tasks()` reads it at the start and after another core. `apply_paused_tasks()` takes each `project:pausedTasksChanged` push. Both go through `merge_by_project`, which keeps a project's list when its cards did not change, so a push draws only the rows that changed. `boards_by_project`, every project's boards, is loaded and merged the same way (`load_boards()`, `apply_boards()`). `create_board()`, `rename_board()`, `reorder_boards()` and `delete_board()` ask the core and then read the boards again, because its own message comes only after a quiet moment. A new order shows at once. The sidebar's rows read only their own numbers from these maps and from the sessions (`use_sidebar_row_counts.rs`), so an agent's event that changes no number draws none.

`set_default_agent()`, `set_default_model()` and `set_default_effort()` write a project's defaults and put the core's returned row in both `projects` and `current_project`, because `open_project()` copies its row from the list. `open_project()` makes the core open the database and prune worktrees. Sessions are recovered in the background, so the board shows at once and sessions appear as their terminals start.

## Backlog store

State: `items`, `loading`, `selected_ids`

- **Items.** `create_item()`, `update_item()`, `delete_item()`, `bulk_delete()`, `reorder_items()`.
- **Optimistic reorder.** `reorder_items()` reorders on the page first, then asks the core. An error loads the whole backlog again. Its optional `moved_id`, the item a drag moved, gets a new `updated_at` on the page and in the core, so the Updated column shows the drag.
- **Promote and demote.** `promote_items()` takes the items out of the backlog and asks the core, which answers after the database work and before an agent starts. Then it loads the board again. On a failure the items come back, with an error toast. `demote_task()` adds the returned item and loads the board again.
- **Labels.** `rename_label()` and `delete_label()` change a label on every item, then load the backlog and the board again, since promoted tasks share the labels.
- **Known labels.** `use_label_usage()` (`crates/renderer/hooks/src/tasks/use_label_usage.rs`) counts every label over backlog items, open cards and Done cards, plus labels that only have a saved color, at zero. The Labels popover and every label suggestion read it, so a label stays listed once its cards reach Done. A label with no saved color leaves when no item carries it. The board holds only the newest 15 Done cards of each board, so the board store keeps `older_label_counts` for the rest. It is written in the same change as `archived_tasks`, and is empty once the full archive is loaded.
- **Selection.** `toggle_selected()`, `select_all()` and `clear_selection()` manage the selected item ids for bulk actions.

## Toast store

State: `toasts`, as many as the settings allow (5 by default)

Short notices that go away by themselves, or stay when they carry a button. Past the limit the oldest timed toast goes first, then the oldest that stays. Other stores call it when something fails.

A toast's `reported` field makes the card draw "This issue has been automatically reported to Kangentic" under its body. A failure toast sets it from the failed call through `ipc_failure_toast_fields`, and only a call whose error the core marked as reported gets it (see [Error reporting](../../telemetry/error-reporting.md), What the user sees). A build with no address for reports marks none ([Error reports of the Rust app](../../telemetry/rust-error-reports.md)).
