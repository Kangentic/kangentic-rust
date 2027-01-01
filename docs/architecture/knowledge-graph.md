---
type: Reference
title: Knowledge Graph index and workers
description: When Knowledge Graph indexing, embedding and task-summary passes run and back off, what Rebuild resets, how the search and embedding workers fail and fall back to keyword search, how the Index card counts sources, the Intel Mac exclusion, and the local model and agent choices.
tags: [knowledge-graph, embeddings, retrieval, summaries]
sources:
  - resource: crates/main/retrieval/embedder/src/summary/scheduler.rs
  - resource: crates/main/retrieval/embedder/src/summary/pass.rs
  - resource: crates/main/retrieval/index/src/retrieval_service.rs
  - resource: crates/main/retrieval/index/src/retrieval_service/summaries.rs
    title: request_every_project, reconcile_embed_worker
  - resource: crates/main/retrieval/embedder/src/embedder/client.rs
  - resource: crates/main/retrieval/embedder/src/embedder/worker.rs
  - resource: crates/main/agent/common/src/utility_process/restart_policy.rs
    title: latch_on_load_failure
  - resource: crates/main/retrieval/index/src/store/index_counts.rs
  - resource: crates/main/retrieval/worker/src/worker/index_status.rs
  - resource: crates/shared/content/src/retrieval/index_summary.rs
    title: sum_index_counts, is_indexed_project
  - resource: crates/shared/content/src/retrieval/embedding_models.rs
    title: EMBEDDING_MODELS
  - resource: crates/main/retrieval/index/src/worker/graph_facade.rs
---
# Knowledge Graph index and workers

The Knowledge Graph tab (id `knowledgeGraph`, the Brain icon) hosts conversation search + recall - a local index over agent conversation transcripts, tasks and commits powering the Quick Find "Conversations" group (keyword matches, for you), the Knowledge Graph, and the `kangentic_search` MCP tool (for agents). It was the Memory tab until every card on it turned out to serve the Knowledge Graph.

It is two cards, in setup order. The **Knowledge Graph** card holds the one switch that turns the feature on (`knowledgeGraph.enabled`), then the local model's rows (Search quality, the "Local model" status row, a License line, Model acceleration), then the agent's (Agent, Model and Effort). The local model finds work by meaning and draws the map; the agent answers questions and writes the task summaries. The card replaced two, Semantic search and the Knowledge Graph agent, whose separate switches read as the same feature. It always shows: while indexing is off it is dimmed with the tag "Needs indexing" and its switch reads off, but the switch still works, and turning it on turns indexing on in the same write, so the card is never a dead end above the switch it needs. While its switch is off its rows are hidden and its description stays. The status row is labelled "Local model", never "Model", because the agent's Model row sits below it.

