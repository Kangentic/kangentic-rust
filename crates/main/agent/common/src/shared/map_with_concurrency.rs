//! `map-with-concurrency.ts`

use std::sync::Mutex;

use futures_util::TryStreamExt;
use futures_util::stream::FuturesUnordered;

use crate::lock;

/// `mapWithConcurrency(items, concurrency, mapper)`: at most `concurrency` calls at a time, started in order,
/// with the answers in the order of the items.
///
/// The first call that fails ends the wait. Here that also ends the calls that still run, which the original
/// lets go on with nobody waiting for them.
///
/// # Errors
/// With the first error of the mapper.
pub async fn map_with_concurrency<Item, Output, Error, Call>(
    items: impl IntoIterator<Item = Item>,
    concurrency: usize,
    mapper: impl FnMut(Item, usize) -> Call,
) -> Result<Vec<Output>, Error>
where
    Call: Future<Output = Result<Output, Error>>,
{
    let items: Vec<Item> = items.into_iter().collect();
    let lane_count = concurrency.clamp(1, items.len().max(1));
    let waiting = Mutex::new((items.into_iter().enumerate(), mapper));
    // Each lane takes the next item as soon as its last one is done.
    let lane = async || {
        let mut answers = Vec::new();
        loop {
            let next = {
                let (items, mapper) = &mut *lock(&waiting);
                items
                    .next()
                    .map(|(index, item)| (index, mapper(item, index)))
            };
            let Some((index, call)) = next else {
                return Ok(answers);
            };
            answers.push((index, call.await?));
        }
    };
    let lanes: FuturesUnordered<_> = (0..lane_count).map(|_| lane()).collect();
    let mut answers: Vec<(usize, Output)> = lanes.try_concat().await?;
    answers.sort_by_key(|(index, _)| *index);
    Ok(answers.into_iter().map(|(_, answer)| answer).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[tokio::test(start_paused = true)]
    async fn starts_ends_and_answers_in_the_order_of_the_original() {
        for case in
            kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "map-with-concurrency")
        {
            let delays: Vec<u64> = case.argument(0);
            let concurrency: usize = case.argument(1);
            let failing: Vec<usize> = case.argument(2);
            let events = Mutex::new(Vec::new());
            let answers = map_with_concurrency(delays, concurrency, |delay, index| {
                let (events, fails) = (&events, failing.contains(&index));
                async move {
                    crate::lock(events).push(format!("start {index}"));
                    tokio::time::sleep(Duration::from_millis(delay)).await;
                    crate::lock(events).push(format!("end {index}"));
                    if fails {
                        Err(format!("no {index}"))
                    } else {
                        Ok(index * 10)
                    }
                }
            })
            .await;
            let events = crate::lock(&events).clone();
            match answers {
                Ok(answers) => case.assert_returns(&(answers, events)),
                Err(error) => case.assert_returns(&(error, events)),
            }
        }
    }
}
