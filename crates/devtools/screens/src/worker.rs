//! What a development build adds to the search worker (`dev-index-methods.ts`): the seeds of the test harness
//! write the index through it, because the worker is the one that owns it.
//!
//! The requests are what goes over the wire. [`DevIndexMethods`] is the worker's side of them.

mod messages;
mod methods;

pub use messages::{
    BuildGraphNow, BuiltGraph, MirrorDocument, MirrorIndex, PurgeCorpora, RecordTurns,
    SeedDocument, SeedStatus, SessionTurns, SyncWork, TurnUsageInput, WriteDocuments,
    WrittenChunks,
};
pub use methods::{
    DevIndexError, DevIndexMethods, DevIndexParts, GraphPass, TurnLedger, TurnUsageOwner,
};
