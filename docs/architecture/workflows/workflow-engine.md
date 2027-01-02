---
type: Reference
title: Workflow engine
description: "How the workflow engine runs linked tasks: the pure planning part and the engine around it, wake-ups coalesced to 150 ms with no polling, the boot probe that opens only projects a workflow touches, starts as a task move with origin workflow, step checks, Waits and the recovery of a step that did not finish, the memory gate its nudges wait in, the hung-turn check, the move lock, and project-delete cleanup."
tags: [workflows, engine, scheduling]
sources:
  - resource: crates/main/workflows/
  - resource: crates/shared/domain/src/workflows/route.rs
  - resource: crates/shared/domain/src/workflows/prompt.rs
  - resource: crates/shared/domain/src/workflows/lock.rs
  - resource: crates/shared/domain/src/workflows/refusals.rs
  - resource: crates/shared/content/src/automations/final_line_match.rs
  - resource: crates/main/pty/lifecycle/src/turn_settled.rs
---
# Workflow engine

A workflow is a set of linked tasks that run through their boards on their own (#732). It lives in
its home project's database with its links (`workflows`, `task_links`); its tasks live on their own
boards. A task's route (the columns it visits) is one pure shared module,
`crates/shared/domain/src/workflows/route.rs`, and so is who may move a workflow task,
`lock.rs` beside it, which the core and the board both ask. Every refusal sentence is in
`refusals.rs` there. Each is one `Text`: the core sends it in English, and the screens show it
translated, so the two differ in a translated locale.

```
crates/main/workflows/src/
  workflow_engine_core.rs  # pure: what is ready, start order up to free slots, completion, links to drop, loops
  engine.rs, engine/       # the engine: wake-ups, debounce, read every running workflow, carry out the plan
  announce.rs              # the quiet board reload after a workflow writes a board, and the workflow:completed push
  project_probe.rs         # what an unopened project holds that the engine reads, on a connection of its own
  lock_check.rs            # reads the databases and config the lock needs
  step.rs                  # a workflow task's own step at a turn end (the Automation agent judges it), and its verdict
  step_condition.rs        # the step's built-in condition, told the route (the last column asks only "waiting on you?"),
                           #   the second ask of what a stalled agent is stuck on, and the column's exit rows' verdict
  wait.rs                  # where a task's card waits for the user: Board Waits read from the rows, Asked Waits
                           #   stored on the task, waits_at, and the checks on a wait list
  recovery.rs, nudge.rs    # a task whose step did not finish: re-judge, nudge, or one notice, on a schedule that ends
  recovery_state.rs        # the tasks under recovery and the held moves, for the move path, the idle sweep and Pause
  memory_gate.rs           # one queue for nudges: none while memory reads low, one at a time, paced
  hang_check.rs            # a turn shown working that has written nothing past its agent's limit: interrupt, or tell
  service.rs, service/     # create, save the plan, start, pause, resume, link, route, remove, send back, delete,
                           #   and the screens' read model and edits (screen_read.rs, screen_edit.rs)
  service/lanes.rs         # a project's columns, and the one board a task or a planned task is on
  service/board_remap.rs   # a task's route and Asked Waits on the board it moves to, and the refusal of a move
                           #   that would drop a Wait still ahead of it
  reopen.rs                # a person's move out of Done: the pause around it, its undo, and the resume once it is back
  home.rs                  # the workflow a task is in, read in its home, never creating a gone home's database,
                           #   whether it is paused, and whether a To Do task never started
  changed.rs               # the coalesced workflow:changed push, to every window that shows a workflow
  prompt_facts.rs          # what {{workflow_xml}} tells a workflow task's agent
  tasks.rs                 # every created task of a workflow, across projects, the other projects it plans on,
                           #   and whether a link's missing end is gone or still holds
  project_removal.rs       # what a project delete, or a removed SSH host, does to its workflows
  agent.rs, agent/         # the workflow's own agent: open, resume, pause, end, start over on a lost resume,
                           #   read access to other projects, its spend captured for Stats
  agent_record.rs          # a session record built from the workflow row, so transcript readers reach its conversation
  agent_prompt.rs          # its first message: {{columns}}, {{brief_xml}} and the project's facts, and the
                           #   continue-from-the-saved-plan message
  format.rs                # a workflow's plan as text, for the MCP tools and the continue message
  agent_effort.rs          # the effort it started at, for its Stats rows when the status line reports none
  catch_up.rs              # Resume's ask that the turn-end runner judge a live agent's last reply, as a resume does
```

A project can have several boards, and a workflow's tasks can be on any of them. Each To Do, Done, next column and
last column of a task is one of its own board, and so are the columns a route may name (`lanes.rs`). A planned task
without a board goes to the project's home board, as every plan saved by 0.76.0 or earlier does. Start refuses a plan
with a task on a board that is gone, and creates nothing. When a task moves to another board, its route and its Asked
Waits go to the columns with the same role there, or else the same name (`board_remap.rs`). A Wait that is still ahead of the task and has no
such column refuses the move. When the move fails later, the task gets its old route back.

What the crate asks of the rest of the app is a trait for each part (`app.rs` and the `*_app.rs`
files). The core connects them in `crates/main/core/src/workflows.rs`.

- **The workflow agent** that plans a workflow is a transient session with its own MCP scope; see
  [Workflow agent](workflow-agent.md).

- **A task joins a workflow where it is.** A plan's `existingTask`, a link to a task outside the
  workflow (`link_tasks`, `kangentic_add_workflow_task`'s `waitsFor`, Add blocker's board tasks) and
  Start's re-check all ask one rule, `join_refusal`: a task joins unless it is archived, in Done, in
  another workflow, or on a board with no To Do or no Done column. To Do or started does not
  matter to joining. It matters only where the task would wait: only a task in To Do (or planned)
  can be a link's waiting end, so a started task joins as a blocker. A saved plan can still make a
  started task wait, which Start then resets.

  A plan an agent saves may still make a started task wait (#1431). `started_waiters` is the one
  definition of those: taken-in tasks in a working column that wait for a task not finished. Start
  resets each to To Do with a task move (origin `workflow`) and then checks the whole plan
  again. It does so before they join, since the move lock would hold them after. `start_workflow`
  takes the ids its caller confirmed (`resetTaskIds`) and refuses, resetting nothing, when one is
  missing. The Start dialog confirms them by naming them, and an MCP call by the owner's
  [approval](../../integrations/mcp-server/task-tools.md#approving-a-reset). A reset that fails stops
  Start and names the tasks already reset. Adding a link to a started workflow, or drawing one to a
  started task in the view, is still refused.

  Start makes one exception to the Done refusal. A take-in that reached Done or the archive after
  the plan was saved, and is in no other workflow, did the plan's work on its own route, so Start
  counts it as finished instead of refusing the plan. It joins in Done, which
  the engine reads as finished, so a link where it blocks holds nothing. A link where it waits is
  dropped, as `waitsFor` leaves out a task in Done, and Start's link count is the links it wrote.
  The Start reply and the Workflows page's toast name each one. A plan whose every task is a
  finished take-in is refused, since nothing is left to run. A deleted take-in is still refused,
  and so is one that finished in another workflow, named as already in a workflow.

  A link takes its outside end in first
  (`take_into_workflow`, route following its board, its automations pause lifted) and writes the link
  second, since a link to a task outside the workflow reads as gone. So every link stays inside one
  workflow and the engine needs no notion of an outside blocker: a started task that joins is driven
  by the step check from its next turn end, as any started member is.

- **A stored project id can outlive its project.** A task's home (`workflow_project_id`), a link's
  far end and a planned task's board are ids in another record, and opening a database creates
  one for any id it is given. Those reads open only a file that exists (`existing`), which never
  creates one and reads a gone project as having nothing. A project delete first runs
  `detach_project` (`project_removal.rs`), which does to its workflows what deleting each of its tasks would.
  A workflow homed in it goes, and that workflow's tasks in other projects become ordinary tasks.
  Links in other homes that name its tasks go. A running or paused workflow homed elsewhere that
  is left with no task is deleted, but only when every project could be read. A finished one stays.
  Start refuses a plan with a task in a project that is
  no longer registered. A membership whose workflow is gone (a deleted workflow's Done tasks keep
  theirs) is no membership to a check that protects a workflow (`is_in_workflow`): such a task can
  be demoted to the Backlog, moved to another project, or join another workflow, and its Workflow
  panel says the workflow no longer exists. A home that cannot be read still counts, and the panel
  says "The workflow this task is in could not be loaded." unless it already holds the workflow. A
  gone home's summaries and supersessions read as empty, not as an error.

- **The engine never polls.** The board bus (every move announces there), a freed agent slot
  (`session-removed`, `exit`), task deletes, and workflow writes wake it; a burst coalesces into
  one pass after 150 ms (`DEBOUNCE` in `engine.rs`). Its only other timers are one-shot retries on a backoff: of a start that
  failed, and of a project it could not read (below). A pass with nothing running costs one indexed query per open project, and
  each is timed (`WorkflowEngine::stats`, reported by the dev-only `kangentic_devtools_event_loop_lag`
  as `workflowEngine`). While a workflow is running or paused, a pass also asks each open project which workflows it
  holds tasks of (`workflow_ids_on_board`) and reads a workflow's tasks only in the
  projects that answer with its id. Both per-project reads keep their statement per connection. Before, it ran
  `list_by_workflow` on every open project for every running workflow, compiling it each time and
  grouping the whole attachments table. Measured (2026-10-12, the same rig as below, one running
  workflow on two projects, 40 passes): the median pass went from 6.45 to 1.8 ms with 50 projects
  open and from 7.54 to 2.1 ms with 69. With only its two projects open it is 0.9 ms, and each
  further open project adds about 0.02 ms (0.74.0). The planning part
  (`workflow_engine_core.rs`) decides from a snapshot: it reads no database, sends nothing and sets
  no timer.
- **The engine reads only open databases, and opens only what a workflow touches.** Each database is one
  project's, with all of its boards. A registered
  project whose database the core has not opened is looked at once, one per event-loop turn (again on
  each pass while the look fails, see the retry below), through
  `probe_project` (`project_probe.rs`): a throwaway connection
  (`peek_project` of `crates/main/config/src/databases/open.rs`), no migrations, two indexed reads. It is opened only when it homes a running or
  paused workflow, or holds a task of one. After that, "open" stays complete with nothing stored:
  every write that brings a project into a workflow (a start, an added task, a resume) goes through
  the core, which opens it, and the core closes a database only when its project is
  deleted. A second instance sharing the config dir can write a project unseen, until activation
  opens every registered project a few seconds after launch. A pass that cannot read a registered project completes no workflow, since that project may
  hold its unfinished tasks, and starts no task that waits on a task there. Only a SQLite failure
  makes a project unread: a lock, or a corrupt or half-migrated file. Any other error is a bug, and it
  ends the pass. The engine logs an unread project once a launch and shows the user nothing. While any
  registered project stays unread it wakes itself on a backoff (5 s, 30 s, 1 m, 2 m, then every 5 m),
  one timer at a time, because nothing else would. Activation opening the project, a lock clearing,
  or a repaired file announces nothing, and a finished workflow used to stay running until some unrelated board change. The first pass that
  reads every registered project, including after the broken project is removed, stops the retries.
  The timer is keyed on any unread project, not only on a running workflow the pass could see, since
  the project that would not read may home one. A project that stays broken costs one pass every 5
  minutes. `crates/main/workflows/src/tests/engine.rs` holds the engine against recordings of the original.

  Measured on 0.74.0 (2026-10-12, Windows, a test rig on copies of the 19 project databases registered on a
  developer's machine, the largest 2.3 GB, plus one registered project with no file; and 50
  synthetic projects of 200 tasks, one homing a running workflow with a task in a second project). The
  first pass used to open and migrate every database in one synchronous block: 122 to 128 ms on the
  real set and 242 to 286 ms on the synthetic one, with every handle kept and an empty database
  created for the missing file. With the look, the longest main-thread block in the boot pass is at the
  Windows timer floor (about 16 ms) on both. No real database is opened, since none homes a running
  workflow, and the synthetic set opens 2 of 51. The missing file stays missing. Per database
  (medians), a look costs 1.4 to 1.9 ms against 3.4 to 4.2 ms for a full open, whose
  migrations alone are about 1.9 ms. Opening and closing alone is 0.2 ms; the rest of a look is
  its first read, which loads the schema. The probe's connection is
  read-write but only reads, because closing a read-only one left a `-wal` and a `-shm` behind on
  every database; read-write left none.

  This moves work out of the boot window rather than removing it. `activate_all`, once per
  process and 5 s after the first page load, still opens and migrates every registered project
  whose folder or database file exists, on purpose: the search worker opens databases with
  migrations off and relies on it. A project
  whose folder exists is also recovered, and gets a database if it has none, as on any open. One
  whose folder is gone is only migrated, and never given a file.
  Making activation lazy as well was weighed and not built. A database probe cannot decide most of
  recovery (the leftover-process sweep runs on almost every board, and resume and auto-spawn fold
  in board profiles and global config). Deferring it is visible: agents running at quit stay
  stopped and the phone reads a paused task as not resumable until the board is opened. And the
  worker's fan-outs (usage, the Knowledge Graph, index rebuilds) and search-all reopen nearly every
  project anyway, so they would need gating on a schema version the migrations do not have. The
  saving would be at most those projects' opens, about 4 ms each on the real set.

  Measured on 0.74.0 (2026-10-04, a dev preview on Windows, the mock CLI): a 20-task workflow (four
  roots, then waves of 8, 6 and 2 joined by 26 links, each task routed through Executing) ran from
  Start to complete in 34 s on 8 agent slots. Over 142 evaluations the p95 was 1.1 ms and the worst
  1.5 ms, inside the 2 ms budget. The main thread did stall (19 stalls over 75 ms, the worst 152 ms),
  and every one was a synchronous git spawn, about 25 per task lifecycle. Eight ordinary tasks moved
  by hand made the same 25 per task with no stall, because their lifecycles did not overlap: the
  workflow adds no git work, it runs up to 8 lifecycles at once. So the fix went into the git layer,
  not into workflows. The app starts git in the terminal host
  (`crates/main/git/core/src/process/git_client.rs`), away from the core's thread.
- **A start** is a task move (`move_task` in `crates/main/ipc/task-handlers/src/task_move.rs`) with origin
  `workflow`, into the first column of the task's route, after `forget_recent_fetches` so the worktree is cut from the blockers' merged code. Starts go in To
  Do order, up to `SessionManager`'s `free_agent_slots()`.
- **A step** finishes at a turn end the Automation agent judges done and the column's own exit rows
  accept (after the column's own turn-end rows; see below), at plan approval, or when the task's own
  agent moves it. The answer is recorded in
  `automation_runs` as a `workflow_step` row. `run_step` (`step.rs`) returns one verdict: `done`,
  `move-failed`, `move-held` (done, but background work of the agent's own holds the move; see
  below), `waiting` (only the owner can settle it), `working` (work of the agent's own is still
  open), `stopped` (a stall to nudge), `check-failed`, or `human-gate` (no Automation agent).
  A check that could not run is recorded too, with `condition_met` NULL, so it never counts as
  having judged the reply. A failed move is reported, not thrown.
  - **The route wins over a row that names a column.** Rows run before the step, so a forward row
    that went by its name walked a task into a column its route skips, and an empty diff there sent
    it back. `resolve_move_target` sends a forward row whose column is not on the route to the
    route's next column, which can be Done. A send-back keeps the column it names, and an agent's or
    a person's named move never comes through there. Done is not a route column, so a row naming
    Done from mid-route also takes the next route column.
  - **An agent that finds no change needed ends the task.** A reply whose last line is
    `No changes needed: <why>` goes straight to Done, past the rest of the route, in any column
    (`no_changes_reason`, `no_changes.rs`; owner's decision, 2026-11-05). The
    reason is required, so a review that ends on those words alone is not the line. The turn-end
    runner reads it before the rows, because a row with no Text match would otherwise message the
    agent and take this turn's step with it. The app checks the branch with `read_worktree_work`:
    no commits ahead of the base and a clean worktree (`no_changes_blocker`). A task with no worktree
    has nothing to compare, so the agent's word stands. A branch with changes, or one that cannot be
    read, moves nothing, and the reason is the nudge's. Neither signal is enough alone: an empty
    branch can reach a review column with its work not yet built, and an agent's word alone could
    skip review on real code. A plan column's branch is always empty, so there the check proves nothing:
    the line in a Manual plan approval column ends the task on the agent's word, by decision, since
    the line works in any column. A tracked file an adapter rewrites reads as uncommitted, so the line
    fails safe there and the nudge says so. The move goes through `move_on`, so a background command holds it
    (`HeldMoveKind::NoChanges`), and its release checks the branch again.
  - **The step never moves a task out of a column with only send-back rows** (owner's decision,
    2026-11-05). With no matching row the check alone used to decide, and on one PR state it held
    six tasks and moved three on, which then merged with no approval. Such a column is a person's
    gate (`is_send_back_only`). The check asks whether the agent finished what it can do alone
    (`workflow_step_condition`), and a yes stops the card: `step_exit_verdict` answers `stops_here`, and
    the step returns `waiting`, with one notice a visit and no nudge. Measured on 15 real turn
    endings, three runs each on Haiku at low, it got 43 of 45 right against hand labels, and the usual
    wording got 17 of 45. A no is a real stall and gets its nudge, and so does a yes on a turn with no
    final message, which gives a person nothing to act on. A board that wants unattended merges says
    so with a forward row. The workflow's planning agent learns the same fact before any task
    exists: `describe_columns_for_planning` runs `is_send_back_only` over the same `column_exit_rows`
    through `board_wait_column_ids` (`wait.rs`), on the board's order since there is no route
    yet, and prints "Only a person moves a card out of it." and "Wait: on." on that column's
    `{{columns}}` line, so a route through it is a stop the planner chose. `{{columns}}` covers the
    columns of every project the workflow's tasks are on or its agent was granted, not only its own. A
    project with several boards lists each board's columns under its name. The default planning
    prompt has it choose each route from the columns' purposes (the "Its purpose:" on a line)
    before the visit counts. That rule is `WORKFLOW_ROUTE_RULE` (`crates/shared/domain/src/workflows/prompt.rs`),
    which the `skip` field of `kangentic_save_workflow` and `kangentic_add_workflow_task` also
    carries, so a task's own agent that plans over MCP reads it too. A route left at its default
    that reaches a Board Wait with a purpose gets that purpose in the save, start and add replies
    (`default_route_gates`, #1375).
  - **A row on the user's message is never an agent exit, and a forward one is a person's gate**
    (#1078). `column_exit_rows` records each row's `source`. `step_exit_verdict` matches the agent's
    line against agent-source rows only, so a reply that names the sign-off phrase ("To sign off,
    type signed off") cannot take the user's row. `is_send_back_only` is true when a live user-source
    row moves the task forward, whatever the agent rows do, and with no agent exit at all such a
    column still answers `stops_here`, never null, so the step cannot move the card past the
    person's message. The Design column's On to Planning row is this shape.
  - **A Wait stops the card for the user once the column's agent is done** (#1333). There are two
    kinds, kept apart everywhere (`wait.rs`). A Board Wait is a person's
    gate by the column's own rows (`is_send_back_only`, above): read live from the enabled turn-end
    rows, the same for every task and teammate, and never stored. An Asked Wait is one the user, or
    the project's own instructions, asked for: stored on the task as `tasks.wait_swimlane_ids`
    (a planned task's `WorkflowDraftTask.wait_swimlane_ids`), written by the task repository
    and cleared with the other workflow columns when a task leaves its workflow. Nothing reads a
    column's name or position to decide either one. `waits_at()` is the one
    predicate for both the check's wording and its verdict, so the wording never says "gate" while
    the verdict moves the card on. At a Wait the check asks the person's-gate question
    (`workflow_step_condition()`, "finished what it can do alone"), and
    `step_exit_verdict()` turns every answer that would have moved the card on, or
    nudged it, into `stops_here`. The verdict is read only after a yes: a check that answers no is
    still a stall and gets its nudge. The column's rows still decide what they match. A final line a
    forward row matches still moves the card (`accepted: true`). A line only a send-back row matches
    is still refused, and so is an empty reply, a stall that gets its nudge. Any other line, and any
    yes in a column with no exit rows at all, stops the card: the step returns `waiting` ("the agent
    has finished what it can do in Testing, so move the card on when it is ready."), with one notice
    a visit and no nudge. Before, a column with no exit rows let the check alone decide, and it
    moved a card the user meant to look at on to the next column. The `No changes needed:` line is
    read in code before the check, so a card on an empty branch still goes to Done from a Wait.
    A route change keeps only the Asked Waits still on the route (`waits_on_route`), so Run off
    clears a Wait. `resolve_wait_names` and `refuse_wait_ids` check a wait list from MCP or the view:
    a name not on the board, To Do or Done, a column also in skip, and one off the route are
    refused (`wait_ends`, `wait_in_skip`, `wait_off_route` in `refusals.rs`). On a started task, a route
    change also refuses a change at or before the column it has reached (`step_reached`). A Board Wait named in a wait list is accepted and not stored
    (`asked_waits`). `board_wait_reader` gives the view and `kangentic_get_workflow` a board's Board
    Waits, reading each column's turn-end rows once per read however many tasks share the board,
    and a board that cannot be read reports and shows none, since the step reads the rows again
    anyway.
  - **A plan step's Wait is the task's plan approval** (#1352). Plan exit never reads Wait
    (`plan_exit_target_for`), so approving a plan moves a workflow card on along its route. A Wait on a
    column that runs in plan mode (once its Board Profile is folded in) means the person approves
    the plan, and is never stored as an Asked Wait. `split_plan_step_waits` (`wait.rs`) takes
    the plan steps out of every wait list before `asked_waits` (`validate_plan`, `add_workflow_task`,
    `set_task_route`, `set_task_waits_by_ids`, the view's `set_view_wait`) and sets the task's plan
    approval to Manual in the same write, through `planned_plan_approval` for a planned task and
    `set_task_plan_approval` for a started one, which refuses a task in Done or past its plan
    column first. A call that names a plan step and passes `planApproval: "automatic"` is refused
    (`wait_plan_step_automatic`). Leaving a plan step out of a wait list changes
    nothing, so a full replace on `set_task_route` keeps the task's value. A plan column that is
    also a Board Wait is Manual whatever the task and column say: `read_plan_approval_decision`
    (`crates/main/agent/launch/src/plan_approval/read.rs`) checks the Board Waits before it approves. `WorkflowTaskView::plan_wait`
    names the plan steps where a person approves the plan, for the Wait line.
  - **Only the agent's own word stops a task, bar one column shape** (owner's decision, 2026-10-31). A reply whose last
    line is `Needs owner: <question>` is `waiting`, matched in code before any check runs
    (`needs_owner_question`, `needs_owner.rs`). It costs no check, and it works
    in a human gate too. Case and markdown marks are forgiven, and the label ends at a colon or a
    spaced dash, so a last sentence that only starts with the words is not the line. The
    `<workflow>` block and every nudge tell the agent to end on that line only for a change from the
    plan, something the owner must weigh in on, or a decision between options, and to act on
    anything else. No other wording in a reply stops a task. The other stop is a Wait, a person's
    gate by its rows or one the user asked for, where the check's yes stops the card (above).
  - **Still working comes from the hook events, never from the reply.** A step judged not done
    whose agent still holds a background shell, or a subagent running past its turn end
    (`open_work`, the activity engine's open-work ledger), is `working`, with no
    second call. Read from the reply, one gate was still running at 04:47 and not done at 07:33,
    with nothing changed but the sentence.
  - **A Stop held by background work is judged at the Stop.** A turn end waits for the background
    work the turn left to drain, and a hung command never drains. Overnight, a `python3 -` a
    subagent left on an empty stdin held a finished task 8h48m with its `Implementation: complete`
    unread, and another `python -` held a review six hours. No stall notice went out: no turn end,
    so no step check, no verdict, and no working wait to bound it. Now the engine reports the
    agent's Stop when only its background shells keep the session thinking (`'turn-ended-held'`,
    see [Activity event types](../activity/event-types.md)), and for a running workflow's task the
    turn-end runner runs the `Needs owner:` read, the step check and the column's rows behind a
    Text match then, once per turn. The rows with no Text match wait for the drain, whose pass runs
    only them and judges nothing again. A background job's every event wakes the
    agent for a turn of its own: a notification that reaches an idle CLI fires its prompt hook
    (measured on Claude Code 2.1.289, a `prompt` event 126 ms after the task-notification turn),
    each wake ending in a held Stop at a new `work_serial`. So a held turn whose final line
    repeats this visit's `working` verdict pays for no second check (`repeats_working_verdict`); a new
    last line, an exit line included, is judged. A message a held pass's row sends waits on the same
    held-aware turn wait. Off a workflow nothing changes: On agent
    turn end still waits for the drain. Every gate that once asked "is the agent idle" accepts the
    held state for these passes through one predicate (`is_turn_settled`, `crates/main/pty/lifecycle/src/turn_settled.rs`).
  - **A move waits while that work is open** (owner's decision, 2026-11-02). A move suspends the
    agent and kills nothing mid-board (`task-process-tag.md`), and the Stop script does not run on
    one, so moving would leave a hung command running with no agent until the task's Done reap.
    When the step judges done, or a Move to column row's guards pass, while the activity engine
    still holds a background shell for the session (`held_move_reason`,
    `held_background_shell_ids`), the step answers `move-held` and the row is
    skipped with that reason, and recovery holds the move (`HeldMove`, in memory) and nudges at
    once. A shell only the open-work ledger keeps (the engine drained it on a guess) never holds a
    move: it may be dead with its end lost, and the move would never run. The
    move runs at the agent's next turn end of the visit with no shell open, whatever that reply
    says, unless it ends on the `Needs owner:` line (`settle_held_move` in `crates/main/automations/src/turn_end/pass/held.rs`). A release that does not
    move the task (the turn busy again, the move failed) holds it again, so the retry is the same
    release and not a second check of a reply that need not repeat the exit line. A restart drops
    the held move: it stopped the commands, and recovery starts over and judges the reply again.
    So does a new session for the task, such as the resume after the terminal host crashed (`HeldMove::session_id`).
    The held pass records the turn it served only once it has judged it, so a held pass that found
    the turn busy or threw leaves its drain to judge the turn in full.
  - **Anything else not done is `stopped`.** A second ask names what the reply says the agent is
    stuck on (`workflow_blocker_conditions`), so the nudge can aim at it: `resource` (a run was
    stopped or failed because the machine was low on memory or too busy) and `main-fails-too`
    (the same failures happen on the task's base branch, which the row names). Both rows are one
    call. A blocker ask that could not run still gives `stopped`, with no blockers, so the general
    nudge goes out. A turn with no reply text is a plain stall, with no second call. This ask
    replaced the one that chose between a wait on the user and work still running.
    `main-fails-too` is there because one agent, nudged that its gate was not green, spent two
    hours fixing a race the base branch fixed on its own.
  - **A column's own exit rows outrank the check's yes** (`step_exit_verdict`). Exit rows are the
    column's enabled turn-end rows whose type moves the task (the manifest's `ends_group`) behind a
    Text match, each with its target resolved by `resolve_move_target`, as the row's own move resolves
    it. A row into Done or a later column is forward; any other row sends the task back. A yes on a
    reply whose final line no forward row matches, in a column that has one, is not done. So is a
    yes on a reply only a send-back row matches. Either goes on to the second ask like any no, with
    a reason that quotes the line and never names the line to type, since a nudged reviewer told
    which line moves it on could type just that. A column with only send-back rows and no match
    stops the card for a person, and an empty reply there is refused as a stall (above). A column
    with no exit rows is judged by the check alone, unless the task waits there, where its yes
    stops the card (above). Task 916 is why: its review ended "No changes to review.", neither Code
    Review row matched, and the check moved it to Testing unreviewed.
  - Forward is by position, not by equality with the route's next column, so a route that skips
    the column a row names still accepts that row's line, and the step moves the task to the
    route's own next column. Frequency does not decide whether a line is an exit (it decides only
    whether a row's unasked Condition holds it, below). Code Review's "On to Testing" runs once, so a
    second pass through Code Review relies on the step to accept "Verdict: Ready" after the row is
    spent, and a spent "Back for revisions" must not let a fourth "Verdict: Blocked" go forward.
    The rule holds wherever the step runs, including the resume catch-up and recovery, which run no
    rows.
  - **A forward row's Agent evaluation outranks the check's yes too.** A forward row whose
    Text match matches and whose Condition answered no skipped, so it did not move the task, and
    the step must not move it in the row's place. The turn-end pass hands its Condition
    answers to `run_step` (`row_condition_answers`), and `condition_hold` marks such a row. `step_exit_verdict` then reads its match as no exit: refused, with a
    reason that quotes the Condition's answer, and nudged like a line no row matches (under a Wait,
    the card stops). The step makes no second model call for it. Where the pass did not ask the
    row, the rule is whether the runner would still ask it at this task's next turn end in this
    column:
    - A resume's catch-up, recovery, a check that could not run, or a row added during the step's
      check: the runner would ask, so the row is held (`unasked`). The nudge ends a turn, and that
      pass runs the row, which asks its Condition itself.
    - Its Frequency spent, a run already this visit, or Task lines that leave this task out: the
      runner never asks it this visit, so the row is not held and the step stands in for it, as
      above. Held, the card could never leave the column. So a gate row with a Frequency limit
      gates only its first visits, and the step's own check alone judges the rest.
    - A held move's release judges neither again. A held step move was judged in a pass that asked
      the rows, and a held row move's Condition passed when it was held.
    - The planner and a person's gate (`is_send_back_only`, `waits_at`) never read the hold: whether a
      column has a way on is its shape, not one turn's answer.
- **Recovery** (`recovery.rs`) acts on a verdict that does not move the task. It holds the
  rule that a running workflow either moves on or tells the user why it cannot.
  - The schedule is 5, 15, 30 and 60 minutes. Each attempt runs as a pass of the turn-end runner's
    own (`recovery`), judges the session's current turn (reusing a verdict it already has for that
    turn), and then moves, nudges, or notifies.
  - A reply written before the task entered its column is never judged there, as the resume
    catch-up never judges one (`judge_current_turn`). That reply belongs to the last column. Judged
    as this column's, a reply that read done moved a card a person dragged on past work it never
    did. The attempt reads it as a stall and nudges, with no paid check.
  - A nudge is one line typed into the terminal, only while nobody is there: no draft, no input
    typed into it in the last 5 minutes (`last_user_input_at`, `PRESENCE_WINDOW_MS`), nothing on
    its way, the agent's judged turn over (idle, or held only by background work it left, whose
    agent sits at its prompt), and keys allowed (`automated_keys_blocker`: no permission prompt
    pending and no tool call open; a background shell is neither). A terminal on screen is not a person: one
    left on screen held a task an hour overnight with nobody typing.
  - The nudge (`nudge_message`) is aimed at what the agent is stuck on, each blocker with its own
    instruction. Memory is back, with the GB free, so run what was stopped again, one run at a
    time. The base branch fails the same tests: the agent's own claim, so the nudge has it run the
    failing tests on a separate clean checkout of the base (never by switching its own branch),
    record the ones that fail there too, and fix any that pass, since a wrong claim told "not this
    step's to fix" would leave a regression the step made. The app restarted, so start the
    background commands again. A sibling task's PR merged into the base branch since the step
    began: said as a fact for the agent to weigh, not an order to merge, since the sibling may have
    nothing to do with the step. A fact is not an instruction, so a nudge that names only a
    sibling, or none of these, quotes the check's reason, cut at a word boundary, and says to carry
    on. Every nudge says to go ahead with the step's own work without asking, and
    ends with the `Needs owner:` line. On the board measured, every message a person typed into a
    stopped workflow task said to keep going.
  - A nudge after a working wait, or for a held move, names the background commands: id, command
    (cut short), how long each has run and its output file's size, a hint only, since a gate that
    redirects to its own log holds 0 bytes while it runs fine. It says the command is this
    session's own work even if a subagent started it, to stop it if it waits on input or is no
    longer needed, and to mark it with `kangentic_mark_background_service` if it is a service meant
    to keep running or has already ended, because a shell whose end Kangentic missed held the move
    until the agent marked it (#803). An agent that is not offered that tool gets the sentence without
    the mark: stop it if it waits on input or is no longer needed, otherwise let it finish. One
    agent saw its hung command and left it because it "looked like someone else's"; another,
    told only to carry on, found and stopped its own in 40 seconds. The nudge stays one line under
    1000 characters (commands give way first), so it types as keystrokes rather than as a paste,
    which waits for an idle turn.
  - A Move to column message still waiting for the agent goes in the
    nudge's place, once (`take_follow_up` in `crates/main/automations/src/turn_end/passes.rs`). It names the work the move asked for, where a
    nudge only says to carry on. The waiting delivery stops, the attempt's row says the move's
    message was sent, and the move row's run says recovery sent it. A delivery that fails holds
    the message for the task's agent instead, unless a move stopped the attempt. Once the move's
    own delivery has started typing or pasting, recovery leaves the message to it, since taking it
    then would send it twice, and holds its nudge as for any message on its way. A long message
    goes as a paste, whose wait for quiet gives up after 10 s on a turn already found settled
    (`SETTLED_PASTE_QUIET_GIVE_UP_MS`). Before #804 the generic nudge reached a resumed agent first,
    about 5 minutes in, while the move's message was still waiting for a quiet terminal that never
    came.
  - A sibling is named only when its PR merged, it was archived after the visit began (or after
    the last nudge that named siblings), and it has the same base branch. Reaching Done is not
    enough: some routes end at Done with no PR, and some siblings target another base.
  - `working` gets one 60-minute wait first (`WORKING_WAIT_MS`), counted from when the oldest
    background work still open started, not from the verdict, so a new turn on the same work (a
    background job's wake, an idle compaction) cannot restart the hour. On the board measured, 300
    turn ends were woken by the agent's own background work, none more than 30 minutes later. A
    `working` verdict whose work has since ended with no turn of its own is a stall on the
    schedule (`note_held_turn_drained`), not the rest of the hour. When everything open reported its
    own time limit (a Monitor's timeout, Antigravity's 30 minutes) the wait ends two minutes after
    the last of them, since an end nobody reported leaves nothing to wait for.
  - **One at a time, and never into low memory.** Every nudge waits its turn in the workflow's
    memory gate (`memory_gate.rs`), one first-in, first-out queue. Nothing goes while
    memory reads low, on the gate's own latch (`LowMemoryLatch`,
    `crates/main/diagnostics/src/memory/host_memory.rs`): on below the smaller of 2 GB and 5% of the limit, off
    at twice that. Each platform has its own reading (`memory_headroom`): commit headroom on
    Windows, RAM plus swap on Linux, and on macOS the kernel's pressure level, with its free
    percentage deciding at warn. The sampler feeds the gate every 60 s. A reading older than 3
    minutes is not low, so a sampler that stopped holds nothing. One item goes at a time: the next
    waits until the last one's session goes thinking, the last one typed nothing after all, or 3
    minutes pass. The gate learns that session when it lets the nudge go (`try_acquire`), because
    the agent's prompt hook commits thinking before a verified delivery returns. A session named
    after the delivery would miss that thinking and hold each nudge 3 minutes, not 1. At most one
    goes every 60 s (`PACE_MS`), about one sampler tick, so the next reads memory with the last
    one's load on it. The pacing holds even while memory reads fine. A hold for
    memory spends no attempt, and the run log says so once per low spell. A task has one place in
    the queue (`gate_key`). Measured overnight: three nudges sent within four seconds
    started three gates at once, and all three failed on load. A nudge that said to rerun a gate
    Claude Code's memory reaper had stopped sent one back at 3.7 GB free, to be killed again.
  - **After the app restarts an agent, at once.** A session the app resumed after a quit, a
    crash or a terminal host loss (`resumedBy: 'recovery'` on the `session-resumed` event) lost its
    background commands with the old process. Its recovery starts over, with a run-log row that
    says so, and its first attempt comes at once, with the restart line. Before, each mid-step
    task kept its pre-quit `working` verdict and waited an hour on a gate that no longer existed.
    The resumed session's first idle has usually armed the schedule's first step already, and this
    attempt replaces that timer: kept, the nudge came five minutes after the agent was back (seen
    live).
  - The keys refusal holds the nudge a minute at a time. An idle agent whose tool call has had no
    end for 10 minutes (`OPEN_CALL_NOTICE_MS`) is most likely at a prompt the engine lost, so
    recovery stops and the owner gets the waiting notice ("it may be waiting on a permission
    prompt for <tool>"). A nudge whose keys reached a permission prompt
    is recorded as failed, since its keys may have answered
    the prompt, and spends nothing.
  - Only a nudge whose turn ran counts toward the 4. A check that failed, or a nudged turn that
    failed, spends nothing, and after the schedule an outage is re-judged hourly for up to a day.
  - The stall notice goes out once a recovery, on desktop (`notify_workflow_task`,
    past the focus gate), on the phone as `input-required`, and as the `workflow:stalled` toast.
    Its `workflow_stalled` row is the latch and what the card's mark reads, so a restart keeps
    both. A card waiting on its owner wears `agent-stopped` in the title row
    (`crates/main/automations/src/runner/stopped_mark.rs`). A stalled card wears it while its agent is not running
    (paused, exited or never started; `is_stall_flagged`, `crates/renderer/components/board/src/activity/agent_wait.rs`), and keeps
    its working ring while its agent reads as running. A spent row alone does not, because
    recovery can still clear it, and the turn-end runner's `Needs a person` check never runs for a
    workflow task: the agent classifies itself with the `Needs owner:` line.
  - After a stall, a turn recovery did not start (the user typed, a column message) that stops
    again starts a new recovery (`workflow_recovery_start`), with its own nudges, its own notice
    and its own 24 hours. A nudge's own turn carries its recovery on (`last_turn_from_nudge`; after
    a restart, a turn is the user's only when no nudge ran since the stall).
  - In an outage the task stays under recovery after the notice, so the idle sweep does not pause
    it for up to the day the hourly re-checks run. That keeps its agent alive overnight (about
    1.15 GB of commit on Windows), so the service coming back can move it on.
  - A `waiting` verdict is noticed at once and ends the recovery. A running workflow task's plain
    idle raises neither the desktop idle notice nor the phone's `turn-complete`.
  - An agent waiting at its account's usage limit is neither judged nor nudged (`is_held_at_limit`,
    `is_waiting_at_limit`). A check is a paid call, and a nudge would only meet the same limit. The
    attempt looks again a minute on and spends nothing, no stall notice goes out, and the wait
    does not count toward the 24 hours. The hang check (below) leaves such an agent alone too, since
    one at its limit can show working and write nothing. A resume's catch-up skips its step check the
    same way and leaves recovery armed. See
    [Agent accounts](../../integrations/accounts.md#at-a-usage-limit).
  - A resume starts the 24 hours again and keeps the nudges counted. The run log cannot tell a day of
    attempts from a day the task sat paused or waited at its limit. A task resumed a day after its
    first attempt would otherwise be dropped with no nudge and no notice.
  - It is armed by a turn end's verdict, by a resume whose reply was already judged (a restart; the
    engine's own boot pass runs before any session resumes, so it cannot see who is idle), by a
    commit to idle with nothing armed (a turn that failed with no Stop), and by sending a nudge.
  - It is stopped by a move (`supersede_turn_end_work`), the workflow's Pause, pausing the task's own
    automations (the same supersede), and removing the task or deleting the workflow. The idle
    sweep leaves a task under recovery alone (`is_under_recovery`).
  - A start that keeps failing for 30 minutes sends the same stall notice through
    `announce_stall`, and its retries go on (after 30 s, 1 m, 2 m, then every 5 m).
- **A hung turn** (`hang_check.rs`) ends no turn, so recovery never sees it. Once a minute,
  the core looks at each running workflow task whose agent shows working on a turn still in progress
  (a tool, a subagent or the turn itself; never a turn a background shell holds, whose Stop
  already reached the step check and recovery, above, and never a permission prompt or a
  question). When the agent's history and its subagents' have had no write for the adapter's
  `HUNG_TURN_QUIET_LIMIT`, it writes the CLI's own interrupt, once, and records a
  `workflow_interrupt` row. It tells the activity engine the way a user's Ctrl+C does
  (`signal_user_interrupt`), since an interrupt between tool calls fires no hook and the turn would
  stay shown working. It starts the task's recovery over (`start_recovery_over`), so the
  idle that follows gets the schedule's first step even when the visit's recovery was spent.
  An interrupt that lands writes to the history (Claude records `[Request interrupted by user]`).
  When nothing has been written two minutes later, whatever the engine shows, the stall notice
  goes out and recovery starts over again past it, for an agent that comes back later. It holds
  while text is typed into the prompt or a message is on its way, and never writes to a session
  its task has moved off. Only Claude declares `hung_turn` so far.
  - What to count on is the notice, about 22 minutes after the last write. If the terminal host itself
    stopped, the interrupt goes through that host and cannot land.
  - A user who raised Claude Code's foreground command cap past 20 minutes can have a long
    command interrupted.
  - Measured on 437 turns of the board's workflow tasks: no healthy turn went more than 10.0
    minutes without a write, Claude Code's own cap on a foreground command. Three turns froze
    within ten seconds of each other and sat 114 minutes, shown working, until a restart. Claude
    declares 20 minutes and Esc.
  - It reads the history from the core. In 0.74.0 the activity engine ran in the pty host, and
    during that freeze none of the engine's own watchdogs fired, which looks like the host itself
    stopping.
- **The lock** (`workflow_move_refusal`) is asked by the task move before it aborts anything and
  again inside its Phase 1 lock, and by `kangentic_move_task` before it fires. The caller's task
  comes from the MCP request's caller segment (`CommandContext::caller_task_id`). In motion, locked;
  stopped, the owner's (owner's decision, 2026-11-05).
  - `is_task_stopped` (`lock_check.rs`) is the core's answer. A card is in motion while
    its agent is working, a turn held by background work included (`is_turn_settled` with no
    `accept_held`); while it sits at a prompt (`automated_keys_blocker`); while a turn-end pass, a
    recovery attempt or a catch-up acts on it (`has_turn_end_group`); while a message is on its way
    (`has_pending_message`, `has_move_follow_up`); and while it is
    starting or queued. Anything else is stopped, a task with no agent included. A `Needs owner:`
    line ends the turn, so that card is stopped.
  - A stopped card moves to any column but To Do, and the route carries on from where it lands,
    since `next_on_route` works from any column. A card in To Do stays locked, because only the
    engine starts it. Backlog and Archive stay refused. Every hand move a running workflow refuses
    reads one sentence, `pause_to_move` ("Pause the workflow to move tasks."), and the board's toast
    is titled "Workflow running".
  - A person may take a card out of Done into any column but To Do, a running workflow's included
    (#1334, owner's decision 2026-12-05). The lock reads the column the card leaves (`from_role`;
    an archived task's is `done`). Moving it out un-finishes a blocker, so the caller pauses the
    workflow first (see "Reopen" below). An agent still cannot take a card out of Done.
  - A restore of an archived card (`TASK_UNARCHIVE`, `TASK_BULK_UNARCHIVE`) asks the lock too, as
    origin `renderer` (`guard` in `crates/main/ipc/session-handlers/src/task_archive.rs`). Before #1334 nothing asked it there. A
    bulk restore is refused whole on its first refused card.
  - The board reads the session store at the moment of a drag or a click (`is_stopped_on_board`,
    `task_stopped_now`), which holds a drag to its own column (`is_locked_on_board`). The core sees more, and
    a drag that races a turn gets the refusal toast. The phone reads the core's answer: a stopped card
    has a null `lock_reason`, and `gate_target_id` names the next column on its route, the one
    column a phone moves a card to.
  - A hand move is an ordinary task move, so `supersede_turn_end_work` stops recovery and the
    destination's enter rows run.
- **A workflow task cannot pause its automations** (owner's decision, 2026-11-05): to stop work,
  pause the workflow. One switch on one card could quietly stop a run built to be left alone, with
  its tab still reading Running and no notice, since recovery follows a turn end and a card in To Do
  never has one. Agents also reached for it unasked. `task_hold_refusal` refuses `true` on a running
  or paused workflow's task, in the task update message and `kangentic_update_task`, which the phone shares, and
  says what to use instead. It fails closed. `false` is always taken, so a card left held has a way
  back, and a finished workflow's task is ordinary again. `automations_pausable` tells the phone.
  0.74.0 cleared the switch once on every workflow task outside Done and wrote
  `plan_approval = 'manual'`, because a hold read Automatic as Manual (`releaseWorkflowTaskHolds`).
  The app takes over files from that version, so it has no such step.
  The workflow keeps
  judging a card while a person works with it, so a turn that ends on the column's exit line moves
  it on. Only Pause stops that.
- `plan_pass` takes an optional `column_room` reader, which the engine builds from
  `column_room` (`crates/main/transition-engine/engine/src/spawn/column_capacity.rs`). A start whose column has no room
  for another agent (see [a column's agent limit](../sessions/spawn-flow.md#a-columns-agent-limit))
  is skipped in that pass and takes no global slot, so the task stays in To Do, the workflow's
  durable queue, instead of piling into the in-memory one. One pass fills a column only up to its
  room. A project that is not open reads as no limit.
- **Pause** (`pause_workflow`) writes the state, cancels recovery and stops each task's turn-end
  work (`supersede_turn_end_work`), so a row a running agent's last turn set off moves nothing. Then it
  pauses the session of every task at once, with or without a session pointer. The pause's own reconcile re-links a live agent whose pointer was lost, and
  cancels a resume or an auto-start still in flight. A paused workflow starts nothing by
  itself:
  - The lock refuses the `workflow` origin while paused. The task move asks it under the task
    lock, so an engine start or a step move that raced the Pause does not move the card. The
    engine takes that refusal as the Pause working, not as a failed start: no backoff, toast
    or stall notice, and Resume's wake starts the task. A step move refused that way
    records no failed move and arms no recovery, so the reply is judged again
    after Resume.
  - The task move notes in Phase 1 whether a move no person made (`workflow`, `automation`,
    `auto-move`, or `agent`, which the lock admits under a running workflow only from the task's
    own agent) passed the lock under a running workflow. Its Phase 3 skips the spawn when that
    workflow paused during the unlocked Phase 2. The card stays where it landed, and Resume brings
    its agent back there.
  - The startup auto-spawn pass skips a paused workflow's tasks (`is_task_held_by_pause`), except in
    a pass after the terminal host was lost (`lost_scope`), which brings back agents a person had resumed. A task listed
    in `reopened_tasks` is not skipped: the reopen's pause leaves its agent working, so a restart
    starts it as it would any task.

  Hands, the `automation` and `auto-move` origins and the task's own agent still pass the lock. A
  card a person works during a pause is an ordinary card and may run on through its board (decided
  2026-10-27, task #925). A card the Pause stopped stays paused through any move (decided
  2026-10-28, task #929). The task move's Priority 4 finds the held pause
  (`is_held_pause()`) and, the way Priority 2.5 does, arms the destination's enter
  rows with `agent_paused` and spawns nothing. The rows that need no agent run, and the runner
  records each row that needs the agent as skipped with "The agent is paused. This row runs if the
  agent is resumed in this column." `spawn_agent` still refuses a held pause for every other caller.
  A recovery move out of Done skips that branch: the move restores the worktree Done removed and
  `spawn_agent` refuses the pause, and the later Resume sends the agent nothing.

  A person may move a paused workflow's card into To Do (#1334). The To Do move ends its session
  and removes its worktree as any To Do move does, and never touches `task_links`, so the card waits
  for its blockers again. `kangentic_send_workflow_task_to_todo` makes the same move for an agent,
  once the owner approves losing any running work (`send_workflow_task_to_todo`). It passes
  the task move a send-back option, which replaces the lock's answer and holds only
  while the workflow is still paused and the task still in it, asked again under the task lock, so a
  Resume that lands first refuses it.
- **Reopen** (`reopen.rs`, #1334). A person's move out of Done into a working column
  (`is_reopen_move`) calls `pause_for_reopen` before the move, from the task move's pre-check and
  from the restore's guard. A running workflow pauses through `pause_workflow` with
  `reopened_tasks`, which leaves those tasks out of the pause, so the reopened card's agent comes
  back with the move while every other agent pauses. The pause writes the list to
  `workflows.reopened_tasks` (JSON `{ taskId, reopenedAt }[]`) in the same write as the state, and
  pushes `WORKFLOW_REOPEN_NOTICE` (`kind: 'paused'`). A workflow a reopen already paused appends
  the tasks with no second notice. A workflow paused by hand stores no list and is left alone.
  - The engine resumes it. `plan_pass` emits `resume-reopened` (`reopen_resume`) for a paused
    workflow whose every listed task still in it is in Done with `archivedAt` later than its
    `reopenedAt`. The times make it fire on the return to Done, never on the card still sitting in
    Done between the pause and the move that takes it out. A listed card sent on to To Do holds the
    pause. Completion wins. The intent carries the list the pass read (`waited_on`), and
    `resume_after_reopen` resumes only while the stored list still equals it, with no await between
    that check and `resume_workflow`'s state write: a card reopened again in the meantime wrote a
    new time, and the next pass reads it. The engine carries it out through `resume_workflow` and
    pushes `WORKFLOW_REOPEN_NOTICE` (`kind: 'resumed'`). With no listed task left in the workflow
    it only forgets the list, and a resume the workflow refuses (a hidden board) forgets it too, so
    the pause stands as a manual one. Any other failure keeps the list, and the engine tries again
    after the start backoff (`RETRY_DELAYS`). A pass that could not read every board never
    resumes.
  - `set_state` clears the list on any state but paused, so a manual Resume and completion both end
    the wait. The list survives a restart.
  - Once its move ends, however it ends, a reopen calls `undo_reopen` with the entries it wrote:
    each task still in Done from before its reopen, whose entry still carries this reopen's time,
    leaves the list, and an emptied list resumes the workflow quietly. That covers a move that
    failed and one a newer move of the card replaced, and leaves a later reopen's entry alone. A
    pause that fails partway (`pause_workflow` throwing after its write) takes back the pauses that
    call made before it rethrows. A restore re-asks the workflow lock under each task's lock, as a
    move does.
- **Resume on a shown pause.** `resume_workflow` also takes a stored `running` workflow that
  `workflow_shown_state` finds shown Paused (every working task has a
  `'user'` or `'auto'` paused agent). It skips the `set_state` write, since the engine never
  stopped, and runs the same pass below. Any other running workflow is refused as not paused.
- **Resume** (`resume_workflow`) decides each task in a working column under its lock. A live agent
  is left running, and its last reply goes to the turn-end catch-up (`catch_up.rs`,
  where the turn-end runner registers itself): a person may have worked it to the end of
  its column during the pause, and an idle agent ends no turn that would be judged. A paused one (a
  `suspended` registry row or record) comes back as the card's own Resume brings it, and is awaited (all tasks at once). In a column whose profile-folded
  `auto_spawn` is off, only an agent a pause stopped comes back (`is_held_pause`: `'user'`, `'auto'`
  or `'low_memory'`), such as one a person resumed at a human gate. The move into such a column
  suspends the card's session too, as `'system'` on the record and null on the registry row, and
  that card keeps waiting (#1345). A suspended record decides. Otherwise the registry row does,
  because a Pause before the agent's session id was captured leaves the record unsuspended. The row
  counts only when the record's session started after the task entered the column
  (`visit_started_at`). An older one has no conversation to resume, so its Resume would open a fresh
  agent there. That covers a queued start a Pause kept, which the move ends (`end_kept_fresh_start`).
  A failed launch parks the session as `'system'`, so a later workflow Resume skips it in such a
  column. The card's own Resume still starts it.
  When the task entered its column after that record was suspended (`current_visit` of `task_moves.rs` later
  than `suspended_at`) and the column starts an agent, the resume goes through `spawn_agent` as a resume of that entry: the
  column's own strategy (fresh in an always-new column, so #919's resume in Code Review would have
  opened a new conversation) and only its enter rows that need the agent. A task with none, its
  automations on and its column's profile-folded `auto_spawn` on, gets an auto-start that is not
  an explicit one, so a held pause still decides, and the column's enter list runs. That start is
  counted on acceptance and not awaited: an enter list can run a script for minutes, and the
  phone's Resume answers within 10 s. Then the engine wakes, and a task finished during the pause
  lets its dependents start.
- **The record.** Pause and Resume each log one line naming who asked: the Workflows page, the phone
  (`CommandContext::via`), a task's agent, or an MCP client. `[WORKFLOW] Paused "<title>" from the
  phone: 3 agents paused, 2 tasks had no live agent, 1 failed (#917)`. Their report
  (`WorkflowPauseReport`, `WorkflowResumeReport`) is the answer to the page, where a Pause that could not
  stop an agent raises a toast naming its task, the MCP reply's counts, and the phone's board-tool
  result. Start answers a `WorkflowStartReport` the same way: its `counted_finished` take-ins raise
  a toast naming them.
- **MCP:** fifteen workflow tools in their own category (`crates/main/agent/mcp-http/src/tools/workflow_tools.rs`,
  `crates/main/agent/commands/src/workflows.rs`). Only list, get, pause and resume reach the phone's board-tool path.
  `kangentic_remove_from_workflow`'s reply names the To Do tasks the removal freed and the ones
  that still wait on another blocker (`WorkflowRemoval`).
