---
type: Reference
title: Project relocation
description: How project:relocate repoints or moves a project, suspends its sessions and calls on_project_relocated, and a per-agent table of the path-keyed state each CLI migrates (Claude slugs, Codex trust headers, Grok encoded dirs) and the residue it accepts.
tags: [agents, projects, relocation]
sources:
  - resource: crates/main/ipc/task-handlers/src/projects/project_relocate.rs
  - resource: crates/main/agent/launch/src/folders/relocation.rs
  - resource: crates/main/agent/adapters/claude/sessions/src/claude/project_relocation.rs
  - resource: crates/main/agent/adapters/claude/adapter/src/claude/physical_path.rs
  - resource: crates/main/agent/adapters/qwen-code/src/trust.rs
  - resource: crates/main/agent/adapters/droid/src/project_relocation.rs
  - resource: crates/main/agent/adapters/opencode/src/opencode/relocation.rs
  - resource: crates/main/agent/adapters/gemini/src/gemini/relocation.rs
  - resource: crates/main/agent/adapters/codex/src/codex/project_relocation.rs
  - resource: crates/main/agent/adapters/copilot/src/copilot/project_relocation.rs
  - resource: crates/main/agent/adapters/grok/src/relocation.rs
  - resource: crates/main/agent/adapters/antigravity/src/antigravity/trust.rs
---
# Project relocation

A Kangentic project relocates in one of two ways, both handled by the `project:relocate` message
handler (`crates/main/ipc/task-handlers/src/projects/project_relocate.rs`): the user moves the folder outside
Kangentic and points us at the new location (`repoint` mode, reached from Project Settings or the
Locate Folder dialog), or Kangentic moves the folder itself in one step (`move` mode, reached
from the Project Settings "Move..." button). In both modes the handler suspends the project's own
live sessions, then rewrites the stored DB paths (`tasks.worktree_path`, `sessions.cwd`, and
`file_path` in `task_attachments` and `backlog_attachments`), then calls the optional
`on_project_relocated(old_path, new_path)` hook on every registered adapter (best-effort, per-adapter
error handling). By the time the hook fires the folder is already at `newPath`. Each adapter migrates
the per-project data its CLI keys to the absolute path OUTSIDE the project folder, so sessions
stay resumable. The shared mechanics (path-pair collection across the project root plus on-disk
worktrees, directory rename/merge, backup + atomic write, serial lock) live in
`crates/main/agent/launch/src/folders/relocation.rs`; per-adapter logic lives in each adapter's
crate.

