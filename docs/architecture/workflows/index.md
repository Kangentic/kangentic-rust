# Workflows

## The core

* [Workflow engine](workflow-engine.md) - How the workflow engine runs linked tasks: the pure planning part and the engine around it, wake-ups coalesced to 150 ms with no polling, the boot probe that opens only projects a workflow touches, starts as a task move with origin workflow, step checks, Waits and the recovery of a step that did not finish, the memory gate its nudges wait in, the hung-turn check, the move lock, and project-delete cleanup.
* [Workflow agent](workflow-agent.md) - The transient session that plans a workflow: which agents qualify (per-session MCP, resumable ids), its read-only MCP scope, why there is no fallback to the project agent, start-over from the saved plan, how its first message, model and effort are read on every start, and the {{columns}} Wait clause and the prompt's Wait rule.

## The page

* [Workflows page](workflow-view.md) - How the Workflows page is built: the app rail page and its list of every project's workflows, the open workflow's canvas, inspector and agent pane, the page's own task-window layer, the workflow store and page store, and how the core's move lock is asked on the board so a refused card never slides.
