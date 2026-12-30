//! What the check of the connection runs for a WSL distro on this computer.

use std::time::Duration;

use kangentic_agent_common::utility_process::off_main_exec::ExecOutput;
use kangentic_agent_core::server::connection_check::system_wsl;

use super::computer::Computer;

// runs-here: the programs are played by a function, and none is started.
#[tokio::test]
async fn a_distro_is_asked_through_wsl_and_its_answer_comes_back() {
    let computer = Computer::with_programs(|_| {
        Ok(ExecOutput {
            stdout: "answered".to_owned(),
            stderr: String::new(),
        })
    });
    let wsl = system_wsl(computer.off_main.clone());
    let args = ["-d", "Ubuntu", "-e", "true"].map(str::to_owned).to_vec();
    let answer = wsl(args, Default::default(), Duration::from_secs(30)).await;
    assert_eq!(answer.expect("an answer").stdout, "answered");
    let runs = computer.runs();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].line, "wsl.exe -d Ubuntu -e true");
}
