//! `map-with-concurrency.ts`

use futures_util::StreamExt;
use futures_util::stream;

/// `mapWithConcurrency(items, concurrency, mapper)`: at most `concurrency` calls at a time, started in order,
/// with the answers in the order of the items.
///
/// A mapper that can fail returns a `Result`. The original goes on with the other items after one fails, and
/// so does this.
pub async fn map_with_concurrency<Item, Output, Call>(
    items: impl IntoIterator<Item = Item>,
    concurrency: usize,
    mut mapper: impl FnMut(Item, usize) -> Call,
) -> Vec<Output>
where
    Call: Future<Output = Output>,
{
    let calls = items.into_iter().enumerate().map(|(index, item)| {
        let call = mapper(item, index);
        async move { (index, call.await) }
    });
    let mut answers: Vec<(usize, Output)> = stream::iter(calls)
        .buffer_unordered(concurrency.max(1))
        .collect()
        .await;
    answers.sort_by_key(|(index, _)| *index);
    answers.into_iter().map(|(_, answer)| answer).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use std::time::Duration;

    #[tokio::test(start_paused = true)]
    async fn starts_ends_and_answers_in_the_order_of_the_original() {
        for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "map-with-concurrency") {
            let delays: Vec<u64> = case.argument(0);
            let concurrency: usize = case.argument(1);
            let events = Mutex::new(Vec::new());
            let answers = map_with_concurrency(delays, concurrency, |delay, index| {
                let events = &events;
                async move {
                    crate::lock(events).push(format!("start {index}"));
                    tokio::time::sleep(Duration::from_millis(delay)).await;
                    crate::lock(events).push(format!("end {index}"));
                    index * 10
                }
            })
            .await;
            let events = crate::lock(&events).clone();
            case.assert_returns(&(answers, events));
        }
    }
}
