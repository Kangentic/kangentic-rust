//! The budget hears of every write. It is told by a watcher of the whole process, so this test has a file of
//! its own.
#![expect(
    clippy::unwrap_used,
    reason = "a helper of a test fails it by panicking"
)]

mod common;

use std::sync::{Arc, Mutex};

use common::{Shared, Timeline};
use kangentic_database::set_write_hold_observer;
use kangentic_retrieval_index::store::RetrievalStore;
use kangentic_retrieval_index::write_budget::{await_write_turn, install_write_budget};

#[tokio::test]
async fn a_write_is_counted_and_told_once() {
    let heard: Arc<Mutex<Vec<f64>>> = Arc::default();
    let log = Arc::clone(&heard);
    install_write_budget(Some(Arc::new(move |held_ms| {
        log.lock().unwrap().push(held_ms)
    })));
    let database = Shared::project();
    heard.lock().unwrap().clear();
    database.on(|connection| {
        RetrievalStore::new(connection)
            .delete_document("conversation", "none")
            .unwrap();
    });
    set_write_hold_observer(None);
    let heard = heard.lock().unwrap().clone();
    assert_eq!(heard.len(), 1);
    assert!(heard[0] >= 0.0);

    // The budget was charged on the computer's clock, so one that stands at 0 has to wait.
    let clock = Timeline::default();
    let waiting = await_write_turn(&database, &clock);
    tokio::pin!(waiting);
    let first_look = tokio::time::timeout(std::time::Duration::from_millis(20), &mut waiting).await;
    assert!(first_look.is_err());
}
