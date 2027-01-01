//! The made-up computer the Claude recordings were made on, at the start of 2026.

use std::sync::{Arc, Mutex};

use jiff::tz::TimeZone;
use kangentic_agent_claude::Machine;
use kangentic_agent_claude::claude::transcript::transcript_locator::ClaudeTranscriptLocator;
use kangentic_agent_common::Platform;
use kangentic_agent_common::clock::Clock;
use kangentic_agent_common::shared::child_env::Environment;

use crate::claude_bench::listen;
use crate::fake_disk::{FakeDisk, RECORDED_AT_MS};

/// A clock that stands until a test moves it.
#[derive(Debug)]
pub struct FakeClock(Mutex<i64>);

impl FakeClock {
    pub fn set(&self, now_ms: i64) {
        *self.0.lock().unwrap() = now_ms;
    }
}

impl Clock for FakeClock {
    fn now_ms(&self) -> i64 {
        *self.0.lock().unwrap()
    }
}

pub struct Computer {
    pub disk: Arc<FakeDisk>,
    pub clock: Arc<FakeClock>,
    pub machine: Machine,
    pub locator: ClaudeTranscriptLocator,
}

impl Computer {
    pub fn new(disk: FakeDisk, platform: Platform, environment: Environment) -> Self {
        Self::over(Arc::new(disk), platform, environment)
    }

    pub fn over(disk: Arc<FakeDisk>, platform: Platform, environment: Environment) -> Self {
        listen();
        let clock = Arc::new(FakeClock(Mutex::new(RECORDED_AT_MS)));
        let (home, temp) = if platform.is_windows() {
            (r"C:\Users\dev", r"C:\Temp")
        } else {
            ("/home/dev", "/tmp")
        };
        let machine = Machine {
            disk: Arc::clone(&disk) as _,
            clock: Arc::clone(&clock) as _,
            platform,
            zone: TimeZone::UTC,
            home: home.to_owned(),
            temp_directory: temp.to_owned(),
            environment: Arc::new(move || environment.clone()),
        };
        let locator = ClaudeTranscriptLocator::new(machine.clone());
        Self {
            disk,
            clock,
            machine,
            locator,
        }
    }

    pub fn linux(disk: FakeDisk) -> Self {
        Self::new(disk, Platform::Linux, Environment::default())
    }
}
