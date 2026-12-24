//! Loads a part of the app once, the first time something needs it.

use std::cell::RefCell;
use std::rc::Rc;

use futures_util::FutureExt;
use futures_util::future::{LocalBoxFuture, Shared};

use crate::page::Spawn;

/// A load that several can wait for. Each gets the same answer.
pub type SharedLoad<Loaded, Error> = Shared<LocalBoxFuture<'static, Result<Loaded, Error>>>;

/// One part of the app. A screen that draws it (`useLoadedChunk`) shows [`peek`](Self::peek) if that has it,
/// and waits for [`load`](Self::load) if not. A load that failed stays failed until the window reloads.
pub struct ChunkLoader<Loaded, Error> {
    import_chunk: Box<dyn Fn() -> LocalBoxFuture<'static, Result<Loaded, Error>>>,
    spawn: Rc<dyn Spawn>,
    loaded: Rc<RefCell<Option<Loaded>>>,
    pending: RefCell<Option<SharedLoad<Loaded, Error>>>,
}

impl<Loaded: Clone + 'static, Error: Clone + 'static> ChunkLoader<Loaded, Error> {
    pub fn new(
        import_chunk: impl Fn() -> LocalBoxFuture<'static, Result<Loaded, Error>> + 'static,
        spawn: Rc<dyn Spawn>,
    ) -> Self {
        Self {
            import_chunk: Box::new(import_chunk),
            spawn,
            loaded: Rc::default(),
            pending: RefCell::default(),
        }
    }

    /// Starts the load if it has not started. It goes on even when nobody waits for the answer.
    pub fn load(&self) -> SharedLoad<Loaded, Error> {
        if let Some(pending) = self.pending.borrow().as_ref() {
            return pending.clone();
        }
        let import = (self.import_chunk)();
        let loaded = Rc::clone(&self.loaded);
        let load = async move {
            let result = import.await;
            if let Ok(value) = &result {
                *loaded.borrow_mut() = Some(value.clone());
            }
            result
        }
        .boxed_local()
        .shared();
        *self.pending.borrow_mut() = Some(load.clone());
        self.spawn.spawn(load.clone().map(drop).boxed_local());
        load
    }

    /// Starts the load ahead of time. An error shows where the part is drawn, not here.
    pub fn start(&self) {
        drop(self.load());
    }

    /// What was loaded, if it is there.
    #[must_use]
    pub fn peek(&self) -> Option<Loaded> {
        self.loaded.borrow().clone()
    }
}