The **Index** card (`knowledgeGraph.indexingEnabled`) lists each source on one line of a `CardSourceList` (`settings_card.rs`), and ends in one Rebuild: Conversations, Tasks and Commits on locked switches, always indexed while the index is on, then Task summaries and Source code with real switches, both on by default. A line shows its count with a check once caught up, the share done and the time left over a progress track while it runs (no verb: the line's name says what runs), what switching it on would cover while off, muted, and a tag in place of the value while a prerequisite is missing. Both wait for the Knowledge Graph ("Needs the Knowledge Graph"), then an agent ("Needs a supported agent" while no installed agent can answer, "Needs an agent" while none is chosen); Task summaries also wait for a model ("Needs a model"). A waiting line's switch stays usable, so a source can be turned off before the agent that would start it is chosen. It is a System tab, so the figures are every indexed project's, not the open one's: each project with a conversation in the index (`is_indexed_project` in `crates/shared/content/src/retrieval/index_summary.rs`, the same set the Knowledge Graph's All projects button selects), read in one `status.indexAll` call to the search worker and summed in the core. Each project is counted by the same read as the Knowledge Graph's snapshot (`read_index_counts` in `crates/main/retrieval/index/src/store/index_counts.rs`): a passage counts as embedded only with the selected model's vector, the corpus totals are kept for 30 to 60 seconds per project (the share fixed per project, so they do not all fall due on one poll), and the passages still waiting and the summaries' counts are read on every poll. A project with no vector table yet, one not drained since semantic search was switched on, is counted from its totals instead, so its passages read as waiting rather than embedded. Measured in 0.74.0 on 19 real projects, a poll cost 8.5 ms, and 173 ms with every database opened cold after a worker restart. A poll reads for at most 2 seconds, stalest projects first, and counts any project it did not reach as it last read, so a busy worker's waits between projects can never run the call past its 15-second limit. A poll that finds passages waiting in a project nobody has open marks it for the embedding drain, as the map's snapshot read does, so a running line always moves; source code counts only while it is switched on, since a project's code index is cleared on its next open while it is off. The Source code line's branch-size estimate is the open project's alone, read from git at most once a minute and only while no project holds code. Session changes are indexed but not listed: nothing searches them, they only feed the task summaries. The Knowledge Graph's Index panel shows the same lines with no switches (a read-only `CardSourceList`, built in `crates/renderer/components/knowledge-graph/page/src/panel/index_panel_lines.rs`), both sum the one per-project record with `sum_index_counts` (the panel through `sum_index`, which adds the size on disk) and read their line's facts and tags through the same functions (`crates/shared/content/src/retrieval/index_summary.rs`, `source_requirements` in `crates/renderer/components/settings/tabs/src/knowledge_graph_tab/index_sources.rs`), so on All projects the two read the same figures. Both read the Knowledge Graph as on only while its setting is on and the vectors are there (`use_index_source_lines.rs`): the vectors that still draw a map outlive switching it off, and nothing embeds then. The panel carries no rate, so a running line there shows its share without a time left.

On Intel Macs the Knowledge Graph card has no switch. It carries the tag "Unavailable" and one line, "The local model does not run on Intel Macs.", and the Knowledge Graph page shows the same card in place of a map. The local model runs on the onnxruntime files of the onnxruntime-node package, which has none for a Mac with Intel from 1.30.0, so an embedding worker there would exit on every start. `crates/shared/content/src/retrieval/embedding_runtime.rs` lists the computers it does not run on. On one of them the core treats `knowledgeGraph.enabled` as off whatever the config says, so it never starts the worker, downloads the model, writes task summaries or indexes source code. The page reads the same list. The Index card, Quick Find and `kangentic_search` load no model, so they work there by keyword. The Index card's Task summaries and Source code lines, both found by meaning, carry the tag "Unavailable" there in place of "Needs the Knowledge Graph" (`source_requirements`).

The local model's status is a `CardStatusRow`: the state on the label's line, its value at the switch's edge, a track while it runs, a check beside a ready value, and a warning or failure state tinted with its icon right before the label while the value stays neutral. Dictation lists its two models in a read-only `CardSourceList` instead, one line per slot, and both tabs name the running models' licenses in a `CardLinkRow` under them. The tab sits next to Dictation (both are on-device, keyless, model-backed AI features). Global-only (per-machine). Keyword search is on by default; the Knowledge Graph is opt-in.

The `knowledgeGraph.*` keys, with their types and defaults, are listed in
[App config keys](../settings/app-config.md#knowledgegraph).

Relevance filtering is automatic, with no user-facing threshold. These
sentence-embedding models are anisotropic: unrelated text does not score ~0, it
scores near a high, model-specific cosine baseline (0.52 for bge-small, 0.66 for Granite R2), so a raw
cosine threshold is neither portable across models nor legible to a user. Each
model instead declares an empirical `noise_floor`, and the search filter rescales
raw cosine against it into a model-independent relevance (`(cos - floor) / (1 -
floor)`); a single internal cutoff (`SEMANTIC_RELEVANCE_CUTOFF`, 0.15) then drops off-topic and gibberish hits on
every model while keeping genuine matches. Only the semantic layer is filtered;
lexical (keyword) hits always appear. Applied wherever semantic search runs:
the Knowledge Graph and `kangentic_search`.

Quick Find is keyword-only whatever `knowledgeGraph.enabled` says, and opening it
starts no embedding model; its last row hands the query to the Knowledge Graph,
which answers by meaning. The Index card's "Rebuild the index" reads every source again,
in every project: each project forgets what its sources were read from (never the chunks
or their vectors, so nothing indexed is lost and unchanged text keeps its vector), and the
task summaries written with another agent or model are marked for rewriting. The open project
is read again at once, every other project on its next open, and the other projects' summaries
are rewritten on their next pass: a board change there, or the next launch's ask of every
project. Rebuild asks first only when it
will spend agent calls ("Rebuild everything?", naming how many summaries are rewritten and
about how many calls); otherwise it runs at once. A Search quality change re-embeds on its own.

A task-summary pass is asked for (`SummaryScheduler::request`, from
`crates/main/retrieval/index/src/retrieval_service/`) at these points:

- A minute into each launch, for every registered project whose folder exists, the open one first
  (`request_every_project`).
- When a refresh resolves a writer where the last one resolved none (summaries switched on, or an
  agent and model chosen), for every project again.
- After a project's open-time index sweep, for that project.
- After a board change settles (`schedule_task_record_sweep`), for that project, so a task that just
  reached Done gets its summary.
- On a Knowledge Graph setting change, for the open project (`reconcile_embed_worker`). When the
  agent, model or effort the summaries are written with changed, it also ends that project's
  failure back-off, since the new writer may be what fixes the failed call.
- On Rebuild, for the open project. Every other project's rewrite waits for one of the asks above.

A pass that finds nothing changed since the last one caught up costs one query.

The local model runs in the embedding worker, a process of its own (the app's program with the word
`embed-worker`), so a fault in onnxruntime ends the worker and not the app. When it crashes three times
inside five minutes, the restart policy stops starting it again and search falls back to keyword matches
until the window decays (a worker that could not load onnxruntime never decays, see below). The Knowledge
Graph card's note then names the reason (`workerError`: how the worker stopped plus the first error line of
its stderr, or `failed to start` for a process that did not start), and the same text is in
`<project>/.kangentic/logs/<date>.log` as a `[utility-process]` warning.

A worker that cannot load onnxruntime, or a DLL it links against that the machine lacks, writes
`ERR_DLOPEN_FAILED` to its stderr, the code Node gave this error in 0.74.0. That does not change while
the app runs, so the embedding client's policy (`latch_on_load_failure`) stops starting it after that one
crash and does not decay. The latch is kept per service for the run, so a client the engine builds again on
a model or acceleration change stays off too. The status then carries `workerLoadFailed: true` beside
`workerError`, and the note reads "The local model could not load on this computer - showing keyword matches
until Kangentic restarts." See also [Error reporting](../telemetry/error-reporting.md), and
[Windows](../platforms/windows.md#the-msvc-runtime-beside-onnxruntime) for the runtime DLLs onnxruntime needs
there.
