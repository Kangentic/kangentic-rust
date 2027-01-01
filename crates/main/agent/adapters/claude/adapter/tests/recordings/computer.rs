//! The computer of the recordings, and how one is compared.

use std::sync::{Arc, Mutex};

use jiff::tz::TimeZone;
use kangentic_agent_adapters_shared::claude_droid_warp::Machine;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::cli_target::{
    CliPlace, CliTarget, WslCliPlace, place_from_stored,
};
use kangentic_agent_common::clock::Clock;
use kangentic_agent_common::shared::child_env::Environment;
use kangentic_agent_launch::conversation::{TranscriptPageRead, TranscriptPageReadRequest};
use kangentic_port_fixtures::Case;
use kangentic_shared_types::{StoredCliTarget, TranscriptPageDirection};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::fake_disk::{FakeDisk, RECORDED_AT_MS};

/// Runs `check` on every recorded case.
pub fn each_case(fixture: &str, check: impl Fn(&Case)) {
    kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), fixture)
        .iter()
        .for_each(check);
}

/// A recording of values that take no argument.
pub fn assert_constant(fixture: &str, actual: &impl Serialize) {
    each_case(fixture, |case| case.assert_returns(actual));
}

/// A clock that stands until a test moves it.
#[derive(Debug)]
pub struct FakeClock(pub Mutex<i64>);

impl FakeClock {
    pub fn advance(&self, milliseconds: i64) {
        *self.0.lock().unwrap() += milliseconds;
    }
}

impl Clock for FakeClock {
    fn now_ms(&self) -> i64 {
        *self.0.lock().unwrap()
    }
}

/// The made-up computer of the recordings, at the start of 2026.
pub struct Computer {
    pub disk: Arc<FakeDisk>,
    pub clock: Arc<FakeClock>,
    pub machine: Machine,
}

impl Computer {
    pub fn with(disk: FakeDisk, platform: Platform) -> Self {
        Self::with_environment(disk, platform, Environment::default())
    }

    pub fn with_environment(disk: FakeDisk, platform: Platform, environment: Environment) -> Self {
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
        Self {
            disk,
            clock,
            machine,
        }
    }

    /// The files the original found.
    pub fn of(case: &Case) -> Self {
        Self::with(FakeDisk::of(case), Platform::Linux)
    }
}

/// `Step` of `fixtures/record/disk.ts`: one change of the disk.
#[derive(Debug, Deserialize)]
#[serde(untagged)]
pub enum Step {
    Write(String, String, String, i64),
    Remove([String; 2]),
}

impl Step {
    pub fn apply(&self, disk: &FakeDisk) {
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

/// The place in an argument. Every recording that has one uses a distro.
pub fn place_of(case: &Case, index: usize) -> Option<CliPlace> {
    #[derive(Deserialize)]
    struct Recorded {
        distro: String,
        facts: Value,
    }
    case.argument::<Option<Recorded>>(index).map(|place| {
        CliPlace::Wsl(WslCliPlace {
            distro: place.distro,
            facts: serde_json::from_value(place.facts).unwrap(),
            linux_cli_path: None,
        })
    })
}

/// The CLI in an argument that has the place of one.
pub fn target_of(case: &Case, index: usize) -> Option<CliTarget> {
    let target: Value = case.argument(index);
    let place = if target["kind"] == "ssh" {
        place_from_stored(&serde_json::from_value(target.clone()).unwrap())
    } else {
        place_of(case, index)
    }?;
    let linux_cli_path = target["linuxCliPath"].as_str().unwrap().to_owned();
    Some(CliTarget::new(place, linux_cli_path))
}

/// Compares the pages of conversation `c-1` that the case asks for in its second argument.
pub fn assert_pages(case: &Case, read: impl Fn(&TranscriptPageReadRequest) -> TranscriptPageRead) {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Asked {
        direction: TranscriptPageDirection,
        cursor: Option<String>,
        position: Option<u64>,
        max_bytes: u64,
    }
    let answers = case.argument::<Vec<Asked>>(1).into_iter().map(|asked| {
        let request = TranscriptPageReadRequest {
            direction: asked.direction,
            cursor: asked.cursor,
            position: asked.position,
            until_position: None,
            max_bytes: asked.max_bytes,
            source_token: None,
            probe: false,
        };
        match read(&request) {
            TranscriptPageRead::Reset => json!({ "status": "reset" }),
            TranscriptPageRead::Unavailable(reason) => {
                json!({ "status": "unavailable", "reason": reason })
            }
            TranscriptPageRead::Page(page) => {
                let page = page.of_conversation("c-1".to_owned());
                let mut page = serde_json::to_value(page).unwrap();
                page.as_object_mut().unwrap().shift_remove("conversationId");
                json!({ "status": "ok", "page": page })
            }
        }
    });
    case.assert_returns(&answers.collect::<Vec<_>>());
}

/// A Droid on a host, whose home is copied to a folder here, as the row of its session has it.
pub fn stored_host() -> StoredCliTarget {
    let target = json!({
        "kind": "ssh", "hostId": "host-1", "home": "/home/dev", "shellName": "bash",
        "localHome": "/mirror", "roots": [],
    });
    serde_json::from_value(target).unwrap()
}
