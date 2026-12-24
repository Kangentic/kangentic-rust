//! What the app and the agents ask of a workflow: `workflow-service.ts`.

mod read;

#[expect(unused_imports, reason = "the view service comes next")]
pub(crate) use read::StallReader;
