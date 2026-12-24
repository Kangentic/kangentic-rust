//! Compares the crate with what the original returned: `fixtures/record.ts`.

#![expect(clippy::unwrap_used, reason = "helpers of the tests below")]

mod accounts;
mod background;
mod conversation;
mod diff_panel;
mod droid;
mod fake_disk;
mod hooks;
mod json_lock;
mod outside;
mod parsers;
mod places;
mod publishing;
mod subagents;
mod warp;

use std::sync::{Arc, Mutex};

use jiff::tz::TimeZone;
use kangentic_agent_claude::Machine;
use kangentic_agent_common::Platform;
use kangentic_agent_common::clock::Clock;
use kangentic_agent_common::shared::child_env::Environment;
use kangentic_port_fixtures::Case;
use serde::{Deserialize, Serialize};

use fake_disk::{FakeDisk, RECORDED_AT_MS};

/// Runs `check` on every recorded case.
fn each_case(fixture: &str, check: impl Fn(&Case)) {
    kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), fixture)
        .iter()
        .for_each(check);
}

/// A recording of values that take no argument.
fn assert_constant(fixture: &str, actual: &impl Serialize) {
    each_case(fixture, |case| case.assert_returns(actual));
}

/// A clock that stands until a test moves it.
#[derive(Debug)]
struct FakeClock(Mutex<i64>);

impl FakeClock {
    fn advance(&self, milliseconds: i64) {
        *self.0.lock().unwrap() += milliseconds;
    }
}

impl Clock for FakeClock {
    fn now_ms(&self) -> i64 {
        *self.0.lock().unwrap()
    }
}

/// The made-up computer of the recordings, at the start of 2026.
struct Computer {
    disk: Arc<FakeDisk>,
    clock: Arc<FakeClock>,
    machine: Machine,
}

impl Computer {
    fn with(disk: FakeDisk, platform: Platform) -> Self {
        Self::with_environment(disk, platform, Environment::default())
    }

    fn with_environment(disk: FakeDisk, platform: Platform, environment: Environment) -> Self {
        let disk = Arc::new(disk);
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
        Self { disk, clock, machine }
    }

    /// The files the original found.
    fn of(case: &Case) -> Self {
        Self::with(FakeDisk::of(case), Platform::Linux)
    }
}

/// `Step` of `fixtures/record/disk.ts`: one change of the disk.
#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum Step {
    Write(String, String, String, i64),
    Remove([String; 2]),
}

impl Step {
    fn apply(&self, disk: &FakeDisk) {
        match self {
            Self::Remove([_, path]) => disk.remove(path),
            Self::Write(kind, path, text, seconds) => {
                let before = if kind == "append" {
                    disk.files().remove(path).unwrap_or_default()
                } else {
                    String::new()
                };
                let changed_at_ms = RECORDED_AT_MS + seconds * 1000;
                disk.put_at(path, before + text, changed_at_ms, 1);
            }
        }
    }
}
