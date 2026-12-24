//! A terminal that only notes what is done to it.

use std::rc::Rc;

use crate::pty_handle::{PtyHandle, PtyId, PtyKillError};

pub struct FakePty {
    number: u64,
    on_kill: Box<dyn Fn() -> Result<(), PtyKillError>>,
}

impl FakePty {
    /// Calls `on_kill` when it is ended.
    pub fn ending(number: u64, on_kill: impl Fn() + 'static) -> Rc<Self> {
        Rc::new(Self {
            number,
            on_kill: Box::new(move || {
                on_kill();
                Ok(())
            }),
        })
    }

    /// Answers with this error when it is ended.
    pub fn failing(error: Option<PtyKillError>) -> Rc<Self> {
        Rc::new(Self {
            number: 1,
            on_kill: Box::new(move || error.clone().map_or(Ok(()), Err)),
        })
    }
}

impl PtyHandle for FakePty {
    fn pty_id(&self) -> PtyId {
        PtyId(self.number)
    }

    fn pid(&self) -> Option<u32> {
        None
    }

    fn columns(&self) -> u32 {
        80
    }

    fn rows(&self) -> u32 {
        24
    }

    fn write(&self, _data: &str) {}

    fn resize(&self, _columns: u32, _rows: u32) {}

    fn kill(&self) -> Result<(), PtyKillError> {
        (self.on_kill)()
    }

    fn seal_user_input(&self) {}
}
