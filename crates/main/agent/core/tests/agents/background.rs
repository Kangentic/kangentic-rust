//! The stop of a background session when Claude does not answer as it should. The answer is `true` only once a stop
//! ran, as in the original (`background-sessions.ts`).

use std::sync::atomic::{AtomicBool, Ordering};

use kangentic_agent_common::utility_process::off_main_exec::{ExecError, ExecOutput};
use kangentic_agent_core::adapter::{AgentAdapter, BackgroundSession};
use serde_json::json;

use super::computer::Computer;

/// How Claude answers.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Claude {
    ListFails,
    ListIsNoJson,
    ListIsNoList,
    StopFails,
    ListFailsAfterTheStop,
    SessionStays,
}

fn answer(claude: Claude, line: &str, stopped: &AtomicBool) -> Result<String, ExecError> {
    let failed = || Err(ExecError::Other("Command failed".to_owned()));
    if line.ends_with("stop b1") {
        stopped.store(true, Ordering::SeqCst);
        return match claude {
            Claude::StopFails => failed(),
            _ => Ok(String::new()),
        };
    }
    if !line.ends_with("agents --json") {
        return Ok(String::new());
    }
    let listed = json!([{ "kind": "background", "id": "b1", "sessionId": "c-1", "pid": 7 }]);
    match claude {
        Claude::ListFails => failed(),
        Claude::ListIsNoJson => Ok("Not logged in".to_owned()),
        Claude::ListIsNoList => Ok("{}".to_owned()),
        Claude::ListFailsAfterTheStop if stopped.load(Ordering::SeqCst) => failed(),
        Claude::ListFailsAfterTheStop | Claude::StopFails | Claude::SessionStays => {
            Ok(listed.to_string())
        }
    }
}

// runs-here: the programs are played by a function, and none is started.
#[tokio::test(start_paused = true)]
async fn a_stop_counts_only_once_it_ran() {
    for (claude, did_stop, stops) in [
        (Claude::ListFails, false, 0),
        (Claude::ListIsNoJson, false, 0),
        (Claude::ListIsNoList, false, 0),
        (Claude::StopFails, false, 1),
        (Claude::ListFailsAfterTheStop, true, 1),
        (Claude::SessionStays, true, 1),
    ] {
        let stopped = AtomicBool::new(false);
        let computer = Computer::with_programs(move |line| {
            let stdout = answer(claude, line, &stopped)?;
            Ok(ExecOutput {
                stdout,
                stderr: String::new(),
            })
        });
        let session = BackgroundSession {
            agent_session_id: "c-1".to_owned(),
            cli_path: "/cli".to_owned(),
            env: None,
        };
        let asked = computer.made.claude.stop_background_session(session);
        let answer = asked.expect("a stop").await.expect("no error");
        assert_eq!(answer, did_stop, "{claude:?}");
        let runs = computer.runs();
        let ran = runs.iter().filter(|run| run.line.ends_with("stop b1"));
        assert_eq!(ran.count(), stops, "{claude:?}");
    }
}
