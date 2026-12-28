//! Who signed the copy of the app that runs (`updater-mac-signing.ts`). macOS installs an update only over a copy of
//! the same signer, so a copy somebody signed anew cannot update itself.

use std::time::Duration;

use kangentic_agent_common::Platform;
use kangentic_agent_common::utility_process::off_main_exec::{ExecError, ExecOptions, ExecOutput};
use kangentic_shared_domain::js;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunningAppSigning {
    /// Signed on the user's own computer, with no signer.
    Adhoc,
    OurTeam,
    OtherTeam,
    Unsigned,
    Unreadable,
}

impl RunningAppSigning {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Adhoc => "adhoc",
            Self::OurTeam => "our-team",
            Self::OtherTeam => "other-team",
            Self::Unsigned => "unsigned",
            Self::Unreadable => "unreadable",
        }
    }
}

const CODESIGN_PATH: &str = "/usr/bin/codesign";
const CODESIGN_TIMEOUT: Duration = Duration::from_secs(5);

/// `classifyCodesignDisplay(display, ourTeamId)`
#[must_use]
pub fn classify_codesign_display(display: &str, our_team_id: &str) -> RunningAppSigning {
    // What `^` and `$` of a JavaScript pattern take for the end of a line.
    let lines = || display.split(['\n', '\r', '\u{2028}', '\u{2029}']);
    if lines().any(|line| line == "Signature=adhoc") {
        return RunningAppSigning::Adhoc;
    }
    let team = lines()
        .filter_map(|line| line.strip_prefix("TeamIdentifier="))
        .find(|team| !team.is_empty());
    match team.map(js::trim) {
        None | Some("not set") => RunningAppSigning::Unreadable,
        Some(team) if team == our_team_id => RunningAppSigning::OurTeam,
        Some(_) => RunningAppSigning::OtherTeam,
    }
}

/// `bundlePathFromExecutable(executablePath)`: from `Contents/MacOS/<name>` to the `.app`.
#[must_use]
pub fn bundle_path_from_executable(executable: &str) -> String {
    let up = |path: &str| Platform::MacOs.dirname(path);
    up(&up(&up(executable)))
}

/// `readRunningAppSigning(bundlePath, ourTeamId)`. `run` starts a program and takes its output.
pub async fn read_running_app_signing<Run>(
    bundle_path: &str,
    our_team_id: &str,
    platform: Platform,
    run: impl FnOnce(&'static str, Vec<String>, ExecOptions) -> Run,
) -> RunningAppSigning
where
    Run: Future<Output = Result<ExecOutput, ExecError>>,
{
    if platform != Platform::MacOs {
        return RunningAppSigning::Unreadable;
    }
    let options = ExecOptions {
        timeout: Some(CODESIGN_TIMEOUT),
        ..ExecOptions::default()
    };
    let arguments = vec!["-dv".to_owned(), bundle_path.to_owned()];
    match run(CODESIGN_PATH, arguments, options).await {
        // It prints what it found as if it were an error.
        Ok(output) => classify_codesign_display(&output.stderr, our_team_id),
        Err(ExecError::Failed(failure))
            if failure.stderr.contains("code object is not signed at all") =>
        {
            RunningAppSigning::Unsigned
        }
        Err(_) => RunningAppSigning::Unreadable,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_util::FutureExt as _;
    use kangentic_agent_common::utility_process::off_main_exec::ExecFailure;
    use kangentic_port_fixtures::load;
    use serde_json::{Value, json};
    use std::cell::RefCell;

    // runs-here: a closure answers in the place of codesign.
    #[test]
    fn reads_the_signer_as_the_original() {
        for (platform, recording) in [
            (Platform::MacOs, "mac-signing-darwin"),
            (Platform::Linux, "mac-signing-linux"),
        ] {
            for case in load(env!("CARGO_MANIFEST_DIR"), recording) {
                let printed: String = case.argument(0);
                let fails: bool = case.argument(1);
                let ran = RefCell::new(Value::Null);
                let bundle =
                    bundle_path_from_executable("/Applications/App.app/Contents/MacOS/App");
                let signing = read_running_app_signing(
                    &bundle,
                    "TEAM123456",
                    platform,
                    |file, args, options| {
                        let timeout = options.timeout.unwrap().as_millis();
                        ran.replace(json!([file, args, u64::try_from(timeout).unwrap()]));
                        std::future::ready(if fails {
                            Err(ExecError::Failed(Box::new(ExecFailure {
                                message: "Command failed".to_owned(),
                                code: None,
                                exit_code: Some(1),
                                killed: false,
                                signal: None,
                                stdout: String::new(),
                                stderr: printed.clone(),
                                cmd: None,
                            })))
                        } else {
                            Ok(ExecOutput {
                                stdout: String::new(),
                                stderr: printed.clone(),
                            })
                        })
                    },
                );
                let signing = signing.now_or_never().unwrap();
                case.assert_returns(
                    &json!({ "signing": signing.as_str(), "ran": ran.into_inner() }),
                );
            }
        }
    }

    // runs-here: a closure answers in the place of codesign.
    #[test]
    fn a_host_that_does_not_answer_says_nothing_about_the_signer() {
        let signing =
            read_running_app_signing("/A.app", "TEAM123456", Platform::MacOs, |_, _, _| {
                std::future::ready(Err(ExecError::HostExited("gone".to_owned())))
            });
        assert_eq!(signing.now_or_never(), Some(RunningAppSigning::Unreadable));
    }
}
