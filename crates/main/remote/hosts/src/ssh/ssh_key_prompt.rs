//! `src/main/remote/ssh-key-prompt.ts`: what `ssh` asks for when a sign-in is refused.
//!
//! With `BatchMode` on, a key with a passphrase and a wrong key fail alike. So the sign-in is tried once more
//! with a program that `ssh` asks for the passphrase. It writes the question down and gives no answer.

use std::io;
use std::sync::Arc;
use std::time::Duration;

use indexmap::IndexSet;
use kangentic_agent_common::Platform;
use kangentic_agent_common::shared::child_env::{child_process_env_over, variable};
use kangentic_remote_link::link::ssh_run::{
    SshRunOptions, SshRunner, SshTarget, create_ssh_runner,
};
use kangentic_remote_link::process::{ProgramEnv, ProgramStarter};
use kangentic_shared_domain::js::trim;

use crate::blocking;
use crate::disk::Disk;
use crate::ssh::ssh_setup::{OWNER_ONLY_PROGRAM, ProgramFile, scratch_folder};

const PROMPT_FILE_VARIABLE: &str = "KANGENTIC_ASKPASS_PROMPT_FILE";
const CAPTURE_TIMEOUT: Duration = Duration::from_millis(20_000);

/// The program `ssh` asks. A key's path can hold an `&`, so `cmd` must not read the question a second time.
#[must_use]
pub fn capture_askpass_program(platform: Platform) -> ProgramFile {
    if platform.is_windows() {
        let lines = [
            "@echo off",
            "setlocal DisableDelayedExpansion",
            "set \"PROMPT_TEXT=%~1\"",
            "setlocal EnableDelayedExpansion",
            ">>\"%KANGENTIC_ASKPASS_PROMPT_FILE%\" echo(!PROMPT_TEXT!",
            "exit /b 1",
            "",
        ];
        return ProgramFile {
            file_name: "askpass-capture.cmd",
            content: lines.join("\r\n"),
        };
    }
    ProgramFile {
        file_name: "askpass-capture.sh",
        content: "#!/bin/sh\nprintf '%s\\n' \"$1\" >> \"$KANGENTIC_ASKPASS_PROMPT_FILE\"\nexit 1\n"
            .to_owned(),
    }
}

/// The arguments of a sign-in that may ask, for its key only, once, and at a host already known.
#[must_use]
pub fn prompting_args(args: &[String]) -> Vec<String> {
    let Some((destination, options)) = args.split_last() else {
        return Vec::new();
    };
    let mut kept = Vec::new();
    let mut index = 0;
    while index < options.len() {
        if options[index] == "-o" && args[index + 1] == "BatchMode=yes" {
            index += 2;
            continue;
        }
        kept.push(options[index].clone());
        index += 1;
    }
    let asking = [
        "BatchMode=no",
        "PreferredAuthentications=publickey",
        "NumberOfPasswordPrompts=1",
        "StrictHostKeyChecking=yes",
    ];
    let asking = asking.into_iter().flat_map(|option| ["-o", option]);
    kept.extend(asking.chain([destination.as_str()]).map(str::to_owned));
    kept
}

/// Makes what runs a command on a host, in this environment.
pub type CreateRunner = Arc<dyn Fn(SshTarget, ProgramEnv) -> SshRunner + Send + Sync>;

/// The real [`CreateRunner`].
#[must_use]
pub fn ssh_runner(programs: Arc<dyn ProgramStarter>) -> CreateRunner {
    Arc::new(move |target, env| create_ssh_runner(target, env, programs.clone()))
}

pub struct KeyPromptDeps {
    pub ssh_path: String,
    pub create_runner: CreateRunner,
    /// `process.env`
    pub environment: ProgramEnv,
    pub disk: Arc<dyn Disk>,
    pub temporary_directory: String,
    pub platform: Platform,
}

/// What `ssh` asks for when it signs in with these arguments, each question once. `None` when it asks for
/// nothing or could not run.
pub async fn capture_key_prompt(args: &[String], deps: &KeyPromptDeps) -> Option<String> {
    let scratch = scratch_folder(deps.platform, &deps.temporary_directory, "prompt");
    let asked = ask(args, deps, &scratch).await;
    let disk = deps.disk.clone();
    // Not removed is no reason to say nothing: the folder holds a question and no secret.
    let _ = blocking(move || disk.remove_tree(&scratch)).await;
    let asked = asked?;
    let lines = asked.split('\n').map(trim).filter(|line| !line.is_empty());
    let unique: IndexSet<&str> = lines.collect();
    (!unique.is_empty()).then(|| unique.into_iter().collect::<Vec<_>>().join("\n"))
}

/// The text of the file the questions went to.
async fn ask(args: &[String], deps: &KeyPromptDeps, scratch: &str) -> Option<String> {
    let platform = deps.platform;
    let program = capture_askpass_program(platform);
    let helper = platform.join(&[scratch, program.file_name]);
    let prompt_file = platform.join(&[scratch, "prompt.txt"]);
    let (disk, folder, file) = (deps.disk.clone(), scratch.to_owned(), helper.clone());
    let made = blocking(move || -> io::Result<()> {
        disk.create_private_directories(&folder)?;
        disk.write_with_mode(&file, program.content.as_bytes(), OWNER_ONLY_PROGRAM)
    });
    made.await.ok()?;
    let (environment, questions) = (deps.environment.clone(), prompt_file.clone());
    let env: ProgramEnv = Arc::new(move || {
        let own = environment();
        let display = variable(&own, "DISPLAY", platform).unwrap_or("kangentic:0");
        child_process_env_over(
            &own,
            [
                ("SSH_ASKPASS", Some(helper.as_str())),
                ("SSH_ASKPASS_REQUIRE", Some("force")),
                ("DISPLAY", Some(display)),
                (PROMPT_FILE_VARIABLE, Some(questions.as_str())),
            ],
        )
    });
    let target = SshTarget {
        ssh_path: deps.ssh_path.clone(),
        args: prompting_args(args),
    };
    let run = (deps.create_runner)(target, env);
    let options = SshRunOptions {
        timeout: Some(CAPTURE_TIMEOUT),
        ..SshRunOptions::default()
    };
    run("true".to_owned(), options).await.ok()?;
    let disk = deps.disk.clone();
    blocking(move || disk.read_text(&prompt_file)).await.ok()
}

#[cfg(test)]
mod no_arguments {
    use super::*;

    #[test]
    fn a_sign_in_without_a_destination_asks_nothing() {
        assert!(prompting_args(&[]).is_empty());
    }
}
