---
type: Reference
title: Workflows page
description: "How the Workflows page is built: the app rail page and its list of every project's workflows, the open workflow's canvas, inspector and agent pane, the page's own task-window layer, the workflow store and page store, and how the core's move lock is asked on the board so a refused card never slides."
tags: [workflows, renderer, canvas]
sources:
  - resource: crates/renderer/components/workflows/
  - resource: crates/renderer/stores/app/src/workflows.rs
  - resource: crates/renderer/stores/app/src/workflows_page.rs
  - resource: crates/libraries/flow-canvas/src/lib.rs
  - resource: crates/renderer/components/common/src/pickers/projects_picker.rs
  - resource: crates/renderer/pop-out/src/roots/pop_out_workflows_root.rs
  - resource: crates/renderer/pop-out/src/surfaces/workflows_surface.rs
  - resource: crates/main/workflows/src/service/screen_read.rs
  - resource: crates/main/workflows/src/service/screen_edit.rs
  - resource: crates/renderer/components/board/src/workflow/workflow_task_card_body.rs
  - resource: crates/renderer/components/board/src/workflow/workflow_links_overlay.rs
  - resource: crates/renderer/utils/board/src/board/board_workflow.rs
  - resource: crates/shared/domain/src/workflows/lock.rs
  - resource: crates/shared/domain/src/workflows.rs
    title: workflow_shown_state
  - resource: crates/renderer/components/conversation/src/layout/app_rail.rs
  - resource: crates/main/workflows/src/recovery/paused_tasks.rs
  - resource: crates/main/workflows/src/session_refresh.rs
  - resource: crates/main/agent/commands/src/workflows.rs
  - resource: crates/renderer/utils/text/src/input/page_back_registry.rs
---
# Workflows page

