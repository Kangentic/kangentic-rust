//! WSL as a test plays it.

use std::sync::Arc;

use futures_util::FutureExt;

use super::cli::cli_target::{WslShellSpec, WslTags};
use super::wsl_distro::{WslDistroFacts, WslDistros, WslExec};
use crate::clock::SystemClock;
use crate::shared::child_env::Environment;
use crate::utility_process::off_main_exec::ExecOutput;

/// Distros that all have these facts, and of which none runs.
pub(crate) fn wsl_distros_with(facts: WslDistroFacts) -> WslDistros {
    let run: WslExec = Arc::new(move |args, _timeout| {
        let mut environment = format!(
            "PATH={}\nHOME={}\n",
            facts.interactive_path, facts.home_linux
        );
        for (key, value) in &facts.env {
            environment.push_str(&format!("{key}={value}\n"));
        }
        let stdout = match args.len() {
            3 => String::new(),
            6 => format!("__KANGENTIC_ENV_BEGIN__\n{environment}__KANGENTIC_ENV_END__\n"),
            _ => format!(
                "{}\n{}\n{}\n",
                facts.home_unc, facts.unc_root, facts.networking_mode
            ),
        };
        async {
            Ok(ExecOutput {
                stdout,
                stderr: String::new(),
            })
        }
        .boxed()
    });
    WslDistros::new(run, Arc::new(SystemClock))
}

/// Enough of `task-process-tag.ts` and `wsl-reap.ts` for the recordings.
pub(crate) struct TestTags;

impl WslTags for TestTags {
    fn list_in_wsl_env(
        &self,
        mut environment: Environment,
        names: &[String],
        inherited_wsl_env: Option<&str>,
    ) -> Environment {
        let inherited = inherited_wsl_env.filter(|inherited| !inherited.is_empty());
        let entries = inherited.map(str::to_owned).into_iter();
        let entries: Vec<String> = entries
            .chain(names.iter().map(|name| format!("{name}/u")))
            .collect();
        environment.insert("WSLENV".to_owned(), entries.join(":"));
        environment
    }

    fn parse_wsl_shell_spec(&self, shell: &str) -> Option<WslShellSpec> {
        let mut words = shell.split(' ');
        matches!(words.next(), Some("wsl" | "wsl.exe")).then(|| WslShellSpec {
            distro: words.nth(1).map(str::to_owned),
        })
    }

    fn parse_default_distro(&self, output: &str) -> Option<String> {
        let line = output
            .lines()
            .find_map(|line| line.trim().strip_prefix('*'))?;
        line.split_whitespace().next().map(str::to_owned)
    }
}
