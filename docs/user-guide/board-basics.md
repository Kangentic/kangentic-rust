---
type: Guide
title: Board basics
description: "First launch and the welcome screen, the seven default columns, the Quick Find search palette (Ctrl+Shift+F, #42 ticket search) and filter popover, kangentic.json team sharing, the app rail, the project sidebar with its groups and boards, announcements, the status bar and the npx kangentic CLI."
tags: [board, sidebar, search, columns]
sources:
  - resource: crates/main/ipc/task-lifecycle/src/projects/project_setup.rs
  - resource: crates/renderer/components/conversation/src/layout/welcome_screen.rs
  - resource: crates/renderer/components/conversation/src/layout/welcome_readiness.rs
  - resource: crates/renderer/components/workflows/src/search_palette.rs
  - resource: crates/renderer/components/common/src/pickers/filter_popover.rs
  - resource: crates/renderer/components/sidebar/src/sidebar/project_sidebar.rs
  - resource: crates/renderer/components/sidebar/src/sidebar/project_sidebar/sidebar_project_order.rs
  - resource: crates/renderer/components/sidebar/src/sidebar/project_sidebar/use_sidebar_drag_drop.rs
  - resource: crates/renderer/components/sidebar/src/sidebar/project_sidebar/sidebar_drop.rs
  - resource: crates/renderer/components/sidebar/src/sidebar/project_sidebar/sidebar_drop_slot.rs
  - resource: crates/renderer/components/sidebar/src/sidebar/project_sidebar/sidebar_footer_actions.rs
  - resource: crates/renderer/components/sidebar/src/sidebar/project_sidebar/sidebar_counts.rs
  - resource: crates/renderer/components/sidebar/src/sidebar/project_sidebar/project_context_menu.rs
  - resource: crates/renderer/components/sidebar/src/sidebar/project_sidebar/board_context_menu.rs
  - resource: crates/renderer/components/sidebar/src/sidebar/project_sidebar/project_board_list.rs
  - resource: crates/renderer/components/sidebar/src/sidebar/project_sidebar/sidebar_board_actions.rs
  - resource: crates/renderer/components/sidebar/src/sidebar/project_sidebar/use_sidebar_row_counts.rs
  - resource: crates/renderer/components/sidebar/src/sidebar/project_sidebar/group_context_menu.rs
  - resource: crates/renderer/components/sidebar/src/sidebar/project_sidebar/sidebar_name_dialog.rs
  - resource: crates/renderer/components/conversation/src/layout/app_rail.rs
  - resource: crates/renderer/components/conversation/src/announcements/announcements_page.rs
---
# Board basics

The board is where tasks live: columns, filtering, the board files a team shares, the sidebar of
projects, the CLI and the status bar. Tasks themselves are in [Tasks](tasks.md).

## First Launch

When you first open Kangentic with no existing projects, a welcome screen greets you with an **Open a project** button. Click it to select a project folder and get started.

The welcome screen also detects Git and your installed agent CLIs, showing each one's version, or an install link when it is missing and a login command when it is found but unauthenticated. Setup counts as ready once Git and one agent that is not signed out are found. The setup panel then starts collapsed and names what it found. An agent that is installed but signed out does not block a working setup: it is listed after the ready agents with a **Copy login** link. The panel opens and asks you to sign in only when no agent can run. Two links in the footer open in your browser: **Read the setup guide** and **Pair a phone**, the latter covering the mobile companion app (see [Mobile bridge overview](../integrations/mobile-bridge/overview.md)).

On later launches, Kangentic reopens the project you last had open. A start with `--cwd=<folder>` opens the project of that folder instead, and makes one where there is none.

Closing the window does not end your agents. They go on working, and the next start opens a window on them.

When a project is opened, Kangentic initializes a `.kangentic/` directory inside the project folder and creates a board with default columns. A folder where Kangentic cannot write to `.kangentic/` is not added, and a toast says so.

