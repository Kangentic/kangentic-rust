//! Compares the crate with what the original returned: `fixtures/record.ts`.

#![expect(clippy::unwrap_used, reason = "helpers of the tests below")]

mod aider;
mod codex_adapter;
mod codex_catalog;
mod codex_conversations;
mod codex_hook_trust;
mod codex_launch;
mod codex_parsers;
mod fake_disk;
mod handoff;
mod outside;

use std::sync::{Arc, Mutex};

use jiff::tz::TimeZone;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli_target::{CliPlace, CliTarget, SshCliPlace, SshRoot, WslCliPlace};
use kangentic_agent_common::agent::wsl_distro::WslDistroFacts;
use kangentic_agent_common::clock::Clock;
use kangentic_agent_common::shared::child_env::Environment;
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

impl FakeClock {
    fn move_by(&self, milliseconds: i64) {
        *self.0.lock().unwrap() += milliseconds;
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
        let disk = Arc::new(disk);
        let (home, temp) = if platform.is_windows() {
            (r"C:\Users\dev", r"C:\Temp")
        } else {
            ("/home/dev", "/tmp")
        };
        let clock = Arc::new(FakeClock(Mutex::new(RECORDED_AT_MS)));
        let machine = Machine {
            disk: Arc::clone(&disk) as _,
            clock: Arc::clone(&clock) as _,
            platform,
            zone: TimeZone::UTC,
            home: home.to_owned(),
            temp: temp.to_owned(),
            environment: Arc::new(Environment::new),
        };
        Self { disk, clock, machine }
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
    target_with(name, cli, Platform::Linux, &Environment::new())
}

/// [`target_named`], in a distro with these variables or on a host whose files this computer keeps a copy of.
fn target_with(name: &str, cli: &str, platform: Platform, variables: &Environment) -> Option<CliTarget> {
    let mut facts = distro_facts();
    facts.env.extend(
        variables
            .iter()
            .map(|(name, value)| (name.clone(), value.clone())),
    );
    let local_home = if platform.is_windows() {
        r"C:\Users\dev\hosts\host-1"
    } else {
        "/home/dev/hosts/host-1"
    };
    match name {
        "wsl" => {
            let place = CliPlace::Wsl(WslCliPlace {
                distro: "Ubuntu".to_owned(),
                facts,
                linux_cli_path: None,
            });
            Some(CliTarget::new(place, format!("/home/dev/.local/bin/{cli}")))
        }
        "ssh" => {
            let place = CliPlace::Ssh(SshCliPlace {
                host_id: "host-1".to_owned(),
                home: "/home/dev".to_owned(),
                shell_name: "bash".to_owned(),
                local_home: local_home.to_owned(),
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
