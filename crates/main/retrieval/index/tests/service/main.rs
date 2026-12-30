//! The retrieval service: when it has the worker read, who writes the summaries, and what Settings shows. The
//! cases are those of the original's `retrieval-service-*.test.ts`, `retrieval-summary-recording.test.ts` and
//! `error-reporting-retrieval-service-behavior.test.ts`.

mod edges;
mod fakes;
#[path = "../common/folders.rs"]
pub(crate) mod folders;
mod status;
mod summaries;
mod sweeps;
