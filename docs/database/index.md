# Database

## Storage

* [Storage model](storage-model.md) - The two-database split, where index.db and each project database live (KANGENTIC_DATA_DIR override), the connection settings and checkpoint policy, the dialog and soft reads when index.db cannot be read, the global tables, the connection methods and the seven default swimlanes.

## Schema

* [Board tables](board-tables.md) - Columns, defaults, indexes and write rules for the board tables, covering boards, swimlanes, tasks (worktree, PR, override pins, workflow route), column_automations, automation_runs, background_calls, workflows, task_links, task_issue_links, task_moves, backlog, attachments, project_meta and remote_item_cache.
* [Session tables](session-tables.md) - Schema and invariants for sessions (status, suspended_by, PTY grid, tool_breakdown), usage_history per-leg cost deltas, transcript chunks, handoffs, session_messages_sent, session_typed_messages, design_guide_deliveries, design_agent_usage, the conversation_turn_usage and turn_spawn_links token ledger, session_activity_intervals, and command_terminal_history.
* [Knowledge Graph tables](knowledge-graph-tables.md) - Schema of the per-project retrieval store behind the Knowledge Graph, covering memory_chunks and its corpora and indexes, the FTS5 table and triggers, sqlite-vec tables, memory_index_state, the transcript archive, memory_task_summaries, memory_meta keys and memory_doc_sums.

## Change and access

* [Migrations](migrations.md) - What happens when the app opens a database, covering what it compares and refuses, the indexes, triggers and rows it repairs on each open, the rows of a new database, the schema_meta flags and how a table is changed later.
* [Repositories](repositories.md) - The repositories and their main methods, including Project, Task (move_to, record_worktree, archive, workflow membership), Swimlane, Automation and AutomationRun, Session, UsageHistory (per-leg delta SQL), Handoff, Transcript, attachments, backlog and DevPort (fails soft).