Workflows is an app rail page (#1351), beside Monitor, Graph and Usage, not a board view: a
workflow's tasks span projects, so the page never belongs to the open one. `WorkflowsPage` mounts
beside the rail like `StatsPage` (`z-[42]`, `data-dismiss-layer="workflows"`), with its own
Escape: on an open workflow it goes back to the list, on the list it closes the page, and it yields
while a page task window is open or focus is in a field or a terminal. Opening another page closes
it, and so does the Projects rail item. It detaches as pop-out kind `'workflows'`, whose params
(`{ homeProjectId?, workflowId? }`) seed the window on the workflow that was open.

`WorkflowsPageBody` shows the list (`WorkflowsListBody`) or one open workflow
(`LazyWorkflowsView`, which holds the view inside its own error boundary). The canvas is
`crates/libraries/flow-canvas`, which stands in for the React Flow library that 0.74.0 used.

- **The list** reads `workflow:listAll` (`list_all_workflow_summaries`,
  `screen_read.rs`): every workflow on every project, finished ones included, each a
  `WorkflowListEntry` with its home and `projectIds` (the home first, then each project a started or
  planned task is in). A home whose database will not open lists none and is reported
  (`view_list_all`), and so is a workflow that cannot be summarized, which alone is left out
  (`view_list_all_summary`). Each read is a full recompute in the core, so `load_all_workflows` runs one
  at a time: a call made meanwhile joins one trailing read, and its promise resolves after that
  read, so `create_workflow` can open a row that is there. Until the first read lands the list is
  the header over one centered spinner (`workflows-loading`, drawn after the shared 200 ms wait), with
  no toolbar or column headings. When that first read fails (`entries_load_failed`), the page shows
  "Failed to load the workflows" with Retry, which reads again. Rows sit in four outlined sections by
  the state each is shown in (`workflow_shown_state`, below): Running, Paused, Draft and Finished,
  each newest first, and a section with no rows is not drawn. Each section's band folds it into
  `AppConfig.workflowsRunningFolded` / `workflowsPausedFolded` / `workflowsDraftFolded` /
  `workflowsFinishedFolded`, and a search shows its matches through a fold without changing it.
  The project filter is the shared `ProjectsPicker` (the Knowledge Graph's, made generic), and
  New workflow's `NewWorkflowMenu` asks which project the workflow agent starts in.
  `WorkflowProgressPill` draws on each row and in the open header from live per-task state:
  `use_workflow_live_state()` reads each board task's session, activity and reason from the
  session store (one `use_shown` reading per workflow, so one task's
  change redraws one row), and the pure
  `workflow_live_state` (`workflow_live_tasks.rs`) counts done, working (`is_active`, or an agent
  ending its own call) and waiting on you (`requires_user_interaction`), and builds each live task's
  `activity_line`. `progress_shape` (`workflow_progress.rs`) picks one of three shapes on a fixed
  118px track: `per-task` (a dot per task up to 12), `split` (past 12 tasks with at most 8 live, a
  done bar, a dot per live task, an idle bar) and `share` (past 8 live, a bar per kind by share).
  A working dot carries `.kng-pill-breathe`, anchored to the document timeline.
- **A row** is one 40px line: name, state chip, project chips, progress, Activity, Created,
  Duration and a chevron. Activity is `ActivityCellContent`, the Agent Monitor table's cell, for
  the most urgent live task (a wait first, the oldest first, then a working one), with a tip that
  lists every live task by `WorkflowBoardTask.displayId`; a workflow not shown as running, or with
  no live task, has a faint dash. The whole row opens the workflow, and its name is the button Tab reaches. A project
  chip is a link pill (`CARD_REST_CLASS`) that leaves the page for that project's board
  (`show_project_board.rs`, which Open on board shares), switching projects when another is open.
  In the detached window a chip is a plain tag, since that window has no board. Chips that do not
  fit their column collapse to two and "+N". The columns follow the list's own width, a container
  query on the list, and the order never changes. Progress is 196px, which holds the pill's 118px
  track with a three-digit count. Below 1140px Projects, Created and Duration are hidden. From
  1140px Projects and Duration show and Created stays hidden. Past 1550px Created shows, the gaps
  grow to 24px and each Progress pill stretches to its column (`stretch`).
  The state chip is Running's activity mark, Paused's `CirclePause`, Draft's `PencilSparkles`
  and Finished's `CircleCheckBig`.
- **The shown state.** `workflow_shown_state` (`crates/shared/domain/src/workflows.rs`) reads a
  stored `running` workflow as Paused when it has working tasks and every one has an agent a
  person or the idle timeout paused (`WorkflowSummary::paused_tasks`, `paused_tasks.rs`,
  from one session registry scan; a `'system'` pause from a quit or a move is left out). The stored
  state is never rewritten, so card locks, the engine's gates and the phone read it unchanged.
  The list, the header (whose Resume then carries a tip naming what is paused,
  `resume_tip` in `workflow_header.rs`), the task panel's chip, the rail mark and the MCP workflow reads
  (`shownState`) read the shown state. A member session's status change, a change of who paused
  it, or its removal pushes `workflow:changed` (`session_refresh.rs`), so the row moves
  live. Duration stops at the latest of the paused tasks' pause times (`WorkflowPausedTask::paused_at`,
  each read from its session record's `suspended_at`, `workflow_run_span.rs`), and keeps counting
  when one is unknown.
- **The rail item** is always an `ActivityMark`: `workflow-working` in `text-active` while a
  workflow runs (shown state, so one whose every working task is paused does not count),
  `workflow-idle` in `text-attention` when a running or paused one has
  `stalled_tasks`, else muted. A click, or `view.toggleWorkflows` (Mod+Shift+L, global), runs
  `toggle_from_rail`: from elsewhere it restores the page's last view, on the page it shows the list.
- **Two stores.** `workflows_page.rs` holds whether the page shows and its view
  (`{ kind: 'list' }` or `{ kind: 'workflow', homeProjectId, workflowId }`), which survives
  `close()`. Every entry point (a card's Open workflow, a toast, a refused move, the task panel)
  calls its `open_workflow`, which never switches the open project. While the page is detached,
  `open_workflow` in the main window raises the detached window instead and changes nothing here,
  so no page appears unasked when that window closes; the detached window stays on the view it
  has. An open workflow whose row leaves the list (deleted by its agent, an MCP call or the other
  window) takes the page back to the list, once that row has been seen, so a workflow created a
  moment ago is not sent back. `workflows.rs` keeps the
  board's `summaries` and `home_summaries` for card strips and locks, the page's `entries`
  (`load_all_workflows`, run at boot for the rail mark and on every `workflow:changed`), and the
  open workflow's `view_project_id`, `selected_workflow_id` and `detail`.
- **The page's own task windows.** A canvas card opens through `request_workflows_detail` into
  the workflows window layer (id prefix `wf`, anchored `projectId:taskId`), a fifth window layer
  rendered by `WorkflowsDetailLayer` through the Monitor's per-project host, so a task on any board
  opens over the canvas. `use_workflows_detail_ownership` reports the layer as host `'workflows'`, so
  opening a task here closes its board window and the reverse, through the core's displacement. The
  windows live only while their workflow stays open: they are dropped on the way back to the list,
  on another workflow, on `close()` and on a detach, so the layer has no workspace persistence and
  never parks. A late open that lands after the page left its workflow mounts nothing. Open on
  board closes the page and opens the task on its board; a detached page has none. Light dismiss
  (`use_click_outside_to_close()`) reads empty canvas as dead space: the canvas wrapper
  carries no `data-no-dismiss`, so a clean click on `.react-flow__pane` closes the windows per
  `windowLightDismiss`, and the same click's `on_pane_click` clears the inspector's task. A pan never
  closes one, because the canvas passes the hook's `CLICK_DRAG_THRESHOLD_PX` to `Flow::new`,
  and both measure a press the same way (straight-line
  travel, latched once crossed). The card root (`WorkflowTaskNode`) carries `data-no-dismiss`,
  because its ports show a crosshair rather than a pointer cursor.
- **The open header** (`WorkflowHeader`): a breadcrumb (#1401), the lifecycle button, the
  progress pill, Find a task (`workflow-find`, which narrows the canvas by title or number in place
  of the board's filters), and Open in new window. The one rule between the name and the lifecycle
  button has 12px on each side.
- **The breadcrumb** (`WorkflowBreadcrumb`) is a `nav` with an `ol`: the origin crumb when there is
  one (`workflow-crumb-origin`, below), then Workflows (`workflows-back`, the rail's `workflow-idle`
  mark at the 16 floor, untoned), and the name with its chevron menu (Rename, Delete workflow, after which the page shows the list) as the current
  page. Each crumb is a quiet button (medium weight, muted, a fill on hover). The first crumb's 16px
  icon sits in the list title's 18px icon slot and its word at the list title's x, so the step from
  list to workflow moves nothing (task #1376). Which crumb comes first is `resolve_first_crumb`
  (`workflow_breadcrumb.rs`), from the page store's `origin`:
  - **Opened from a board** (a card's Open workflow, a refused move's toast, task detail's
    Workflow panel over the board): that project (`Folder`), which leaves the page through
    `show_project_board`, so the board's task windows are where they were.
  - **Opened from task detail over the Agent Monitor**: the Agent Monitor (`SquareActivity`), which
    closes the page and reopens the Monitor, or raises its own window when it is detached. Monitor
    task windows survive its close, so the window it came from is there. A task window over the
    Knowledge Graph records the open project's board: the Graph is not an origin, so its crumb
    goes to that board.
  - **No origin** (the list, the rail, New workflow): the open project when the workflow has a
    task in it (the board store's tasks, else the list entry's `projectIds`), otherwise
    the home project.
  - **Detached**: none, so the window reads Workflows and the name.

  `current_workflow_origin()` (`workflow_origin.rs`) reads the origin at the click, before the
  caller closes the Monitor. It lives beside the components, not in the store, so one store
  does not reach into another. `show_list()`, `close()` and an origin-less `open_workflow` clear
  it, so the page forgets where it came from at the first step off the workflow.

  When the row runs short, `use_breadcrumb_collapse` measures the crumbs at each step with the name
  out of the count, and `choose_collapse_step` (the board toolbar's) picks the first step that leaves
  the name its own width up to 120px (`breadcrumb_name_room`). Step 1 hides the first crumb's word,
  step 2 the Workflows word too, each through a `data-collapse-*` attribute on the `nav`. The
  project word also caps at 220px. A crumb's Tooltip names it only while its word is cut or hidden.
- **The mouse back button** on an open workflow goes where the first crumb goes, or to the list
  when there is no origin, the origin's project is gone, or the page is detached (`page_back_target`). `WorkflowsView` registers it
  in `page_back_registry.rs`, and `navigate_from_mouse` takes one back step: a Browser pane
  that can go back first, then the page. It refuses where Escape does (`workflows_page_back_blocked`:
  the settings panel, a page task window, or a registered overlay such as the Delete confirm).

```
crates/renderer/components/workflows/src/
  workflows_view.rs          # header, agent pane, canvas, inspector, dialogs, the canvas card menu
  workflow_agent_pane.rs     # the workflow agent's terminal, Pause / Resume, and the plan hold while it works
  workflows_page.rs          # the in-app page beside the rail: its Escape, its detail layer
  workflows_page_header.rs   # the 51px header, detachable in the app, plain in the pop-out
  workflows_page_body.rs     # the list, or one workflow through LazyWorkflowsView
  workflows_list_body.rs     # toolbar, Running, Paused, Draft and Finished sections, rows
  new_workflow_menu.rs       # New workflow's "Pick a project" menu
  workflow_progress_pill.rs  # the progress dots and bars, breathing working dots, done/total count
  workflow_progress.rs       # pure: the pill's shape (per-task, split, share)
  use_workflow_live_state.rs # a workflow's tasks' live sessions, read from the session store
  workflow_live_tasks.rs     # pure: live counts and each live task's activity line, most urgent first
  workflow_state_chip.rs     # Draft, Running, Paused, Finished
  workflows_detail_layer.rs  # the page's task-window layer
  use_workflows_detail_ownership.rs # the layer's ownership host, mounted for the lifetime of the window
  workflow_header.rs         # the breadcrumb, Start / Running / Resume, progress, Find a task
  workflow_breadcrumb_view.rs # where you came from, Workflows, and the name menu (Rename, Delete)
  workflow_breadcrumb.rs     # pure: the first crumb, the mouse back target, the collapse steps
  use_breadcrumb_collapse.rs # measures the crumbs and picks the step
  workflow_origin.rs         # where a workflow is being opened from, read at the click
  workflow_back.rs           # goes to a crumb's target; the guard Escape and the mouse back share
  workflow_canvas.rs         # the canvas: cards, lane-routed edges, tools, Find a task hiding
  workflow_task_node.rs      # one card: ports, the full-card link target, the drop hint
  workflow_canvas_card.rs    # the board's card body under the workflow strip, as tall as its content
  canvas_card_heights.rs     # each card's measured height for the layout; an estimate until measured
  canvas_arrange.rs          # what Auto layout moved, so those cards slide and their links hide meanwhile
  workflow_inspector.rs      # run order, route rail with Run and Wait (a plan step's Wait is its plan approval), links, Add blocker, footer (canvas and task detail)
  plan_step_wait.rs          # what a plan step's Wait shows, why it locks, and which plan step sets the task's one value
  workflow_card_menu.rs      # the board's card menu with Open on board
  task_workflow_panel.rs     # task detail's workflow panel: the inspector for the task's own workflow
  workflow_dialogs.rs        # Start, Delete, Remove and Rename confirms
  workflow_strip.rs          # the strip on a card (canvas and board) and its step track
  workflow_track.rs          # pure: the track's stops, the board's To Do, the route, the board's Done
  workflow_edge.rs           # a link through the lanes between columns; a selected task's links flow
  workflow_canvas_context.rs # the workflow a node reads for its link hint
  workflow_graph.rs          # pure: waiting, link and route guards, run order
  workflow_layout.rs         # pure: the layered auto layout
  workflow_text.rs           # pure: count and progress sentences, each a whole translated message
  workflow_aria_labels.rs    # the canvas's screen-reader labels, in the session's language
crates/renderer/components/board/src/
  workflow_task_card_body.rs # a workflow task's board card: the strip, and the To Do footer
  card_links_preview.rs      # a 400ms rest on a workflow card previews its links; a press on it holds them through the drag and after the drop while the pointer stays on it
  workflow_links_overlay.rs  # a card's links: the canvas's flowing lines and title-row ports, clipped below the header row, re-measured on scroll, resize, card height and every frame of its card's drag; trimmed, ringed and bordered as the canvas draws a selected card's, faded in and out
  workflow_menu_items.rs     # Open workflow, in the card menu's navigation item
  delete_task_dialog.rs      # the Delete task confirm, shared by the board card and the canvas menu
crates/renderer/utils/
  board/src/board/board_workflow.rs   # a card's workflow facts from the summaries, and the lock asked on the board
  text/src/look/motion_reduced.rs    # the Animations setting (or the system's reduced motion), read when a motion starts
  text/src/tasks/workflow_refusal.rs  # a refused move: the refusal sentence in the session's language, a click that opens the workflow, the links overlay
```

- **One store** (`workflows.rs`): the project's summaries (each carries `board_tasks`, every
  card's waiting-for, the next route column of a stopped card and whether it has links), other projects' summaries for cards on this board, the
  selected workflow's detail, task panels' watched details, and the links overlay. Edits address a
  workflow by home project and id (`set_route_in`, `set_wait_in`, `set_link_in`, `remove_task_in`), so task
  detail acts on the task's own workflow whatever the view shows. A card reads only its own
  part of the board (`use_shown`), and a reload of the list keeps the rows that did not change
  (`share_entries`). A window
  that shows a workflow has its own store and follows `workflow:changed` itself: the detached
  Workflows page, Agent Monitor and task windows each follow the message with `handle_changed`. After
  a new core has started, the lists and watched details load again (`load_watched_details`,
  `crates/app/src/screen/reload.rs`). The
  Agent Monitor and task windows show a workflow only in a task's workflow panel, so they act on a
  push only for a workflow a panel watches, and the panel reads the list (`load_all_workflows`) when it
  opens there. That read covers every project, on the core's thread.
- **The inspector's route has a Run column and a Wait column** (#1333). One header row
  (`workflow-route-columns`) carries the section's ROUTE heading on its left
  (`workflow-route-heading`; #1352 moved it there, so the section has no heading line of its own)
  and labels the two columns "Run" and "Wait" on its right, each with an `InfoTip` ("Off skips
  this column." and "When its agent is done, the card waits for you."). Each route step row has its Run switch and,
  24px to its right, a Wait checkbox (`workflow-route-wait-<swimlaneId>`, with `data-wait` set to
  `asked`, `board`, `plan` for a checked plan step, or `none`; `wait_marker`, `plan_step_wait.rs`). The To Do and Done rows have no checkbox: a card waits in To Do
  until it starts, and Done ends it. The checkbox reads `WorkflowRouteStep.wait`
  (`'asked' | 'board' | null`), which `route_steps` and `planned_route_steps`
  (`crates/shared/domain/src/workflows/route.rs`) fill only when they are given waits; the board card and the
  Monitor pass none, so it is null there. A Board Wait shows checked and disabled with the tip
  "Only a person moves a card out of {column}.", a skipped step shows a disabled checkbox with
  "Turn on Run for {column} to wait there.", and a step the task has reached is locked with the
  route's existing reason. The checkbox takes its own click, so it never flips the row's Run
  switch. A toggle sends the task's complete list of Asked Waits through `set_wait(key, ids)` (the
  selected workflow) or `set_wait_in` (task detail), never a
  Board Wait, to `workflow:setWait`. The core refuses it while the workflow agent works
  (`require_agent_idle`), and `set_view_wait` (`screen_edit.rs`) edits the plan of
  a workflow not started or goes through `set_task_waits_by_ids` for a started one. A refusal shows the
  toast "Couldn't change where the task waits". Turning Run off clears that step's Wait, since a
  route change keeps only the waits still on the route.
- **A plan step's Wait is the task's plan approval** (#1352). The core stamps `WorkflowRouteStep::plan`
  (`{ canApprove, agentName }`) on every column of the task's track that runs in plan mode once
  its Board Profile is folded in, skipped ones included (`read_task_plan` and
  `read_planned_task_plan` in `crates/main/agent/launch/src/plan_approval/workflow.rs`, which read the task's plan approval in the
  same pass), and never reports an Asked Wait there.
  The checkbox (`data-plan-step="true"`) is checked for Manual and clear for Automatic, with the
  tips "You approve the plan. Approving moves the card on." and "Kangentic approves the plan, and
  the card moves on." A click sets the task's plan approval, with the value through
  `normalize_task_plan_approval`, never the Waits. A task has one value, so the first plan step on
  the route that it has not passed, that is no Board Wait and whose agent can approve plans sets
  it (`controlling_plan_step`, `plan_step_wait.rs`). Every other plan step shows the same value
  locked with "Follows {column}. A task has one plan approval." In order, a skipped plan step is
  clear and locked with the Run reason, a Board Wait one checked and locked with the board's, one
  whose agent cannot approve plans checked and locked with "Kangentic can't approve {agent}'s
  plans, so they wait for you.", and a passed one locked with "It has passed {column}, so it can no
  longer change." Run off therefore adds no row and moves nothing below. There is no Plan
  approval section above the route any more, in the inspector or in task detail's panel.
- A step name the row cuts short has a
  Tooltip with the full name. When the workflow spans projects, or has a task in a project with
  several boards, a line (a board icon, `workflow-route-board`) says where the task's columns are: the
  board's name within one project, and across projects `project > board`, or the project's name alone
  where it has one board. The line sits above the task's title in the inspector header, and above the
  workflow row in task detail's Workflow panel.
- **The lock on the board** is the core's own predicate (`crates/shared/domain/src/workflows/lock.rs`), asked by the
  drop and by `move_task` before the card moves, so a refused card never slides and snaps back.
  A card only its workflow moves (`is_locked_on_board`) is held to its column for the whole drag
  (`use_board_drag_drop`: its collisions see only that column's cards, and a modifier keeps it from
  moving sideways), so it can be reordered there and never reaches another column. The core still
  refuses on its own for every other path.
- **An ordinary card pays nothing:** only a task with `workflow_id` mounts `WorkflowTaskCardBody`,
  which holds the workflow subscriptions.
