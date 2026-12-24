//! `src/shared/retrieval/task-summaries.ts`.

/// How many finished tasks one call to the agent summarizes.
pub const SUMMARY_BATCH_SIZE: usize = 10;

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::load;

    #[test]
    fn asks_for_as_many() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "summary-batch-size") {
            case.assert_returns(&SUMMARY_BATCH_SIZE);
        }
    }
}
