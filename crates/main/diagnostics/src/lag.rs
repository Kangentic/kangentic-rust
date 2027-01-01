//! How long the app kept somebody waiting.

pub(super) mod delay_histogram;
pub mod event_loop_lag;
pub mod round_trip_probe;
pub mod span_layer;
pub mod sqlite_busy;