Attachment rows store absolute paths under `.kangentic/tasks/` and `.kangentic/backlog/`. Before
the handler rewrote them (Sentry DESKTOP-5S, #1108), a relocate left every earlier attachment
pointing at the old folder: no preview, no Open, and a move to another project or a backlog
promote dropped the file. Those rows heal at the next project open: `heal_attachments` (`crates/main/ipc/task-handlers/src/projects/open.rs`) calls
`heal_moved_files` on both tables, which points a row at the same file in the
project's own attachment folder when the stored file is gone and that one exists. It removes
nothing, so it runs without the ownership proof the sweeps need.

Suspending the project's own sessions fully terminates their PTYs before the folder moves (the
quiesce that lets the move succeed on Windows, where a directory cannot be renamed while a
process holds a handle inside it). The background deleter of worktrees a Done move set aside
stops after its current batch before the move too (`stop_removed_worktree_deletion`), and the next
project open at the new path deletes what it left (see
[Done removal](../../architecture/worktrees/worktree-lifecycle.md#done-removal)). A spare worktree
build stops before the move as well, and every spare no task names is discarded at the new path
after the `git worktree repair`, never repaired: its pnpm junctions name the old location (see
[The spare worktree](../../architecture/worktrees/worktree-creation.md#the-spare-worktree)). The quiesce does
NOT cover an unrelated agent session running in a DIFFERENT project or an external terminal:
such a session can still hold a shared global config (e.g. `~/.claude.json`) in memory and overwrite the migrated keys on its next save. Kangentic
only manages its own sessions and does not detect or kill those, so that residue is accepted (the
same caveat the Claude adapter documents).

| Agent | What migrates | Documented residue / notes |
|-------|---------------|----------------------------|
| Claude | `~/.claude/projects/<slug>/` transcript dirs and `~/.claude.json` `projects` keys (backup `~/.claude.json.kangentic-backup`). With an inherited `CLAUDE_CONFIG_DIR`, both are that folder's: `<dir>/projects/<slug>/` and `<dir>/.claude.json`, with the backup beside it. On macOS and Linux, a project reached through a symlink moves under its physical path first, the path Claude files both under, then under the path as given. | - |
| Qwen Code | `<runtime>/projects/<slug>/` chats and subagents, `<runtime>/tmp/<sha256>/` history, and `~/.qwen/trustedFolders.json` keys. `<runtime>` is `QWEN_RUNTIME_DIR`, then the new location's `advanced.runtimeOutputDir`, then `~/.qwen`. | - |
| Droid | `~/.factory/sessions/<cwd-slug>/` session dirs. | Best-effort: Droid is closed source, so resume resolution around the slug dir is not authoritatively documented. |
| OpenCode | `session.directory`/`session.path`, `project.worktree`, `project_directory.directory` columns in `~/.local/share/opencode/opencode.db` (one transaction), and OpenCode 2's `session_v2.directory`/`session_v2.path` and `worktree.directory` in the same file. | No file backup (live WAL DB; rollback = status quo). `project.sandboxes` left untouched. Project id is git-derived, so sessions are never orphaned, only re-scoped. |
| Kilo CLI | The same OpenCode 1 columns in `<data>/kilo/kilo.db` (`migrate_open_code_project_data` with Kilo's database path). | As OpenCode: no file backup, one transaction. |
| Gemini | `~/.gemini/projects.json` key, `.project_root` markers under `tmp/`+`history/<slug>/`, and `~/.gemini/trustedFolders.json` keys; slug dirs renamed opportunistically on a basename change. | When the new-basename slug is already taken, the old slug is kept (Gemini still resolves via the registry, but Kangentic's basename-keyed chat locator cannot find the old chats - a pre-existing Gemini basename-collision limitation). |
| Codex | `[projects.'<path>']` trust headers in `~/.codex/config.toml` (line-based, preserving quote / `\\?\` prefix / separator style). | Rollout JSONLs under `~/.codex/sessions/` are intentionally NOT touched: `codex resume <id>` resolves by session id, so resume already survives a move. Only the cwd-filtered resume picker shows residue (it has an `--all` escape hatch). |
| Copilot | `cwd` / `git_root` lines in `session-state/<uuid>/workspace.yaml`, in `~/.copilot` and in every Kangentic session's own config home (`<project>/.kangentic/sessions/*/copilot-config/`), where Kangentic's sessions live. | Best-effort and version-fragile (v1.0.52+ resumes in the saved cwd). The `~/.copilot/session-store.db` cache is left untouched, so picker/search residue is accepted. |
| Aider | None. | History (each session's `.aider.chat.history.<id>.md`, and Aider's shared `.aider.chat.history.md`) lives inside the project folder and moves with it. |
| Cursor | None. | No cwd-keyed external session store Kangentic depends on. |
| Oz (Warp) | None. | No resumable on-disk session state. |
| Ollama | None. | No resumable external session state; `on_project_relocated` omitted. |
| Kimi | None migrated. | `on_project_relocated` omitted. Kimi Code keys `sessions/wd_<slug>_<sha256 prefix>/` by the path and refuses a resume from another directory, but its workspace registry was not traced and no relocation has run against a real CLI, so a move leaves those sessions behind. See [Kimi Code](kimi-code.md#what-needs-a-live-probe). |
| Grok Build | `~/.grok/sessions/<encodeURIComponent(cwd)>/` session dirs (1.x), `~/.grok/agent-host/projects/<slug>/` folders (2.x, Cursor's slug), and `[folders.'<path>']` headers in `~/.grok/trusted_folders.toml`. | Encoded-dir rename mirrors Droid's slug rename; the 2.x slug folder is merged, never overwritten, since two folders can share one slug; the trust rewrite mirrors Codex's header rewrite (backup + atomic write). |
| Antigravity | `trustedWorkspaces` entries in `~/.gemini/antigravity-cli/settings.json` and the workspace key in `~/.gemini/antigravity-cli/cache/last_conversations.json`. | Conversation data (`conversations/<uuid>.db`, `brain/<uuid>/`) is keyed by conversation id, not path, and Kangentic resumes by explicit `--conversation <id>` (cross-directory), so only trust and the user's own `agy -c` continuity need migrating. |
| Goose | None. | Resume rides on the caller-supplied `--name` (cwd-independent), so no path-keyed state needs migrating; `on_project_relocated` omitted. |
