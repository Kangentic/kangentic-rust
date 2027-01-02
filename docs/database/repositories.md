---
type: Reference
title: Repositories
description: The repositories and their main methods, including Project, Task (move_to, record_worktree, archive, workflow membership), Swimlane, Automation and AutomationRun, Session, UsageHistory (per-leg delta SQL), Handoff, Transcript, attachments, backlog and DevPort (fails soft).
tags: [database, repositories, queries]
sources:
  - resource: crates/main/db/repositories/
---
# Repositories

One repository struct per table, in `crates/main/db/repositories/src/`. The tables below list the main methods. All queries are synchronous (`rusqlite`). Transactions are used for position shifts (task move, task reorder, swimlane reorder, project reorder) to ensure consistent ordering. Task move and task reorder differ: `move_to()` shifts positions arithmetically and can leave gaps (archiving never renumbers), while `reorder_within_swimlane()` rewrites a swimlane's positions densely to 0..N-1 in one pass, healing any gaps in the column it touches.

## ProjectRepository

Operates on the global DB.

| Method | Description |
|--------|-------------|
| `list()` | All projects ordered by position ASC |
| `get_by_id(id)` | Single project by ID |
| `create(input)` | Insert at position 0, shifting all existing projects down |
| `get_last_opened()` | Most recently opened project (by `last_opened` DESC) |
| `update_last_opened(id)` | Set `last_opened` to now |
| `rename(id, name)` | Rename a project |
| `delete(id)` | Delete and reindex positions to keep them contiguous (0..N-1) |
| `reorder(ids)` | Set positions from the ordered array of IDs |

## TaskRepository

Operates on a per-project DB.

| Method | Description |
|--------|-------------|
| `list(swimlane_id?)` | Active (non-archived) tasks, optionally filtered by swimlane. Includes `attachment_count` via LEFT JOIN on `task_attachments`. |
| `get_by_id(id)` | Single task by ID (includes `attachment_count`) |
| `get_by_session_id(session_id)` | Find the active (non-archived) task that owns a given PTY session |
| `get_by_display_id(display_id)` | Single task by its `#N` display id, archived or not |
| `get_by_branch_name(branch_name)` | The active (non-archived) task owning a local branch, most recently updated first. Maps a branch back to a task with no live session |
| `list_by_pr_number(pr_number)` | Every task, archived included, whose `pr_number` is the given number, newest `updated_at` first. The PR linker's inferred tiers read it to refuse a PR another task on the board already holds; archived rows count because a Done task keeps its link |
| `list_by_branch_or_pushed_branch(branch_name)` | Every task, archived included, holding the name as its `branch_name` or its `pushed_branch`, newest first. The PR linker's remote-tip tier reads it to refuse a branch another task owns before any PR exists for it |
| `create(input)` | Insert at the end of the target swimlane (next position). Transactional: allocates a monotonic `display_id` from `project_meta` in the same transaction as the INSERT |
| `next_position_in_swimlane(swimlane_id)` | The raw append position past everything in a swimlane, archived rows included. `create()`'s append anchor, and what MCP task placement resolves an out-of-range ordinal slot against |
| `update(input)` | Partial update -- only provided fields are changed |
| `remap_priorities(mapping)` | Remap priority values across board tasks (old level to new), in one transaction, returning the count changed. `BACKLOG_REMAP_PRIORITIES` calls it beside the backlog's own remap, so a level means the same on a backlog item and a task (#872) |
| `record_worktree(id, worktree)` | Transactional write of `worktree_path`, `branch_name` and the write-once `worktree_folder` together, clearing `worktree_skip_reason` in the same transaction. Separate statements would leave a crash window where the path is set and the folder is not, which a later Done move would turn into permanent loss. The observed base of the worktree creation goes into `resolved_base_branch`, and is OMITTED from the write rather than nulled when absent, so a reattach that cannot observe a base (the pre-existing-branch path reports none) never erases what an earlier real creation recorded |
| `set_worktree_folder(id, folder)` | Record the worktree's directory name. Write-once: guarded on `worktree_folder IS NULL`, so a task's worktree can never be relocated by a later write |
| `clear_worktree_folder(id)` | Forget that name after a To Do reset of a task on an SSH host, so its next start may take another folder. Guarded on `worktree_path IS NULL` |
| `set_worktree_skip_reason(task_id, reason)` | Record why the last spawn ran without a worktree (a `WorktreeSkipReason`), or null once it has one. Does NOT bump `updated_at`: spawn telemetry must not reorder the board |
| `recover_legacy_worktree_folder(task_id, worktrees_root, folder_under_root)` | For a pre-numeric-scheme task whose `worktree_path` was already cleared by a Done move, recover and persist its original directory name from the newest `sessions.cwd`. Accepts only a direct child of `worktrees_root`, so a project that is itself checked out at a worktree path cannot claim the enclosing worktree's name |
| `move_to(input, provenance)` | Transactional move: shift positions in old and new swimlanes, update task, and write the `task_moves` row in the same transaction. `provenance` (`{ origin, reason?, owner_requested? }`) is required, so no caller moves a task without saying who moved it; a reorder within the column records nothing |
| `set_workflow_membership(task_id, membership)` | Put a task in a workflow with its route, Asked Waits and own plan approval, or take it out (`null`, which also clears its route, waits, canvas place and plan approval). Does not bump `updated_at` |
| `set_route(task_id, start_swimlane_id, last_swimlane_id, skipped_swimlane_ids)` | A workflow task's route (`route_start_swimlane_id`, `route_last_swimlane_id`, `skipped_swimlane_ids`). Does not bump `updated_at` |
| `set_waits(task_id, wait_swimlane_ids)` | A workflow task's Asked Waits (`wait_swimlane_ids`), the columns where its card stops for the user; an empty list writes NULL. A route change writes it in the same transaction as `set_route`. Does not bump `updated_at` |
| `set_canvas_position(task_id, canvas_x, canvas_y)` | Where a hand placed the card on the Workflows canvas, or `null, null` for the auto layout. Never bumps `updated_at`, so a card drag costs no re-index |
| `set_plan_approval(task_id, plan_approval)` | A workflow task's own plan approval (`plan_approval`), or null to follow the plan columns on its route. Does not bump `updated_at` |
| `set_local_artifacts(task_id, summaries)` | Replace the task's index of local artifacts with what is on disk. Returns whether it changed. Does not bump `updated_at` |
| `get_design_agent_conversation(task_id)` | The conversation the task's Design agent resumes, or null |
| `set_design_agent_conversation(task_id, conversation)` | Record that conversation, or null to forget it. Does not bump `updated_at` |
| `list_design_agent_conversations()` | Every Design agent conversation this board's tasks hold |
| `list_by_workflow(workflow_id)` | Every task of a workflow on this board, archived (Done) included, by display id |
| `list_workflow_memberships()` | Distinct `{ workflow_id, workflow_project_id }` of this board's workflow tasks, archived included. What a project delete reads before its database goes |
| `release_all_workflow_members()` | Take every task on this board out of its workflow (the deleted board's own tasks, on a project delete). Returns the count; no `updated_at` |
| `release_members_of_home(home_project_id)` | Take this board's tasks out of every workflow homed in a deleted project, Done and archived included. Returns the count; no `updated_at` |
| `workflow_ids_on_board()` | The ids of every workflow a task on this board belongs to, archived tasks and finished workflows included, as one covering read of `idx_tasks_workflow`. Its statement is prepared once per connection. The workflow engine asks it of each open board on every pass while a running or paused workflow exists, and runs `list_by_workflow` only where such a workflow's id comes back |
| `reorder_within_swimlane(swimlane_id, ordered_task_ids)` | Dense rewrite of one swimlane's task order to 0..N-1 in a single transaction. The write behind `kangentic_reorder_tasks`, `kangentic_move_task`'s same-column `position`, and a restore from Done (`task:unarchive` and `task:bulk-unarchive` call it right after `unarchive()`, so a restored card lands at its slot or last, even on a lane with position gaps). Unlike `move_to()`'s two-shift arithmetic it heals position gaps left by archiving; a stray id from another swimlane is a no-op (`swimlane_id` guard), and re-issuing the same order writes nothing (`position != ?` guard). It leaves `updated_at` as it is |
| `archive(id)` | Set `archived_at` to now (soft-delete for Done column) |
| `unarchive(id, target_swimlane_id, position)` | Clear `archived_at`, move to target swimlane and position |
| `clear_archived(id)` | Clear `archived_at` WITHOUT moving the task. The exact inverse of `archive(id)`, used by the move-out-of-Done path of `task_move.rs`, which has already placed the row and would fight `move_to()`'s sibling reordering if it re-ran the placement |
| `list_archived()` | All archived tasks ordered by `archived_at` DESC |
| `list_archived_preview(limit)` | The newest `limit` archived tasks of each board, the total archived count, `olderCountByBoard` (how many each board has past its newest `limit`), and `olderLabelCounts`: how many of the archived tasks it left out carry each label, as `[label, count]` pairs. Cheap hydration for the Done column (full list loads lazily via `list_archived`), and what keeps a label that is only on older Done cards in the Labels popover and the suggestions |
| `count_all()` | Bare `COUNT(*)` over every task, active and archived. For a caller that needs only the number: `list()` materializes every row plus the attachment-count join just to take `.length` |
| `count_archived()` | Bare `COUNT(*)` over archived tasks, the `list_archived()` counterpart of `count_all()`. `kangentic_list_columns` and `kangentic_get_column_detail` call it to report the done column's completed count (`kangentic_board_summary` prints the same number from the `list_archived()` it already loads for its label tally). It counts the Done columns of every board, because `archive()` has a single caller, the move-to-Done branch in `crates/main/ipc/task-handlers/src/task_move.rs` |
| `delete(id, dev_ports, home_links)` | Hard delete with position shift in the owning swimlane. Deletes the task's `session_messages_sent` rows first, held ones included, in the same transaction, without relying on the cascade |

## BoardRepository

Operates on a per-project DB. What makes, copies, renames and orders boards is `crates/main/project-boards/`.

| Method | Description |
|--------|-------------|
| `list()` | Every board, in order |
| `get_by_id(id)` | Single board by ID |
| `home()` | The home board, which every project has. A phone and a read that names no board get this one |
| `create(name, id?)` | Add a board at the end |
| `rename(id, name)` | Set the name |
| `reorder(ids)` | Set the order. The ids must be every board of the project |
| `set_home(id)` | Make a board the home board, in place of the one that is |
| `take_file_identity(current_id, id, name)` | Give a board the id and name that `kangentic.json` has for it. Its columns and the plans saved for it follow the id |
| `ids_needing_write()` | The boards with a change that is not in `kangentic.json` yet (`needs_write`) |
| `set_needing_write(ids)` | Exactly these boards have such a change |
| `set_unwritten_team_columns(id, columns)` | Keep a copied board's columns as the team should have them, until the file lists the board |
| `unwritten_team_sections()` | Each board with such columns, in the form `boards` has in the team's file |
| `ids_not_written()` | The boards that `note_written` has something to clear for |
| `note_written(ids)` | The changes of these boards are in the file, so both marks are cleared |
| `delete_if_empty(id)` | Remove a board that has no columns left. Returns whether it did |

A change of a column or an automation of a board other than the home board sets that board's `needs_write`.

## SwimlaneRepository

Operates on a per-project DB.

| Method | Description |
|--------|-------------|
| `list_all()` | Every board's columns, ordered by board, then position. Maps integer columns to booleans (`is_archived`, `auto_spawn`). |
| `list_for_board(board_id)` | One board's columns, in order |
| `list_home()` | The home board's columns |
| `list_for_board_of(column_id)` | The columns of the board that column is on |
| `get_by_id(id)` | Single swimlane by ID |
| `create(input)` | Insert on `board_id`, or on the home board when it is left out. Goes before that board's `done` column (if any), otherwise at the end, shifting existing columns right. An explicit `position` is taken raw with no shift -- the caller (`create_column` in `crates/main/agent/commands/src/columns.rs`) is responsible for making room. |
| `update(input)` | Partial update -- only provided fields are changed |
| `reorder(ids)` | Set positions from ordered array. The ids must be columns of one board. Enforces constraints: todo must be position 0, custom columns (role=null) cannot be position 0. |
| `delete(id)` | Delete a custom column. System columns (`todo`, `done`) cannot be deleted. Columns with tasks cannot be deleted. Also cleans up related transitions and dangling `plan_exit_target_id` references. |
| `remap_first_message_filter_priorities(mapping)` | Remap the priority levels in every column's `first_message_filter` (the first message's Condition) with the mapping the tasks take, in the remap's transaction (#1303). |

