//! `map_in_batches`, with the cases of the original's test.

use std::cell::{Cell, RefCell};
use std::convert::Infallible;
use std::time::Duration;

use kangentic_artifact_store::files::map_in_batches;
use tokio::time::sleep;

#[tokio::test(start_paused = true)]
async fn keeps_the_items_order_whatever_order_the_work_finishes_in() {
    let doubled = map_in_batches([30, 10, 20], 3, async |wait| {
        sleep(Duration::from_millis(wait)).await;
        Ok::<_, Infallible>(wait * 2)
    });
    assert_eq!(doubled.await.unwrap(), [60, 20, 40]);
}

#[tokio::test(start_paused = true)]
async fn never_runs_more_than_the_limit_at_once_and_does_reach_it() {
    let (running, most) = (Cell::new(0), Cell::new(0));
    let work = map_in_batches(0..10, 3, async |_| {
        running.set(running.get() + 1);
        most.set(most.get().max(running.get()));
        sleep(Duration::from_millis(5)).await;
        running.set(running.get() - 1);
        Ok::<_, Infallible>(())
    });
    work.await.unwrap();
    assert_eq!(most.get(), 3);
}

#[tokio::test(start_paused = true)]
async fn starts_none_after_a_failure_and_waits_for_the_work_that_runs() {
    let events = RefCell::new(Vec::new());
    let work = map_in_batches(0..6, 2, async |item: u64| {
        events.borrow_mut().push(format!("start {item}"));
        sleep(Duration::from_millis(if item == 0 { 5 } else { 20 })).await;
        events.borrow_mut().push(format!("end {item}"));
        Err::<(), _>(format!("failed {item}"))
    });
    assert_eq!(work.await.unwrap_err(), "failed 0");
    assert_eq!(*events.borrow(), ["start 0", "start 1", "end 0", "end 1"]);
}

#[tokio::test]
async fn an_empty_list_has_no_answers() {
    let none = map_in_batches(Vec::<u8>::new(), 4, async |item| Ok::<_, Infallible>(item));
    assert_eq!(none.await.unwrap(), Vec::<u8>::new());
}
