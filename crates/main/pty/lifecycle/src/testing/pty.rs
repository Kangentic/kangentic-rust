//! A terminal that only notes what is done to it.

use std::rc::Rc;

use serde_json::json;

use super::log::StoryLog;
use crate::pty_handle::{PtyExitedError, PtyHandle, PtyId, PtyKillError};

pub struct FakePty {
    number: u64,
    log: Option<StoryLog>,
    on_kill: Box<dyn Fn() -> Result<(), PtyKillError>>,
    has_exited: bool,
}

impl FakePty {
    /// Calls `on_kill` when it is ended.
    pub fn ending(number: u64, on_kill: impl Fn() + 'static) -> Rc<Self> {
        Rc::new(Self {
            number,
            log: None,
            on_kill: Box::new(move || {
                on_kill();
                Ok(())
            }),
            has_exited: false,
        })
    }

    /// Logs every call.
    pub fn logged(number: u64, log: &StoryLog) -> Rc<Self> {
        Rc::new(Self {
            number,
            log: Some(log.clone()),
            on_kill: Box::new(|| Ok(())),
            has_exited: false,
        })
    }

    /// Logs every call, and has ended, so it takes no new size.
    pub fn exited(number: u64, log: &StoryLog) -> Rc<Self> {
        Rc::new(Self {
            number,
            log: Some(log.clone()),
            on_kill: Box::new(|| Ok(())),
            has_exited: true,
        })
    }

    fn note(&self, call: &str, values: &[serde_json::Value]) {
        if let Some(log) = &self.log {
            let mut entry = vec![json!(format!("pty.{call}")), json!(self.number)];
            entry.extend_from_slice(values);
            log.push(entry);
        }
    }

    /// Answers with this error when it is ended.
    pub fn failing(error: Option<PtyKillError>) -> Rc<Self> {
        Rc::new(Self {
            number: 1,
            log: None,
            on_kill: Box::new(move || error.clone().map_or(Ok(()), Err)),
            has_exited: false,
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

    fn write(&self, data: &str) {
        self.note("write", &[json!(data)]);
    }

    fn resize(&self, columns: u32, rows: u32) -> Result<(), PtyExitedError> {
        self.note("resize", &[json!(columns), json!(rows)]);
        if self.has_exited {
            Err(PtyExitedError)
        } else {
            Ok(())
        }
    }

    fn kill(&self) -> Result<(), PtyKillError> {
        self.note("kill", &[]);
        (self.on_kill)()
    }

    fn seal_user_input(&self) {
        self.note("sealUserInput", &[]);
    }
}