Kangentic never edits your repository's `.gitignore`. The `.kangentic/` folder carries a `.gitignore` of its own, and the first open adds `.kangentic/`, `.claude/settings.local.json` and `kangentic.local.json` to the clone's `.git/info/exclude`, which git never commits and which covers every task worktree. Kangentic writes that block once, so a personal file you delete from it stays deleted. Delete the block's `# kangentic: local project files` line too and the next open adds the block again. Some agents add `.kangentic/` back when they start, because their hooks keep a copy there.

## Default Columns

New projects start with seven columns:

| Column | Role | Behavior |
|--------|------|----------|
| **To Do** | todo | Holding area. No agent runs here. Moving a task here kills its session and removes its worktree. A task that did its own work also loses its PR link. |
| **Planning** | (plan mode) | Spawns the agent in plan mode. Agent creates a plan, then task auto-moves to Executing. |
| **Executing** | (auto) | Spawns the agent in default permission mode. Agent works on the task. |
| **Code Review** | (auto) | Agent keeps running. Add a message telling it how to review the work (e.g. review the diff and fix what it finds). |
| **Testing** | (auto) | Agent keeps running. Add a message telling it how to test the work (e.g. open a PR and drive its checks green). |
| **Merge** | (auto) | Agent keeps running. Add a message telling it how to ship the work (e.g. merge a verified PR and pull back). |
| **Done** | done | Suspends the session (preserving context) and archives the task. |

