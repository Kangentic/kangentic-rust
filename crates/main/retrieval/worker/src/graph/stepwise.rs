//! Work in steps, so that other requests get their turn in between (`stepwise.ts`).

use kangentic_retrieval_index::store::write_budget::WorkClock;

/// Work that is done one step at a time.
pub trait Stepwise {
    type Answer;

    /// Does the next step. The answer comes from the step after the last one.
    fn step(&mut self) -> Option<Self::Answer>;
}

/// Does all of it at once.
pub fn run_to_completion<Steps: Stepwise>(mut steps: Steps) -> Steps::Answer {
    loop {
        if let Some(answer) = steps.step() {
            return answer;
        }
    }
}

/// Works for `slice_ms` at a time and pauses in between. `pause` gets how long the slice took.
///
/// None once `aborted` says so, which is asked before each slice.
pub async fn run_in_slices<Steps: Stepwise>(
    mut steps: Steps,
    slice_ms: f64,
    clock: &dyn WorkClock,
    pause: impl AsyncFn(f64),
    aborted: impl Fn() -> bool,
) -> Option<Steps::Answer> {
    loop {
        if aborted() {
            return None;
        }
        let started_at = clock.now();
        let mut answer = steps.step();
        while answer.is_none() && clock.now() - started_at < slice_ms {
            answer = steps.step();
        }
        if answer.is_some() {
            return answer;
        }
        pause(clock.now() - started_at).await;
    }
}
