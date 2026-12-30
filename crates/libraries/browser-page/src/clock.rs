//! A clock of the page's own, which a test stops and moves. The page's date, its timers and its frames all follow it.
use std::time::Instant;

use serde_json::Value;

use crate::page::COMMAND;
use crate::{Error, Page, Result};

/// The clock that runs in the page. It is Playwright's, because which timer rings when is what a test asks for.
const CLOCK: &str = include_str!("clock.js");

/// The date of the page without its clock, at the moment it got one.
#[derive(Clone, Copy)]
pub(crate) struct Installed {
    now: i64,
    at: Instant,
}

/// The clock of a page. All times are in milliseconds, and a date counts from 1970.
///
/// What was done to it is told to each page that is loaded later, so that it goes on from there. A frame that is loaded later begins there
/// too. But a step reaches only the page itself and no frame that is already there, where in Playwright it reaches them all.
pub struct Clock<'page> {
    page: &'page Page,
}

impl Page {
    pub fn clock(&self) -> Clock<'_> {
        Clock { page: self }
    }
}

impl Clock<'_> {
    /// Gives the page this clock. It begins at `time` and goes on as time does. `now` is the date that the page has without it, which
    /// is another one than the computer's where a script has moved it.
    pub fn install(&self, time: i64, now: i64) -> Result<()> {
        let mut installed = self.page.installed_clock();
        if installed.is_none() {
            let script = format!(
                "(() => {{
                  const module = {{}};
                  {CLOCK}
                  globalThis.__pwClock ??= module.exports.inject()(globalThis, 'chromium');
                }})();"
            );
            self.page.add_init_script(&script)?;
            self.run(&script)?;
            *installed = Some(Installed {
                now,
                at: Instant::now(),
            });
        }
        drop(installed);
        self.tell("install", Some(time))
    }

    /// Goes on to this date, and stands still there. Each timer until then rings once at most.
    pub fn pause_at(&self, time: i64) -> Result<()> {
        self.tell("pauseAt", Some(time))
    }

    /// Lets it go on as time does.
    pub fn resume(&self) -> Result<()> {
        self.tell("resume", None)
    }

    /// Jumps ahead, as after a computer slept. Each timer until then rings once at most.
    pub fn fast_forward(&self, ticks: i64) -> Result<()> {
        self.tell("fastForward", Some(ticks))
    }

    /// Goes ahead, and rings each timer as often as it is due. All of that has to be done in 30 seconds of the computer's time.
    pub fn run_for(&self, ticks: i64) -> Result<()> {
        self.tell("runFor", Some(ticks))
    }

    fn tell(&self, does: &str, given: Option<i64>) -> Result<()> {
        let Some(installed) = *self.page.installed_clock() else {
            let reason = "the page has no clock of its own, so install one first";
            return Err(Error::Refused(reason.to_owned()));
        };
        let since = i64::try_from(installed.at.elapsed().as_millis()).unwrap_or_default();
        let now = installed.now + since;
        let given = given.map(|given| given.to_string()).unwrap_or_default();
        let clock = "globalThis.__pwClock.controller";
        self.page
            .add_init_script(&format!("{clock}.log('{does}', {now}, {given});"))?;
        self.run(&format!("await {clock}.{does}({given});"))
    }

    fn run(&self, script: &str) -> Result<()> {
        let function = format!("async () => {{ {script} }}");
        self.page
            .evaluate(&function, &Value::Null, COMMAND)
            .map(drop)
    }
}
