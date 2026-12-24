//! Compares the crate with what the original returned: `fixtures/record.ts`.

#![expect(clippy::unwrap_used, reason = "helpers of the tests below")]

mod aider;
mod fake_disk;
mod handoff;
mod outside;

use std::sync::{Arc, Mutex};

use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli_target::{CliPlace, CliTarget, SshCliPlace, SshRoot, WslCliPlace};
use kangentic_agent_common::agent::wsl_distro::WslDistroFacts;
use kangentic_agent_common::clock::Clock;
use kangentic_agents_codex_aider::Machine;
use kangentic_port_fixtures::Case;
use serde_json::json;

use fake_disk::{FakeDisk, RECORDED_AT_MS};

/// Runs `check` on every recorded case.
fn each_case(fixture: &str, check: impl Fn(&Case)) {
    kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), fixture)
        .iter()
        .for_each(check);
}

/// A clock that stands until a test moves it.
#[derive(Debug)]
struct FakeClock(Mutex<i64>);

impl Clock for FakeClock {
    fn now_ms(&self) -> i64 {
        *self.0.lock().unwrap()
    }
}

/// The made-up computer of the recordings, at the start of 2026.
struct Computer {
    disk: Arc<FakeDisk>,
    machine: Machine,
}

impl Computer {
    fn with(disk: FakeDisk, platform: Platform) -> Self {
        let disk = Arc::new(disk);
        let home = if platform.is_windows() {
            r"C:\Users\dev"
        } else {
            "/home/dev"
        };
        let machine = Machine {
            disk: Arc::clone(&disk) as _,
            clock: Arc::new(FakeClock(Mutex::new(RECORDED_AT_MS))),
            platform,
            home: home.to_owned(),
        };
        Self { disk, machine }
    }

    /// The files the original found.
    fn of(case: &Case) -> Self {
        Self::with(FakeDisk::of(case), Platform::Linux)
    }
}

fn distro_facts() -> WslDistroFacts {
    let facts = json!({
        "distro": "Ubuntu",
        "homeLinux": "/home/dev",
        "homeUnc": r"\\wsl.localhost\Ubuntu\home\dev",
        "uncRoot": r"\\wsl.localhost\Ubuntu",
        "interactivePath": "/usr/bin",
        "env": {},
        "networkingMode": "nat",
    });
    serde_json::from_value(facts).unwrap()
}

/// The CLI a recording names: `here`, `wsl` or `ssh`.
fn target_named(name: &str, cli: &str) -> Option<CliTarget> {
    match name {
        "wsl" => {
            let place = CliPlace::Wsl(WslCliPlace {
                distro: "Ubuntu".to_owned(),
                facts: distro_facts(),
                linux_cli_path: None,
            });
            Some(CliTarget::new(place, format!("/home/dev/.local/bin/{cli}")))
        }
        "ssh" => {
            let place = CliPlace::Ssh(SshCliPlace {
                host_id: "host-1".to_owned(),
                home: "/home/dev".to_owned(),
                shell_name: "bash".to_owned(),
                local_home: String::new(),
                roots: vec![SshRoot {
                    local: r"C:\Users\dev\project".to_owned(),
                    host: "/home/dev/shop".to_owned(),
                }],
                linux_cli_path: None,
                files: None,
            });
            Some(CliTarget::new(place, cli))
        }
        _ => None,
    }
}
