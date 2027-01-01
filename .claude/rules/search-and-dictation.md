---
paths:
  - "crates/main/core/src/dictation*"
  - "crates/main/core/src/retrieval*"
  - "crates/main/core/src/retrieval/**"
  - "crates/main/retrieval/**"
  - "crates/main/transcription/**"
---
# Rule: search and dictation stay in their workers

Search reads and writes a large index, the search by meaning runs a model, and dictation runs a speech library written in C++. Each has a
process of its own, so that a slow query holds no message up and a fault in a library does not end the core with every agent. A crate that the core
can reach anyway makes it easy to call the work directly, and it even works in a test.

## The rule

- **Only the search worker opens the index** (`crates/main/retrieval/worker`). The core takes from `kangentic-retrieval-index` the client and the types. It never
  runs a query on the index, the archive of conversations or the usage ledger, and never calls `load_vec_extension`. The core runs most of its work on one
  thread, so one long query there stops the whole app.
- **One engine embeds:** `CentralEmbedEngine`, made in `crates/main/core/src/retrieval/search.rs`. Whoever adds something to the index marks it as changed. The engine
  decides when, how much, and on which processor. Embedding at the place of the change makes a click cost seconds of a graphics card.
- **Only the dictation worker loads the speech library** (`crates/main/transcription`). The core speaks with it through its messages. The calls into C are in
  `speech/sherpa.rs`, and `speech/ffi.rs` loads the library and checks its version.
- **That worker leaves with `process::exit`.** Threads of the library can still run then, and an ordinary return takes the library apart under them.
- **A worker gets its work as a message and answers with one.** A new job is a new message, never a function that the core calls from the worker's crate.
- **A project that is closed for deletion stops its jobs in the worker first.** Windows deletes no file that somebody holds open.

## Enforcement (self-maintaining)

- **Test:** `crates/main/retrieval/index/tests/worker_users.rs` holds who writes the index back to disk while the worker runs and when it is gone.
- **Test:** `crates/main/retrieval/embedder/tests/embed_engine.rs` and `crates/main/transcription/tests/worker.rs` hold the engine's pace and the life of the dictation worker.
- **Gap:** nothing fails when the core queries the index or makes an embedding client or a speech engine of its own. `/code-review` looks at each new use of these three crates in `crates/main/core`.

## Scope

The three workers and what the core does with them. How they start and end is in `docs/architecture/system-overview.md`. The original's rules have the history:
`retrieval-out-of-process.md`, `central-embedding-engine.md` and `dictation-out-of-process.md`.
