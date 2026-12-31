//! An agent that writes down each of its starts, and is its mock otherwise.
use std::fs;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde_json::json;

use crate::folders::{Data, mock};

/// One start of the agent.
#[derive(Clone, Debug, Deserialize)]
pub struct Launch {
    pub pid: u32,
    pub args: Vec<String>,
}

/// What stands behind the first of these flags.
pub fn value_after<'a>(arguments: &'a [String], flags: &[&str]) -> Option<&'a str> {
    let place = arguments
        .iter()
        .position(|argument| flags.contains(&argument.as_str()))?;
    arguments.get(place + 1).map(String::as_str)
}

/// What the mock of Claude itself writes about a start, into the file that `MOCK_CLAUDE_LAUNCH_RECORD` names.
#[derive(Debug, Deserialize)]
pub struct Prompted {
    pub cwd: PathBuf,
    prompt: Option<String>,
    pub resumed: bool,
}

/// The starts with this prompt.
pub fn starts_with(file: &Path, prompt: &str) -> Vec<Prompted> {
    let text = fs::read_to_string(file).expect("the starts of the agent");
    // The agent may be in the middle of a line.
    text.lines()
        .filter_map(|line| serde_json::from_str::<Prompted>(line).ok())
        .filter(|start| start.prompt.as_deref() == Some(prompt))
        .collect()
}

pub struct Recorder {
    file: PathBuf,
    /// What stands in for the agent.
    pub program: String,
}

impl Recorder {
    /// Writes the program into the data folder. With `stays` it runs for ten minutes where the mock ends after 30 seconds.
    pub fn new(data: &Data, agent: &str, stays: bool) -> Self {
        let file = data.path().join("launches.jsonl");
        fs::write(&file, "").expect("a file for the starts");
        let later = if stays {
            "const later = global.setTimeout;\n\
             global.setTimeout = (run, delay, ...rest) => later(run, delay === 30000 ? 600000 : delay, ...rest);\n"
        } else {
            ""
        };
        let text = format!(
            "#!/usr/bin/env node\n\
             const fs = require('node:fs');\n\
             fs.appendFileSync({}, JSON.stringify({{ pid: process.pid, args: process.argv.slice(2) }}) + '\\n');\n\
             {later}require({});\n",
            json!(file),
            json!(mock(&format!("mock-{agent}")))
        );
        let program = data.path().join(format!("recording-{agent}.js"));
        fs::write(&program, text).expect("a program that records its starts");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&program, fs::Permissions::from_mode(0o755))
                .expect("a program that may run");
        }
        Self {
            file,
            program: program.display().to_string(),
        }
    }

    /// Each start so far, in order.
    pub fn launches(&self) -> Vec<Launch> {
        let text = fs::read_to_string(&self.file).expect("the starts");
        // The agent may be in the middle of a line.
        text.lines()
            .filter_map(|line| serde_json::from_str(line).ok())
            .collect()
    }
}
