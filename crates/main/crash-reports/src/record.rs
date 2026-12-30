//! What is known about one failure.

use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::place::Place;

/// The programs of the app. Each name is the word its command starts with, or the name of its file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ProgramName {
    Window,
    WaitingWindow,
    Core,
    Terminals,
    SearchWorker,
    EmbedWorker,
    DictationWorker,
    AgentHook,
    Chromium,
}

impl ProgramName {
    pub const ALL: [Self; 9] = [
        Self::Window,
        Self::WaitingWindow,
        Self::Core,
        Self::Terminals,
        Self::SearchWorker,
        Self::EmbedWorker,
        Self::DictationWorker,
        Self::AgentHook,
        Self::Chromium,
    ];

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Window => "window",
            Self::WaitingWindow => "waiting-window",
            Self::Core => "core",
            Self::Terminals => "terminals",
            Self::SearchWorker => "search-worker",
            Self::EmbedWorker => "embed-worker",
            Self::DictationWorker => "dictation-worker",
            Self::AgentHook => "agent-hook",
            Self::Chromium => "chromium",
        }
    }

    #[must_use]
    pub fn named(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|program| program.name() == name)
    }
}

/// Which build it was.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Build {
    pub version: String,
    /// Of the source. `None` in a build that nobody releases.
    pub commit: Option<String>,
}

/// How it failed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum Kind {
    /// Of a thread. Mostly the program goes on.
    Panic {
        place: Option<Place>,
        /// Rust ended the program because of it.
        ended_program: bool,
    },
    /// A crash below Rust. The system has a number for it: a signal, or the code of an exception.
    Native { code: i64, has_dump: bool },
    /// A program that ended by itself, and left no record of its own. Whoever started it saw this code.
    Exit { code: i64 },
    /// So many kinds of failures in one run that the rest is only counted.
    TooMany,
}

/// A program or library that was loaded.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Module {
    /// The name of its file, without the folder.
    pub name: String,
    pub base: u64,
    pub size: u64,
    /// Ties it to its file with names, as the server spells it.
    pub debug_id: Option<String>,
    /// The build id of Linux, in full.
    pub code_id: Option<String>,
}

/// One address of a stack, the innermost first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Frame {
    pub address: u64,
    /// Its place in [`Record::modules`].
    pub module: Option<usize>,
}

/// Of a program whose number nobody kept. No process of an app has it.
pub const UNKNOWN_PROCESS: u32 = 0;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    /// Also of the report, so one that is sent twice is still one.
    pub id: Uuid,
    /// In milliseconds since 1970.
    pub at: i64,
    pub program: ProgramName,
    pub process_id: u32,
    /// The name of the thread. Each is a fixed word of the code.
    pub thread: Option<String>,
    pub build: Build,
    #[serde(flatten)]
    pub kind: Kind,
    /// How often it happened. The first record of a failure says 1, and one more record has the count of the rest.
    pub count: u64,
    pub frames: Vec<Frame>,
    pub modules: Vec<Module>,
}

impl Record {
    #[must_use]
    pub fn new(program: ProgramName, build: Build, kind: Kind) -> Self {
        Self {
            id: Uuid::new_v4(),
            at: now(),
            program,
            process_id: std::process::id(),
            thread: None,
            build,
            kind,
            count: 1,
            frames: Vec::new(),
            modules: Vec::new(),
        }
    }

    /// Whether the program is gone after what this tells. Most panics end a thread alone.
    #[must_use]
    pub fn says_it_ended(&self) -> bool {
        match self.kind {
            Kind::Native { .. } | Kind::Exit { .. } => true,
            Kind::Panic { ended_program, .. } => {
                ended_program || self.thread.as_deref() == Some("main")
            }
            Kind::TooMany => false,
        }
    }
}

pub fn now() -> i64 {
    let since = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_is_written_by_its_name() {
        for program in ProgramName::ALL {
            let written = serde_json::to_value(program).unwrap();
            assert_eq!(written, program.name());
            assert_eq!(ProgramName::named(program.name()), Some(program));
        }
        assert_eq!(ProgramName::named("else"), None);
    }

    #[test]
    fn a_record_reads_back_as_it_was() {
        let build = Build {
            version: "0.74.0".to_owned(),
            commit: None,
        };
        let place = Place {
            file: "crates/main/core/src/lib.rs".to_owned(),
            line: 3,
            column: 9,
        };
        for kind in [
            Kind::Panic {
                place: Some(place),
                ended_program: true,
            },
            Kind::Native {
                code: -1_073_741_819,
                has_dump: true,
            },
            Kind::Exit { code: 3 },
            Kind::TooMany,
        ] {
            let record = Record::new(ProgramName::Core, build.clone(), kind);
            let written = serde_json::to_vec(&record).unwrap();
            assert_eq!(serde_json::from_slice::<Record>(&written).unwrap(), record);
        }
    }
}