None of the default columns carries automations or a description: the defaults are names, icons,
and colors only, since what a column should do when a task arrives depends on your repo and agent.
Both are yours to fill in from the Column Manager.
Message examples in this guide, like `/code-review`, come from Kangentic's own development
board, not from the defaults. A column's message to its agent is one kind of automation, a
**Send message to agent** row; see [Automations](columns-and-automations.md#automations).

## Column Widths and Collapsing

How wide a column with tasks is comes from the **Column width** setting (Settings > Board).
Narrow, Default and Wide are fixed widths, and a board with more columns than fit scrolls sideways.
**Fill** sizes the columns to the window instead: they split its width evenly, so a board with many
columns fits without scrolling until each would be narrower than 200px.

With **Shrink empty columns** on (Settings > Board, off by default), a column with no tasks
narrows to its header and opens again when a task arrives. Every empty column takes the same
width, that of the widest header on the board, so the row stays even and a card moved between two
columns never resizes a third. A filter or a search does not narrow a column: empty means no
tasks, not no matches. The Done column never narrows. It is off by default because agents and
automations move cards on their own, and each move that empties or fills a column changes the
row's layout.

To put a column away yourself, open the menu at the right end of its header and click
**Collapse column**. The column becomes a narrow strip showing its icon, its name and its task count. Click the strip to open it
again. A collapsed column still takes a drop: drag a card onto the strip and the column opens with
the card in it. A task an agent or an automation moves into a collapsed column leaves it collapsed,
and the count on the strip goes up. Which columns are collapsed is remembered per project, on this
machine only.

## Board Filtering

The board supports filtering to help you focus on relevant tasks across all columns.

### Search Palette

Press **Ctrl+Shift+F** (Cmd+Shift+F on macOS) to open the global search palette. **Ctrl+F** (Cmd+F) opens it too, except on the board, where it goes to the board search. The same overlay is also reachable from **Find** on the app rail. The palette searches across:

- Tasks (active and archived) by title and description
- Backlog items by title and description
- Session events (tool calls and agent activity)
- Registered projects by name and path
- Past agent conversations, by the words in them - see [Conversation Memory](knowledge-graph.md#conversation-memory)

Quick Find matches words only, and it is instant: it searches from the first key and starts no embedding model. Its last row, **Ask the Knowledge Graph: "what you typed"**, hands the query to the [Knowledge Graph](knowledge-graph.md#knowledge-graph), which answers by meaning. A typed question usually has no keyword matches, and then that row is selected, so Enter asks it.

Type `#<number>` (e.g. `#42`) to search by **ticket number**: the palette matches tasks whose display ID (`#N`) prefix-matches the number (`#4` matches #4, #40, #41, ...) and shows only those, skipping the other result kinds. The board search box (Ctrl+F on the board) accepts the same `#<number>` syntax to filter the board by ticket number.

Default scope is the current project; toggle to **All projects** to widen the search across every registered project. Selecting a hit jumps to the right place: tasks open the detail dialog, session events scroll the Activity Log to the matched event with a brief highlight, backlog hits switch to the backlog view and open the item's edit dialog, project hits switch projects, and conversation hits open the read-only [conversation viewer](knowledge-graph.md#the-conversation-viewer) scrolled to the matched turn (or route to the live terminal if that session is still running).

### Filter Popover

Click the filter icon at the top right of the board to open the filter popover. Filter by:
- **Priority** - toggle one or more of the project's priority levels (None, Low, Medium, High and Urgent by default)
- **Labels** - toggle one or more of the labels on the cards of the board on the screen, its Done cards left out. A picked label stays in the list on a board where no card has it

While filters are active, the Filter button shows how many, right after its label. Click "Clear all filters" at the bottom of the popover to reset. Priority and label filters combine with the search query - a task must match all active criteria to be visible.

## Board Configuration

Kangentic can export your board layout to a `kangentic.json` file in the project root. Commit this file to git so your team shares the same column structure, actions, and transitions.

### Sharing with Your Team

When you open a project, Kangentic automatically writes `kangentic.json` with the current board state. Commit and push this file. When teammates pull it, Kangentic detects the change and applies it at once, or shows a banner offering to apply it when Auto-apply changes (Settings > Board > kangentic.json) is off (see [Applying Changes](#applying-changes)).

The sync runs both ways. Opening a project also reads an existing `kangentic.json` back INTO your database first, before that write - so editing the file by hand is a genuine way to change the board, not just a record of it. That read happens with no banner and no prompt, and the file wins where the two disagree. A file that cannot be read, such as one with git merge conflict markers, is never overwritten: the board loads from the database and a banner says the file needs fixing. See [Board Config Sync](../settings/board-config.md#board-config-sync-kangenticjson) for the full rules.

### Personal Overrides

Create a `kangentic.local.json` in the project root for personal customizations (column colors, icons, extra columns). Kangentic keeps this file out of git through the clone's `.git/info/exclude`, and it merges on top of the team config.

### Applying Changes

When `kangentic.json` changes on disk (for example, after you pull a teammate's commit), the board applies the change at once. To review each change first, turn off Auto-apply changes on the Board settings tab's kangentic.json card: a reconciliation banner then appears at the top of the board, and you click "Apply" to reconcile the file into your database, or dismiss to ignore it. A change to your own `kangentic.local.json` applies at once, with no banner.

If a teammate removes a column that still has your tasks, the column becomes a "ghost" (hidden but preserved). Once you move all tasks out of the ghost column, it is automatically deleted.

## App rail

The app rail runs down the left edge of the window, beside the sidebar. Each item is an icon over one word, and its tooltip gives the full name and the shortcut.

| Item | What it does |
|------|--------------|
| **Projects** | Shows or hides the sidebar. While a page is showing, it returns to the board. |
| **Find** | Opens the [search palette](#search-palette) over whatever is showing, and is lit while it is open. |
| **Terminal** | Shows or hides the [Command Terminal](command-terminal.md), and is lit while it is open. Its icon shows what your terminals are doing. |
| **Monitor** | Opens the [Agent Monitor](agent-monitor.md#agent-monitor). |
| **Graph** | Opens the [Knowledge Graph](knowledge-graph.md#knowledge-graph). |
| **Usage** | Opens [Usage Stats](agent-monitor.md#usage-stats-dashboard). |
| **Workflows** | Opens the [Workflows page](workflows.md). Its icon moves while a workflow works. |
| **Update** | Opens the Updates page: the update status and the release notes. An app built from this repository never finds an update. |
| **News** | Opens [Announcements](#announcements). Its badge counts the ones you have not read. |
| **Settings** | Opens [Settings](settings.md) as a drawer beside the rail. The rail stays live while it is open: any other item closes Settings and goes there. |

Monitor, Graph, Usage, Workflows, Update and News each open as a page beside the rail, so the rail stays in reach, and the item of the page that is showing is lit. A page you moved to a window of its own leaves the rail on Projects, and its item brings that window to the front. On the Monitor, Graph, Usage and Workflows pages, which cover every project, the title bar hides the project name.

## Sidebar

### Multi-Project

The sidebar shows all your projects. Click one to switch to it. A project with several boards folds or unfolds on a click instead, and you open one of its boards. Each project has its own boards, columns, and sessions. Drag projects to reorder them. A project dropped on a group's header goes to the top of that group. Dropped on a row in another group or among the ungrouped projects, it lands above or below that row, whichever half you hold it over, and a dimmed copy shows the spot before you let go. Ungrouped projects stay above the groups, so to take a project out of its group, drop it there, or drag it to the top of the list when every project is in a group. Drag a group by its header to move it with its projects, or use **Move up** and **Move down** in its menu, which also has Rename, Add project (into that group) and Delete. The order persists across app restarts. New projects appear at the top.

**Add project** is at the foot of the sidebar, and the caret beside it opens **Add group**, **Add project** and **Add board**, which adds to the open project. Right-clicking the list offers the same three. A group and a board ask for a name first. To hide the sidebar, click the panel icon at the right end of its header, click **Projects** on the app rail, or press `Mod+Shift+E`. Hidden, only the app rail shows, and Projects brings the sidebar back.

The selected project is the lit row, or its open board's row while its boards show. A row's **...** button opens the same menu a right-click does. A project's menu has Rename, Edit columns, Project settings, Open in Explorer, Add board, Duplicate board, Move up, Move down and Delete. Move to group is there too when there is another group, and Remove from group while the project is in one. Edit columns and Duplicate board are there while the project has one board. With several, each board has its own menu. Rename edits the name in place: Enter saves, Escape cancels.

If a project's folder is moved or renamed while Kangentic is closed, opening it shows a "Project Folder Not Found" dialog with a "Locate Folder..." button to re-point the project at its new location. To relocate proactively, Project Settings > General > **Move...** has Kangentic move the folder itself (see [Moving a project](settings.md#moving-a-project)). Because tasks and board history are keyed by project id, they are preserved across a relocation. Each agent's session data and per-project settings that live outside the project folder keyed by the old path (Claude transcripts, Codex/Gemini/Qwen trust and chats, OpenCode's session DB, Droid session dirs, Copilot workspaces) are migrated automatically, so suspended sessions still resume at the new location. See [Project relocation](../integrations/agents/project-relocation.md#project-relocation) for the per-agent details.

### Several boards in a project

A project starts with one board. Add another when some of its tasks need different steps, such as a short board for bug fixes. Each board has its own columns, column settings and automations. The backlog, labels, priorities, Board Profiles and workflows belong to the project, so every board shares them.

- **Add one** with **Add board** in the project's menu. It asks for a name, and starts with To Do and Done. The board you already had is called Default from then on, and you can rename it.
- **Duplicate board** copies a board's columns, settings and automations. It never copies tasks.
- **The boards are listed under their project.** Click one to open it, drag to reorder, and click the project's row to fold them away, as on a group. A project opens on the board you last had open, and the title bar names it.
- **A board's menu** has Rename, Edit columns, Open in Explorer, Duplicate board, Move up, Move down and Delete.
- **Delete** asks first, with the number of tasks, and deletes them too, the ones in Done included. It is refused while an agent works on one of them or an unfinished workflow uses the board, and a project always keeps one board.

A project with one board shows no board rows. A board's columns and tasks are drawn alone: Done and its count, the terminal tabs under the board, the label filter and **Edit columns** are of the board on the screen.

Opening a task of another board, from a notification or a search, shows that board.

**Move to** in a card's menu, in its window and in the Agent Monitor lists the columns of the card's board, and then the project's other boards with theirs. The task keeps its number, worktree and conversation, and the column it lands in decides what runs. A move from the card or its window tells the column and the board in a toast. Dragging and the keys that move a task stay on the board, and a finished task goes back to a column of its own board.

### Idle Badges

Each project row counts its idle agents (waiting for input or stopped) and its working ones, so you notice when an agent needs attention in any project. A project with its boards showing leaves these counts, and the paused count below, to each board's row. A folded project counts all its boards, and a folded group all its projects.

### Paused count

A project row also counts its paused cards: every card whose footer reads Paused or Paused while idle, in any project. The count comes last in the row, in gray, with the paused mark. Hover it to list the cards, one line each with its number, title, column and state, up to eight. Clicking it does what a click on the rest of the row does. A row shows at most three counts, so when idle, working and terminal counts all show, the paused cards are listed in the tip of the agent counts instead. The count hides when the sidebar is narrower than 280px, to leave the project name its room. An Automations paused banner does not count, since that pauses the column's automations, not the agent.

### Command Terminal Indicator

Command Terminals keep running when you hide the layer and when you switch projects, so a project you are not looking at can still be holding live terminals. Each project row shows a terminal glyph and a count when it has any, alongside the agent idle/thinking counts, colored the same way as the toolbar's Command Terminal button: green while a terminal is working, amber when one is waiting on you, muted when it is just sitting there. It sits next to the agent idle/thinking counts rather than merging with them, since a Command Terminal is not a task agent. Click it to switch to that project and reopen its terminals. A folded group adds up its projects' terminals, and a click opens the first project with a terminal in the state the glyph shows. With the sidebar hidden, **Terminal** on the app rail still shows the open project's.

### Announcements

Occasionally Kangentic has a product announcement (for example, a call for mobile-app beta
testers). A new one shows as a count on **News** on the app rail, and nothing is drawn over the
board. News opens the Announcements page. **Latest** shows the newest announcement in full, with
its links and QR codes. **Earlier** lists the rest as cards, newest first, so one that has since
expired stays readable. Click a card to open it in place. A card you have not opened has a blue
edge and a **New** chip, and one you have says **Read**. `Escape` closes the page.

The badge on News counts announcements you have not read. The latest counts as read once the page
shows it, and an earlier one when you open its card.

Announcements are fetched from a static file on the public GitHub repo - no account, no tracking,
and if the feed is unreachable (offline or self-hosted setups) no new ones appear, though your
history stays available. See
[In-App Announcements](../releases/announcements.md#in-app-announcements) for the feed
mechanics.

## CLI

`npx kangentic` installs and opens the Electron app. This app has no release yet, so this command does not install or open it.

With the Electron app you can also open a project from the terminal:

```bash
npx kangentic /path/to   # Open a specific project path
npx kangentic            # No path: reopen your last project
```

The app itself takes the folder as `--cwd=/path/to/project`. Without it the app reopens the project you last had open, or shows the welcome screen on a first run. While its window is open, a second start only brings that window to the front, as in 0.74.0.

## Status Bar

The status bar runs along the bottom of the window, providing at-a-glance metrics for the current project.

| Element | Description |
|---------|-------------|
| **Agents** | Count of actively running agent sessions (green when > 0), plus queued count if any |
| **Tasks** | Count of active (non-done) tasks on the board that shows |
| **Agent not found** | Named in red when the CLI of the project's agent is not on this computer |
| **Version** | The app's version. A click opens the Updates page |

## Tips

- **Plan mode workflow:** Use a Planning column with Permission Mode set to Plan and **After Plan Mode** pointing to your Executing column. The agent plans first, then auto-moves to execution when the plan is approved. Set **Plan approval** to Automatic to have Kangentic approve each plan, so the task moves on without waiting for you. With it, MCP tools your Claude allow rules name also run while the agent plans, without a prompt.
- **Column messages:** Add a **Send message to agent** automation on a Code Review column to automatically ask the agent to review its own code when tasks arrive. Prose works: "Review the diff on this branch and fix what you would change."
- **Concurrent agents:** Raise **Max concurrent sessions** (Settings > Performance) to run more agents in parallel. Each needs its own worktree to avoid conflicts.
- **Resume from Done:** Unarchive a completed task and drag it back to an active column. Kangentic recreates the worktree from the preserved branch on the fly, and the agent picks up exactly where it left off. If the agent deleted that conversation in the meantime, it starts a new one from a recap instead (see [Session Persistence](sessions-and-worktrees.md#session-persistence)).
