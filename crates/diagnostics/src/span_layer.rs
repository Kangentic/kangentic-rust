//! Times the app's trace spans as [`LagMonitor::time_sync_work`] times work.
//!
//! A crate below this one cannot call the monitor, so it writes
//! `tracing::trace_span!("db:transaction").in_scope(|| ...)`, and the name of the span is the label. Only
//! spans of the app's own crates at the trace level count.

use std::sync::Arc;

use tracing::span::{Attributes, Id};
use tracing::{Level, Metadata, Subscriber};
use tracing_subscriber::Layer;
use tracing_subscriber::layer::Context;
use tracing_subscriber::registry::LookupSpan;

use crate::event_loop_lag::{LagMonitor, RunningSpan};

/// How the crates of the app are named in the target of a span.
pub(crate) const APP_TARGET_PREFIX: &str = "kangentic_";

/// The layer. Add it to the subscriber of every process that times work.
pub struct SpanTimingLayer {
    monitor: Arc<LagMonitor>,
}

impl SpanTimingLayer {
    #[must_use]
    pub const fn new(monitor: Arc<LagMonitor>) -> Self {
        Self { monitor }
    }
}

struct Running(RunningSpan);

fn is_timed(metadata: &Metadata<'_>) -> bool {
    *metadata.level() == Level::TRACE && metadata.target().starts_with(APP_TARGET_PREFIX)
}

impl<S: Subscriber + for<'span> LookupSpan<'span>> Layer<S> for SpanTimingLayer {
    fn on_new_span(&self, attributes: &Attributes<'_>, id: &Id, context: Context<'_, S>) {
        if is_timed(attributes.metadata())
            && let Some(span) = context.span(id)
        {
            span.extensions_mut().insert(Running(RunningSpan::default()));
        }
    }

    fn on_enter(&self, id: &Id, context: Context<'_, S>) {
        let Some(span) = context.span(id) else { return };
        if is_timed(span.metadata()) {
            let running = self.monitor.begin(span.name());
            span.extensions_mut().replace(Running(running));
        }
    }

    fn on_exit(&self, id: &Id, context: Context<'_, S>) {
        let Some(span) = context.span(id) else { return };
        let running = span.extensions_mut().remove::<Running>();
        if let Some(Running(running)) = running {
            self.monitor.end(span.name(), running);
        }
    }
}