## AutomationRepository

Operates on a per-project DB. It takes the place of `ActionRepository`.

| Method | Description |
|--------|-------------|
| `list_all()` | Every column's automations, which is what the store in the page holds |
| `list_for_column(column_id)` | One column's rows, all three groups, ordered by trigger then position |
| `get_by_id(automation_id)` | One automation by id, or null |
| `get_for_trigger(column_id, trigger)` | That trigger's ENABLED rows in run order. The read the engine does on a move. |
| `replace_for_column(column_id, automations)` | Whole-column delete-and-insert. `position` is assigned PER TRIGGER, so the three groups number from 0 independently and can never interleave. A supplied `id` is kept, so a row keeps its identity and its run history across an edit. A row with no `id` takes the id of the column's row with the same name, type and trigger, the name matched as the unique index matches it (A-Z folded, so "merge" is the "Merge" row), because Frequency counts runs by id. Any other row gets a fresh id. |
| `delete_for_column(column_id)` | Drop a column's rows. `SwimlaneRepository.delete` calls it explicitly, even though the foreign key cascades too. |
| `remap_filter_priorities(mapping)` | Remap the priority levels in every row's `filter_json` (a Condition's Priority line) with the mapping the tasks take, so a row keeps matching the tasks it matched. Returns the rows changed (#872). |

## AutomationRunRepository

Operates on a per-project DB.

| Method | Description |
|--------|-------------|
| `start(run)` | Write the `running` row before the attempt |
| `finish(id, status, detail, attempts)` | Close it on every exit path |
| `record_skipped(run, reason)` | Write a row that opens and closes at once. A skip never ran, so it has no window to be interrupted in. |
| `record_delivered_by_caller(run, detail)` | Write a `succeeded` row for a message the move delivered itself, in its own keystroke burst, so the run log shows it like every other run. |
| `revise_outcome(id, status, detail)` | Turn a `succeeded` "Sent" row into `interrupted` or `failed` when its enter message was cancelled or failed after it was recorded (`sent_message_runs.rs`). Changes only a `succeeded` row and keeps its times. Returns `not_finished` for a row not written yet or still `running` (the caller parks the revision), and `settled` for one that ended another way. |
| `has_workflow_step_since(task_id, swimlane_id, since)` | Has a workflow step check answered for this task in this column since `since`? A check writes its row after the reply it judged, so a resumed task's catch-up asks it with the reply's time to tell a judged reply from one a Pause or a quit left unjudged. |
| `record_workflow_step(task, check)` | Record a workflow step check's answer, so "why did the task not move on" has an answer in the same log. Its automation id is `workflow-step:<workflowId>` and its type `workflow_step`, neither of which names a column automation; a yes that moved the task is `succeeded`, a no is `skipped`, each with the answer's reason and the detail the log shows. `background_call_id` names the check that gave the answer (`background_calls.id`): the retry's, when the first reply skipped the step. |
| `has_run_since(automation_id, task_id, since)` | Whether the automation has run on the task since `since`, the task's entry into the column. Counts executed runs only (`running`, `succeeded`, `failed`, `interrupted`), never a skip. A null `since` (no recorded entry) counts every run. The turn-end group's once-per-visit check. |
| `has_skip_since(automation_id, task_id, since, detail)` | Whether a `skipped` row with exactly this `detail` exists since `since`. A null `since` counts every such skip. Lets a turn-end group record "Set up an Automation agent", or a spent Frequency, once per visit rather than at every turn end. |
| `count_runs(automation_id, task_id)` | How many executed runs the automation has on the task, across every visit since the newer of two `task_moves` rows: its newest move by a person (origin `renderer` or `mobile`, or an `agent` row with `owner_requested` set) to another column, and its newest non-`rollback` row out of a `done` column. What Frequency (`max_runs`) checks. |
| `list_for_task(task_id, limit)` | Everything that ran for one card, newest first, each with the check that answered it (`AutomationRun.check`, joined from `background_calls`) |
| `list_for_automation(automation_id, limit)` | Every run of one automation, newest first, with its check. Across ALL tasks: it answers "did my automation work", not "what happened to this card". |
| `mark_stale_runs_interrupted(started_before)` | Stamp every row still `running` and started before this time as `interrupted`. Returns the count, so the caller raises ONE summary push rather than one per row. |
| `prune_to(limit, keep_workflow_ids)` | Keep the newest N rows, plus every counted run of an automation with a Frequency limit on a task that is not archived, so pruning never resets a limit, plus a workflow task's own rows in the column it is in now while it is not archived, so a restart's recovery rebuild still finds them, plus the newest enter run of a live task with no session record in the column it is in now (To Do and Done excepted), so the startup reconcile still sees that the column's enter group ran, plus every run of a task in one of `keep_workflow_ids` (default none). Nothing else bounds the table. The startup sweep (`sweep_automation_runs` in `crates/main/transition-engine/engine/src/cleanup/resource_cleanup.rs`) passes `workflow_ids_keeping_runs`, and prunes nothing on an open where that read fails, since a prune cannot be undone. |
| `workflow_ids_keeping_runs(now, kept_elsewhere)` | The workflows whose tasks on this board keep every run (task #952): one still running or paused, or done for less than `WORKFLOW_RUNS_KEPT_AFTER_DONE_MS` (24 hours, `workflow_keeps_runs`), so the night a workflow ran can still be read the morning after. In an overnight workflow the newest 200 rows covered a few hours, and by morning the rest of the night was pruned. A workflow homed on this board is read here; one homed elsewhere is asked of `kept_elsewhere`, which the sweep answers from the home's own database without creating one. A home that is gone keeps nothing, and one that cannot be read keeps everything. |
| `has_enter_run_since(task_id, swimlane_id, since)` | Whether any enter automation of the column recorded a run on the task since `since` (the task's entry into the column; null counts every run), whatever its status. The startup reconcile reads it before it hands a task that never had an agent to the board path: a recorded run means the move reached its spawn and the agent failed to start, so the enter group must not run again. |

## BackgroundCallRepository

Operates on a per-project DB.

| Method | Description |
|--------|-------------|
| `record(call)` | Write one finished background call: job, task and column, agent, requested and reported model, effort, the four token counts and cost (NULL when the agent reports none), duration, outcome |
| `list_groups(since, until, group_ms)` | Calls grouped to fixed UTC buckets by job, agent and model (reported, else requested), with call, failure and reported counts and the summed tokens and cost. Empty when the table does not exist yet. The usage dashboard's Background read (`UsageRead::BackgroundCallGroups`). |
| `list_for_task(task_id)` | Every call made for one task, oldest first, with its job, column, model, effort, summed tokens, cost and duration. Empty when the table does not exist yet. The completed task view's Background calls card reads it for the calls no automation run names, except unnamed condition checks and workflow steps, which the card drops (a title, a task summary, or a terminal name). |

## TaskMoveRepository

Operates on a per-project DB. Reads `task_moves` only: `TaskRepository` writes the rows inside the
move's own transaction, so a move cannot land without its record.

| Method | Description |
|--------|-------------|
| `visit_started_at(task_id, swimlane_id)` | When the task last entered this column (the newest row, rowid breaking a same-millisecond tie), or null when no entry was recorded. The visit boundary `has_run_since` and `has_skip_since` count from. It is `current_visit`'s `at`. |
| `current_visit(task_id, swimlane_id)` | The same newest row as `{ at, origin, from_swimlane_id }`, or null. The turn-end runner reads the origin so a plan approval's `auto-move` does not drop the turn it lands in as carried in from the last column, and the column the move came from so a drag into that column's plan exit target, made after the agent left plan mode, does not either. The startup To Do sweep reads it too, and keeps the worktree and branch of a task whose visit opened with `unarchive`. |
| `column_at(task_id, at_iso)` | The column the task's last recorded move at or before `at_iso` took it to (rowid breaking a same-millisecond tie), or null when no move was recorded by then. `kangentic_move_task` reads it to find the column an agent's current turn began in, and refuses a `"next"` from the task's own agent once the task has left it. |
| `has_entered_other_lane(task_id, swimlane_id)` | Whether any recorded move took the task into a column other than this one. A move back to To Do wipes a task's sessions and worktree, so this is what `is_never_started` (`crates/main/workflows/src/service/home.rs`) reads to keep a workflow task that once left To Do. |
| `list_for_task(task_id)` | Every recorded move of one task, oldest first |
| `recent_finished_column_visits(done_swimlane_id, limit)` | For the `limit` tasks that most recently entered Done, how many entered each column on the way. What `{{columns}}` tells a workflow's agent about how work moves through this board. |

## WorkflowRepository

Operates on the workflow's home project DB.

| Method | Description |
|--------|-------------|
| `get_by_id(id)` | One workflow, or undefined |
| `list_all()` | Every workflow, newest first. MCP's `kangentic_list_workflows` with `includeFinished` |
| `list_open()` | Every workflow not finished, newest first: the picker's rows |
| `list_supersessions()` | Every task a started workflow (running, paused or done) replaced at Start, as `{ source_task_id, workflow_id, title, color_slot }` with the workflow's current title. Read from `task_moves`: the source's latest move into a Done column must be Start's (origin `workflow`, reason beginning `SUPERSEDED_MOVE_REASON_PREFIX`, at or after `started_at`), credited to the workflow that started last at or before it. A source that left To Do before Start and was completed by hand is not listed |
| `has_active()` | One indexed probe for a running or paused workflow, the engine's fast path for a board with no workflow to read. Its statement is prepared once per connection, since the engine asks it of every open board on every pass |
| `create({ title, brief, source_task_id })` | A new not-started workflow with an empty plan, "Untitled workflow" when no title, and the first free color slot |
| `save_draft(id, draft, { title, expected_revision })` | Replace a not-started workflow's plan (and title). A stale `expected_revision` is refused with a `StaleWorkflowRevision` error, so the user's edits since the caller read it win. A stored plan that will not parse reads as an empty one, so it is never replaced: the save is refused with the reason, `write_draft_layout` and `write_adopted_draft` skip their write, and the text stays in the row |
| `write_draft_layout(id, draft)` | Store where hands placed a not-started workflow's cards, leaving the revision alone: a card move changes no plan |
| `rename(id, title)` | Rename, bumping the revision |
| `mark_started(id)` | Running, the plan spent (its tasks now exist), `started_at` stamped |
| `set_state(id, state, reopened_tasks?)` | Running, paused or done; done stamps `finished_at`, paused stamps `paused_at`, and any other state clears it. A pause a reopen made passes its `reopened_tasks`, stored in `reopened_tasks` in the same write; every other state, and a pause with none, clears it |
| `set_reopened_tasks(id, entries)` | Replace a reopen-paused workflow's list of reopened tasks, or null to forget it so the pause stands as a manual one |
| `bump_revision(id)` | Any change to a started workflow's tasks, links or routes |
| `set_agent_conversation(id, conversation)` | The workflow agent's conversation (`agent_name`, `agent_session_id`, `agent_cwd`, and `agent_cli_target` when its CLI ran in a WSL distro), or null to forget it so the next open starts a new one. A null `agent_session_id` records an agent whose id is not known yet. The revision stays |
| `forget_agent_session_id(id)` | Clear `agent_session_id` only, after a resume finds no conversation: the agent stays recorded, so the next start continues from the saved plan. The revision stays |
| `add_agent_read_project(id, project_id)` | Let the workflow agent read another registered project from now on; false when it already could. The revision stays |
| `set_agent_grid(id, grid)` / `get_agent_grid(id)` | The workflow agent's last PTY grid (`agent_pty_cols/rows`), or null before it has one. The revision stays |
| `write_adopted_draft(id, draft)` | Store a not-started workflow's plan with the legacy whole-workflow plan approval copied onto its tasks, leaving the revision alone: what each task gets did not change |
| `clear_legacy_plan_approval(id)` | Clear the legacy whole-workflow `plan_approval` once every task has its copy. The revision stays |
| `delete(id)` | Delete; its links cascade |

## TaskLinkRepository

Operates on the workflow's home project DB. Either end of a link can be a task in another
project's database, so nothing here reads a task.

| Method | Description |
|--------|-------------|
| `list_for_workflow(workflow_id)` | A workflow's links, oldest first |
| `list_blockers_of(blocked_task_id)` | What a task waits for |
| `list_blocked_by(blocker_task_id)` | What waits for a task |
| `insert(link)` | Add a link; the same pair twice returns the link already there |
| `delete(blocker_task_id, blocked_task_id)` | Remove one link; true when there was one |
| `delete_for_task(task_id)` | Every link naming a task, either end (Remove from workflow) |
| `delete_for_project(project_id)` | Every link with an end on a deleted project's board; returns the workflows that lost one, read in the same transaction |

## IssueLinkRepository

The tracker issues a task or a Backlog item is linked to (`task_issue_links`, #1317). An owner is
`{ task_id }` or `{ backlog_task_id }`, and every method writes exactly that one column.
`TaskRepository` and `BacklogRepository` call it from their own create, update and delete, so a
caller rarely needs it directly.

| Method | Description |
|--------|-------------|
| `list(owner)` | An owner's links in the order added |
| `add(owner, links)` | Append links, skipping an issue the owner already has (`issue_link_key`, then `INSERT OR IGNORE` on the url), and an issue repeated in the batch once; returns how many were added |
| `remove(owner, urls)` | Remove links by url; returns how many |
| `apply(owner, changes)` | Removes, then adds, so one save can take a link off and put it back; true when anything changed |
| `list_untitled(limit, skip_urls)` | Links with no title yet, one per url, newest first, past the urls an earlier pass found unanswerable, for the lookup pass on project open |
| `set_title(url, title)` | Fill the title on every row of that url still without one; returns the task ids it changed |
| `move_all(from, to)` | Hand an owner's links to another owner (promote, demote) |
| `delete_all(owner)` | Remove an owner's links, from its delete |

## ActionRepository (legacy, still present)

The reader and writer for `actions` and `swimlane_transitions`. No move path reads these two tables. One
caller remains: `crates/main/config/src/config/board/apply.rs` still reconciles a `kangentic.json` that
carries the legacy `actions` and `transitions` keys, so a file written by an older build keeps those
rows. That is why `BoardConfig.actions` and `.transitions` are optional. The upkeep of a database open
reads and rewrites the tables with its own SQL.

## SessionRepository

Operates on a per-project DB.

| Method | Description |
|--------|-------------|
| `insert(record)` | Insert a new session record. Caller provides the `id` (PTY session ID = DB primary key, enabling unified session identity across the in-memory PTY layer and the database). `cli_target`, `start_head_sha` and `account_id` are optional and default to NULL. `transcript_path` is optional too: the path the session's agent had already reported, which comes first, ahead of the path inherited from the same conversation's newest row. |
| `set_transcript_path(id, transcript_path)` | Write the transcript path the agent's status line reported, replacing any the row holds. Returns whether a row was written (a Command Terminal has none). |
| `fill_transcript_path(id, transcript_path)` | Write the transcript path the agent's SessionStart hook named, only on a row whose path is NULL. For the session its status line never reached. Returns whether a row was written. See the [`sessions` table](session-tables.md#sessions-table). |
| `update_metrics(id, metrics)` | Save the metric columns from a session's telemetry. A null cost, token count, model, duration or occupancy (`used_percentage`) keeps the value the record holds (an agent taken back from an SSH host keeps its record and has no usage until it reports); the tool count, tool breakdown and compaction count are written as given |
| `compare_and_update_status(id, expected, to, change)` | Update the status with optional `exit_code`, `suspended_at`, `exited_at`, `suspended_by`, only when the row's status is one of `expected`, so two writers cannot both win (a suspend and the PTY's exit). The change can clear `agent_session_id`. True when the row changed. |
| `update_applied_settings(id, applied)` | Write `applied_model` and `applied_effort`, only the fields given, at a spawn or resume. `null` means no flag. |
| `carry_open_turn(from_record_id, to_record_id)` | Hand a recovery resume's new record the turn the restart cut off, and take it off the old one. Returns what was carried, or null. |
| `take_carried_owner_turn(id)` | Read and clear that carried turn at once. |
| `find_by_any_id(session_id)` | The newest record whose `id` or `agent_session_id` is `session_id`. |
| `get_resumable()` | Get suspended agent sessions that can be resumed (any `session_type` except `run_script`) |
| `get_interrupted_exited()` | Agent records that exited with a non-zero code, have an `agent_session_id`, and are the newest of their task, `session_type` and track. Startup recovery resumes these as interrupted. |
| `mark_all_running_as_orphaned()` | Mark all `running` sessions as `orphaned` (crash recovery on startup) |
| `mark_running_as_orphaned_excluding(exclude_task_ids, keep_session_ids)` | Same as above (`running` and `queued`) but skips sessions whose task_id is in the exclusion set (a task with a session that is alive) and sessions whose id is in `keep_session_ids` (a record whose agent runs on an SSH host and is waiting to be taken back) |
| `get_running_remote()` | Agent sessions recorded `running` whose `cli_target` names an SSH host (any `session_type` except `run_script`). Startup asks the host about each before it orphans or resumes one |
| `get_orphaned()` | Get orphaned agent sessions (any `session_type` except `run_script`) |
| `list_ids_for_task(task_id)` | The ids of a task's records, which name its `.kangentic/sessions/<id>` folders. Read before `delete_by_task_id`, for `remove_session_folders`. |
| `delete_by_task_id(task_id)` | Delete all session records for a given task |
| `get_latest_for_task(task_id)` | Find the most recent session record for a task (by `started_at` DESC) |
| `get_latest_for_task_by_type_and_isolation(task_id, session_type, isolated_swimlane_id)` | The newest record of one agent's `session_type` on one track (`null` is the main session), by `started_at` DESC, passing over an exited record with no `agent_session_id` that Kangentic's own marks prove never ran (`agent_never_ran_at`, `prompt_owed_swimlane_id` or `owed_messages` set). Such a record is a queued start that was ended, or one a wrong settle once wiped, and stopping at it started the task fresh over older records that still name its conversation. A record with no id and no such mark is not passed over, so an agent whose id was never captured still starts fresh. The resume lookup: the board spawn's intent, startup recovery's record choice, and `resume_for_agent`, which swaps in the running agent's own record when the one recovered belongs to another agent. |
| `list_for_task_newest_first(task_id)` | All session records for a task, newest first. Used by `capture_git_churn` to enumerate the full record-id list for `set_task_git_stats`. |
| `list_task_report_records(task_id)` | Every record of a task, newest first, with only the columns the completed task view's report reads (`TaskReportSessionRecord`). Leaves out `prompt` and `command`, which the report never reads. |
| `get_latest_agent_session_for_task(task_id)` | The newest record of a task that has an `agent_session_id`, with only `session_type`, `agent_session_id`, `cwd`, `cli_target` and `transcript_path`: what the completed task view's last-message read needs to find the transcript, in a WSL distro's home when the CLI ran there, or at the reported path when a resumed conversation sits outside the folder its cwd maps to. Skips a newer record with no conversation id. |
| `list_cli_targets_of_tasks(task_ids)` | The distinct stored `cli_target` JSON values the given tasks' sessions ran under, null left out. The task reap runs its in-distro pass in each WSL distro they name, which a session that ended before a restart still does. Queried in chunks, under SQLite's limit on bound parameters. |
| `get_held_paused_task_ids()` | Get task IDs whose latest session is a held pause (`suspended_by` in `HELD_PAUSE_SOURCES`: `user`, `auto`, `low_memory`) |
| `list_isolated_since(task_id, since_iso)` | The task's isolated-column sessions (`isolated_swimlane_id IS NOT NULL`) that started at or after `since_iso`, oldest first, with only `id`, `isolated_swimlane_id`, `agent_session_id`, `start_head_sha` and `started_at` (`IsolatedRunRecord`). What ran while the task's main conversation was away, for its return recap ([Resume](../architecture/sessions/resume.md#a-return-to-the-main-conversation-opens-on-a-recap)). A column re-entered after a send-back, and two isolated columns in a row, are each one of them. |
| `list_all_session_ids()` | Get all distinct session record IDs (for stale session directory cleanup) |
| `update_git_stats(id, stats)` | Update `lines_added`, `lines_removed`, `files_changed` for a single session record, unconditionally. |
| `mark_launch_failed(id)` | Stamp `launch_failed_at` on a launch found never to have started. A fresh launch is stamped by the `agent-never-started` and `agent-start-refused` listeners under the task lock, before the PTY goes down, and by the `exit` listener's park of a launch whose shell died before its typed line ran (`park_exited_launch`). A resume whose CLI named a missing conversation, with no turns in its lineage, is stamped by `crates/main/ipc/task-lifecycle/src/agents/resume_miss.rs` after the pause lands. A record on an SSH host is never stamped there: it answers `host_retry` and keeps its retry, whose resume check asks the host. |
| `mark_agent_never_ran(id)` | Stamp `agent_never_ran_at` on the record whose fresh launch minted its agent session id and ended, or waits queued, with its CLI never run, or ended with its agent never seen and no transcript of it found. Writes only a row with an id no other row of its task holds and no stamp yet, so a resume is never stamped and a second call keeps the first time. True when it wrote. |
| `clear_agent_never_ran(id)` | Take `agent_never_ran_at` off a queued record as it is promoted to running (`SessionLifecycle.promote`). |
| `mark_conversation_missing(id)` | Stamp `conversation_missing_at` on a resume whose CLI named a missing conversation that had turns, when every transcript path its lineage recorded is confirmed missing. Called by `resume_miss.rs` under the task lock, after the pause lands. |
| `mark_prompt_owed(id, swimlane_id)` | Stamp `prompt_owed_swimlane_id` on a queued resume whose command carries its column's message. Writes only a `queued` row with a non-empty `prompt`. True when it wrote. |
| `mark_messages_owed(id, swimlane_id, messages)` | Write `owed_messages` on a queued start that still has to type them. Writes only a `queued` row. True when it wrote. |
| `clear_queued_marks(id)` | Take `prompt_owed_swimlane_id`, `owed_messages` and `queued_at` off a queued record as it is promoted to running (`SessionLifecycle.promote`). |
| `set_start_blocked_reason(id, reason)` | Record why a start never reached an agent (`start_blocked_reason`), so startup recovery can carry it onto a placeholder. |
| `update_pty_grid(id, grid)` | Write `last_pty_cols` / `last_pty_rows` for one record. Called from the `pty-resize` listener (`crates/main/ipc/task-handlers/src/sessions/session_grid_persistence.rs`). Matches no row for a spawn announced before its insert, or for a Command Terminal session; both are harmless no-ops. |
| `list_earlier_run_records(task_id, isolated_swimlane_id, exclude_record_id)` | Every record on a session track (the task plus its isolated swimlane, null = main, any agent) except the live one, oldest first. Selects only the columns the track's totals and the Tokens fill read (`EarlierRunRecord`), since the tool-call popover reads its track on every tool call. |
| `get_earlier_run_tool_totals(task_id, isolated_swimlane_id, exclude_record_id)` | The summed `tool_call_count` and merged `tool_breakdown` of those records: what the context bar adds to the live run. |
| `has_earlier_record_of_conversation(record_id, agent_session_id)` | Whether an earlier record shares this record's agent conversation, making it a resume. Gates the run-end count backfill for agents that cannot scope a transcript read. |
| `merge_transcript_result_tokens(id, result_tokens_by_tool)` | Set transcript-derived `resultTokens` onto a record's stored rows by tool name, touching nothing else. Sets, never adds, so two writers of the same run cannot double it. |
| `mark_result_tokens_read(id)` | Stamp `result_tokens_read_at` after a Tokens read that answered but left the record nothing to keep. |
| `list_tool_breakdown_record_ids()` | Ids of exited or suspended records that hold a `tool_breakdown`, oldest first: the rows the one-time duration repair replays. |
| `patch_tool_breakdown_durations(id, replayed)` | Replace a record's per-tool `totalDurationMs` and `waitedCount` with replayed ones, only for a tool whose call and interrupted counts match. True when the row changed. |
| `set_task_git_stats(record_ids, canonical_record_id, stats)` | Mirrors `UsageHistoryRepository.set_task_git_stats`: writes churn to `canonical_record_id` only and zeros every other id in `record_ids`, so `get_summary_for_task` / `list_all_summaries`'s `SUM(lines_added)` reflects the branch's actual churn instead of double-counting it across `--resume` records. |
| `get_summary_for_task(task_id)` / `list_all_summaries()` | One task's `SessionSummary`, or every task's keyed by id, from one shared statement: per conversation the `MAX` of the running cost and runtime, then summed across conversations; tokens from each conversation's latest row that reported tokens; churn over every row. The task's Design agent spend (#1453), the highest `design_agent_usage` reading per conversation summed, is added to the cost and carried apart as `designAgentCostUsd`, and a task whose only spend is its Design agent still gets a summary, with zero counters. See the `total_cost_usd` paragraph under the [`sessions` table](session-tables.md#sessions-table). |

## AttachmentRepository

Operates on a per-project DB. Manages both database records and files on disk under `<project_path>/.kangentic/tasks/<task_id>/attachments/`.

| Method | Description |
|--------|-------------|
| `list(task_id)` | All attachments for a task ordered by `created_at` ASC |
| `get_by_id(id)` | Single attachment by ID |
| `add(project_path, task_id, file)` | Decode base64 data, write file to disk, insert DB record. Filename is sanitized and prefixed with the attachment UUID. |
| `remove(id)` | Delete file from disk and DB record |
| `delete_by_task_id(task_id)` | Delete all attachments for a task (files + DB records). Attempts to clean up empty directories. |
| `get_paths_for_task(task_id)` | Get file paths for all attachments on a task (for passing to Claude CLI) |
| `get_data_url(id)` | Read file from disk and return as a `data:` URL with the correct media type. A file that is gone is a refusal, so it is not reported as an error |
| `rewrite_path_prefix(old_prefix, new_prefix)` | Rewrite every row's `file_path` under the old project folder to the new one, archived tasks included. Called by project relocation |
| `heal_moved_files(project_path)` | Point a row outside `project_path` whose file is gone at the same file under `project_path`'s task folder, when it is there. Run once per cold open for rows a relocation wrote before `rewrite_path_prefix` existed. Rows already under the project cost no disk read |

The shared upkeep behind the last three (prefix rewrite, heal, missing-file refusal) lives in
`attachments.rs` and `paths.rs` and serves both attachment tables.

## BacklogRepository

Operates on a per-project DB. Manages items in the Backlog View staging area.

| Method | Description |
|--------|-------------|
| `list()` | All backlog items ordered by position ASC |
| `get_by_id(id)` | Single backlog item by ID |
| `create(input)` | Insert at the end (next position) |
| `update(input)` | Partial update - only provided fields are changed |
| `delete(id)` | Delete and shift positions to keep them contiguous |
| `reorder(ids, moved_id?)` | Set positions from ordered array of IDs. An optional `moved_id`, the row a drag moved, also has its `updated_at` stamped; the rows it displaces keep theirs |
| `bulk_delete(ids)` | Delete multiple items and reindex positions |
| `rename_label(old_name, new_name)` | Rename a label across all items |
| `delete_label(name)` | Remove a label from all items |
| `remap_priorities(mapping)` | Remap priority values across all items using a mapping |

## TranscriptRepository

Operates on a per-project DB. Manages ANSI-stripped session transcripts, stored as ordered pieces
in `session_transcript_chunks`; a legacy `session_transcripts` row not yet converted reads as the
oldest part. While such a row exists, every reader leaves out the pieces its conversion has
written so far (below seq 0, stamped with the row's `created_at` or `updated_at`), so a read
during the conversion returns that text once.

| Method | Description |
|--------|-------------|
| `append_chunk(session_id, chunk)` | Insert one flush as the session's next piece (`seq` one past the last, never below 0), with its character and byte counts |
| `get_transcript_text(session_id)` | The whole transcript, oldest first: any legacy row, then the pieces in `seq` order. Null when nothing was captured |
| `get_transcript_tail(session_id, max_chars)` | The last `max_chars` characters plus the full length, size and dates. Reads the newest pieces until the budget is met, then a legacy row's own tail (`substr`) only if the budget still wants more, so a multi-MB transcript is never materialized |
| `get_size_bytes(session_id)` | The transcript size in bytes (the pieces' sums plus any legacy row) without loading the content |

## HandoffRepository

Operates on a per-project DB. Tracks cross-agent context handoffs.

| Method | Description |
|--------|-------------|
| `insert(record)` | Insert a new handoff record |
| `update_to_session(id, to_session_id)` | Update the target session ID after the handoff spawn completes |
| `list_by_task_id(task_id)` | List all handoff records for a task (ordered by `created_at` ASC) |
| `get_latest_for_task(task_id)` | Get the most recent handoff record for a task |
| `get_by_from_session(session_id)` | Forward lookup: where did this session's context go? |
| `get_by_to_session(session_id)` | Backward lookup: where did this session's context come from? |

## SentSessionMessageRepository

Operates on a per-project DB. The log of every message sent to a task's agent, and the store for messages held for a task with no running agent. Every status change on a held row is a compare-and-swap on `status = 'held'`, so a clear that ran first is never undone.

| Method | Description |
|--------|-------------|
| `insert(session_id, caller, message, status, error)` | Record one send attempt against a session; `task_id` comes from the session row. Returns null and writes nothing when the session does not exist |
| `insert_held(task_id, caller, message, template)` | Hold a message for a task's next agent: a `held` row with a NULL `session_id` |
| `list_held_for_task(task_id)` | A task's `held` rows, oldest first, the order they go out in |
| `mark_delivered_from_hold(ids, session_id)` | Mark held rows `delivered_from_hold` and record the session that got them |
| `mark_held_failed(ids, error)` | Mark held rows `failed` when delivery began and did not finish |
| `mark_cleared_for_task(task_id)` | Mark every row still `held` for the task `cleared` |
| `list_for_session(session_id)` | Every send attempt against a session, oldest first |
| `list_for_task(task_id)` | Every send attempt across all of a task's sessions, held rows included |
| `newest_landed_at(target, caller_session_id)` | Epoch ms of the newest `delivered` or `queued` row to a task agent's session or a task's Design agent, from that caller when one is named, else from any. Null when there is none. `kangentic_wait_for_turn` reads it for its default `since` |

## SessionTypedMessageRepository

Operates on a per-project DB. What Kangentic itself typed into a session, as hashes, so a Text match on the user's message never reads it as the user's (#1078). `typed_message_key()` is the key: a SHA-256 of the text after `normalize_for_match`, or null for text with no words.

| Method | Description |
|--------|-------------|
| `record(session_id, text)` | Record one typed text, then prune the session to its newest 50 rows. Returns false and writes nothing for text with no words or a session with no row |
| `keys_for_session(session_id)` | Every recorded key for a session, as a set |

## BacklogAttachmentRepository

Operates on a per-project DB. Manages both database records and files on disk under `<project_path>/.kangentic/backlog/<backlog_task_id>/attachments/`. Mirrors `AttachmentRepository` for backlog tasks.

| Method | Description |
|--------|-------------|
| `list(backlog_task_id)` | All attachments for a backlog task ordered by `created_at` ASC |
| `get_by_id(id)` | Single attachment by ID |
| `add(project_path, backlog_task_id, file)` | Decode base64 data, write file to disk, insert DB record. Syncs `attachment_count` on the parent backlog task. |
| `remove(id)` | Delete file from disk and DB record. Syncs `attachment_count`. |
| `delete_by_task_id(backlog_task_id)` | Delete all attachments for a backlog task (files + DB records). Attempts to clean up empty directories. |
| `get_paths_for_task(backlog_task_id)` | Get file paths for all attachments on a backlog task |
| `get_data_url(id)` | Read file from disk and return as a `data:` URL with the correct media type. A file that is gone is a refusal |
| `rewrite_path_prefix(old_prefix, new_prefix)` | Same as `AttachmentRepository`'s, for `backlog_attachments` |
| `heal_moved_files(project_path)` | Same as `AttachmentRepository`'s, against `<project_path>/.kangentic/backlog/<backlog_task_id>/attachments/` |

## UsageHistoryRepository

Operates on a per-project DB. Append-only ledger of finalized session usage. Decoupled from `sessions` and `tasks` so lifetime cost and token totals survive task deletion, bulk-archive, and revert-to-backlog.

| Method | Description |
|--------|-------------|
| `record_session_usage(input)` | Insert or UPSERT a history row keyed by `session_record_id`. UPSERT updates cost / tokens / duration / tool count / model / compaction-count fields on conflict but intentionally excludes git stat columns from the `DO UPDATE SET` clause (those are owned by `set_task_git_stats`). Called from `capture_session_metrics` whenever `usage` is defined - including subscription-user sessions where `cost = 0` with real token counts. Takes the agent's RAW cumulative cost/duration readings plus the conversation lineage, then rewrites this leg AND every later leg of that lineage into per-leg deltas via `LINEAGE_DELTA_SET_SQL` (see the per-leg-delta paragraph in the [`usage_history` table](session-tables.md#usage_history-table) for why a flat SUM of the raw readings double-counted every `--resume`). Token columns hold the per-capture context-window SNAPSHOT, which is not a token count either; the dashboard reads `conversation_turn_usage` for tokens. |
| `update_git_stats(session_record_id, stats)` | Update `lines_added`, `lines_removed`, `files_changed` for a single history row, unconditionally. Silent no-op if no row exists for the given `session_record_id`. Superseded as the churn-write entry point by `set_task_git_stats` below; kept as the low-level single-row primitive. |
| `set_task_git_stats(record_ids, canonical_record_id, stats)` | Write git churn to exactly ONE row per task lineage: `canonical_record_id` gets `stats`, every other id in `record_ids` is zeroed. Called from `capture_git_churn` in `crates/main/ipc/handlers/src/tasks/git_stats_capture.rs`, fired on every session finalization (suspend, move, handoff, respawn, natural exit) - not just move-to-Done - alongside the matching `SessionRepository.set_task_git_stats` call. Prevents the dashboard's flat SUM from double-counting a branch's cumulative churn across `--resume` records; a canonical row with no history entry (no row changed) leaves siblings untouched rather than zeroing a real earlier capture. `capture_git_churn` writes nothing once the work has landed: when the task's `pr_state` is `merged`, or the task is archived and a non-zero capture is already stored. A branch reset onto its base after a merge would otherwise measure only what landed on top: one dogfooding task stored +38 -1 over its real +52,801 -2,054. |
| `get_usage_totals(window)` | One-row SUM/COUNT/MIN/MAX aggregate over the `[since, until)` window (a window with no start is "All Time"). Feeds the dashboard KPI totals, previous-period deltas, and per-project summaries. All read queries here filter on `session_started_at` (when work happened), not `recorded_at` (when metrics flushed), so Today/Week/Month semantics are preserved across midnight boundaries. |
| `list_usage_rollup(window, turns)` | `GROUP BY (model_id, model_display_name, agent, effort)` rollup over the window, ordered by each combo's earliest session. Feeds the by-model / by-agent / by-effort breakdowns (base-model-id merging runs afterwards, over one row per combination). COST comes from `usage_history` (the per-leg deltas); TOKENS come from a `conversation_turn_usage` CTE LEFT JOINed on the session and filtered `subagent_id IS NULL`, which is why `turns` carries the window a second time: the two ledgers key it differently (`session_started_at` ISO here, `ts` integer there). Known gap: a turn whose session has no ledger row in the window is dropped by the join, so a breakdown's tokens can fall slightly short of the Tokens tile, which counts every turn. |
| `list_design_agent_groups(window, turns)` | The window's Design agent sessions (#1453): the ledger rows whose `session_record_id` is in `design_agent_usage`, grouped by agent, model and effort, with cost from the per-leg deltas, tool calls, a session count, and tokens from the same turn-ledger CTE as `list_usage_rollup`. Feeds the Usage page's Designers card through `fold_design_agent_usage` (`crates/main/usage-stats/src/design_agent_usage.rs`). These rows are already in every other read here. Empty when `design_agent_usage` does not exist, since the search worker opens databases unmigrated. |
| `list_usage_cost_groups(window, group_ms)` | Window rows grouped to fixed UTC buckets of `group_ms` (15 minutes) per model - the cost-series input, folded to local chart buckets by `crates/main/usage-stats/src/bucketing.rs`. |
| `count_sessions_represented(window, session_record_ids)` | COUNT of the given `session_record_id`s already in the window's ledger - the live-session dedup for the SESSIONS KPI. |
| `sum_sessions_represented(window, session_record_ids)` | The cost/token sibling of the COUNT above: how much the window's ledger ALREADY holds for those same live ids, returned as `UsageDashboardStats.liveLedgerBaseline`. The page subtracts it before layering its in-memory overlay, because the 45s metrics timer has already written a running session's reading into the ledger; without it the Cost tile counted every running session twice and floated above the breakdowns, which get no overlay. |

The aggregation is in SQL, so the work outside the database grows with the number of buckets, not with the number of rows. The remaining folds live in the functions of `crates/main/usage-stats/src/bucketing.rs`, consumed by the `USAGE_GET_DASHBOARD_STATS` handler and the `kangentic_get_usage_stats` MCP tool through `UsageStatsService`. The active and waiting time KPIs (`activeMs`, `waitingMs`, `activeSessionsCovered`) come from the activity-interval ledger instead, through `ActivityIntervalStore.activity_totals` ([Activity engine](../architecture/activity/activity-engine.md)).

Each read is a search worker call (`usage.read`), so two failures look alike and are handled apart. In an app-wide read, a project whose database read fails is listed in `skippedProjects`, and none of its reads reach the totals, because a project's reads join them only after every one has answered. A `RetrievalUnavailableError` is not that project's fault, since the worker answers every project or none. The service stops at the first one, logs a single line, and flags the payload `indexRestarting`. The dashboard keeps its last figures under one line saying the index is restarting, and its regular refetch picks the worker back up. The MCP tool returns an error.

## DesignAgentUsageRepository

Operates on a per-project DB. What each Design agent session spent (#1449), in the [`design_agent_usage` table](session-tables.md#design_agent_usage-table). A Design agent has no `sessions` row, so the task's session readers never see it. Since #1453 the capture also writes each session to `usage_history`, and three readers use this table to tell the Design agent's spend apart: `SessionRepository`'s task summaries (`designAgentCostUsd`, the highest reading per conversation summed, guarded on the table existing), the task report's Design row (`list_for_task`), and `UsageHistoryRepository.list_design_agent_groups`.

| Method | Description |
|--------|-------------|
| `record(input)` | Insert or UPSERT one session's latest readings, keyed by its PTY session id. Called by `DesignAgentUsage::capture` (`crates/main/artifacts/src/artifacts/design_agent_usage.rs`) from the 45 s metrics snapshot, the quit path and each Design agent end. A conversation id, agent, model, effort or duration the capture no longer has keeps the stored one |
| `list_for_task(task_id)` | A task's Design agent sessions, oldest first |

## DesignGuideDeliveryRepository

Operates on a per-project DB. Which conversations already have the design guide, in the [`design_guide_deliveries` table](session-tables.md#design_guide_deliveries-table), so the guide is sent once per conversation, read through `has_guide`.

| Method | Description |
|--------|-------------|
| `has_guide(conversation_id)` | Whether the conversation has a guide, whichever text it was |
| `record(conversation_id, guide)` | Upsert the conversation's row with the guide's hash, and prune rows older than 30 days (`GUIDE_DELIVERY_KEPT_MS`) |
| `forget(conversation_id)` | Drop the row, when the conversation compacted or the message that carried the guide never went in |

## DevPortRepository

Operates on the global DB, like `ProjectRepository`. Deliberately
narrow: every method has a live caller, and reads this table could support but
nothing asks for are left unwritten rather than kept warm.

| Method | Description |
|--------|-------------|
| `list_for_task(task_id)` | Every port a task holds, lowest first |
| `get_by_task_id(task_id)` | The task's lowest-numbered reservation, or null (what `{{port}}` resolves to) |
| `get_by_port(port)` | The reservation on a port, or null |
| `claim(port, project_id, task_id)` | `INSERT OR IGNORE`; false when the port was taken between the caller's probe and this write, so a racing allocator retries the next candidate instead of failing |
| `release_by_task_id(task_id)` | Release every port a task holds |

Project removal releases that project's ports too, but does so with raw SQL inside
`ProjectRepository.delete`'s transaction (both tables live in the global DB and the
delete has to be atomic with it), so there is deliberately no `release_for_project`
here.

Every method above **fails soft**: if the global database cannot be opened, each
returns its empty answer (`[]`, `null`, `false`) and logs once, rather than
failing. That is a design property, not a convenience. This table is in the
GLOBAL database while its callers are per-project TASK paths - resolving
`{{port}}`, deleting a task - so an error here would take an unrelated task
operation down with it. A row is advisory anyway (the bind probe is the
authority), so "the ledger is unreachable" correctly reads as "this task holds
no reservations".

## AgentAccountRepository

Operates on the global DB, over the
[`agent_accounts` table](storage-model.md#agent_accounts-table). The connection is
passed in, so tests run on an in-memory one. Unlike `DevPortRepository`, it
does not fail soft: a failed read or write returns its error to its caller, the account service.

| Method | Description |
|--------|-------------|
| `list()` | Every account, by agent and then `position` |
| `list_for_agent(agent)` | One agent's accounts in run order |
| `get_by_id(id)` | One account, or null |
| `insert(input)` | Add an account at the bottom of its agent's list, `status` `ok` unless given, and return it |
| `update_identity(id, identity)` | Write the `email`, `org_id`, `plan` and `status` the CLI reported |
| `set_folder_path(id, folder_path)` | Point a folder account at another folder, one that now holds its login |
| `clear_usage(id)` | Clear `last_usage_json`, `last_usage_at`, `absent_windows_json` and `usage_source`, read for a login the row no longer names |
| `update_status(id, status)` | Write `status` alone |
| `set_refusal(id, refused_at, text)` | Mark the account refused for its plan (`refused_at`, `refused_text`). The first refusal's time stays; words replace the stored ones, and a mark with none keeps them |
| `clear_refusal(id)` | Clear `refused_at` and `refused_text`: the provider answered a turn on the account again, or its home took another login |
| `picked_for(agent)` | The account Switch to picked for the agent under Automatic order (`picked_at`), or null |
| `set_pick(agent, id)` | Make the account the agent's one pick, clearing any other, in one transaction |
| `clear_pick(agent)` | Clear the agent's pick; true when there was one |
| `clear_all_picks()` | Clear every agent's pick (Order is Manual, which holds none); true when there was one |
| `set_history_private(id, history_private)` | Record whether the account keeps its own prompt history |
| `hide(id)` | Remove the agent's own login (`default` rows only) from the list: set `hidden_at`, drop its pick and keep its name in `removed_agent_accounts`, in one transaction. A row already hidden is left as it is |
| `reveal(id)` | List a hidden own login again: clear `hidden_at` and forget the name `hide` kept. A listed row is left as it is |
| `removed_names()` | The name each removed account had, by its id, from `removed_agent_accounts` |
| `update_usage(id, windows, absent_window_ids?, source?)` | Write the account's last usage windows (`last_usage_json`) and stamp `last_usage_at`. `absent_window_ids`, from an idle read or a live report that brings a window back, replaces `absent_windows_json`; left out, the column keeps its value. `source` `idle` sets `usage_source` to `idle`; `live` sets `live` only on a row with no reading and no source; left out, the column keeps its value |
| `usage_source_of(id)` | What stored the account's readings (`usage_source`): `idle`, `live`, or null when unknown |
| `reorder(agent, ordered_ids)` | Rewrite one agent's positions to the given order, 1-based, in one transaction. Ids not listed keep their order after the listed ones |
| `delete(id)` | Delete the row and close the gap in its agent's positions. The account's folder and login stay on disk |

## Other repositories

| Repository | Database | What it holds |
|---|---|---|
| `ProjectGroupRepository` | global | The groups of the project list |
| `SshHostRepository` | global | The SSH hosts, removed ones included |
| `CommandTerminalHistoryRepository` | project | [`command_terminal_history`](session-tables.md#command_terminal_history-table) |
| `RemoteCommandTerminalRepository` | project | [`remote_command_terminals`](session-tables.md#remote_command_terminals-table) |
| `RemoteItemCacheRepository` | project | [`remote_item_cache`](board-tables.md#remote_item_cache-table) |
