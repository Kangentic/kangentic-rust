//! `src/main/agent/shared/`: finding an agent's CLI, starting it, and its hooks.

pub mod agent_cli_not_found;
pub mod agent_detector;
pub mod agent_probe_store;
pub mod agent_reply;
pub mod answer_run_directory;
pub mod answer_session;
pub mod auto_name;
pub mod cli_identity;
pub mod cli_print;
pub mod cli_target;
pub mod exec_version;
#[cfg(test)]
pub(crate) mod fake_wsl;
pub mod host_files;
pub mod npm_shim_target;
pub mod which;
pub mod wsl_distro;

/// `text.split(/\r?\n/)`
pub(crate) fn lines_of(text: &str) -> impl Iterator<Item = &str> {
    let mut lines = text.split('\n').peekable();
    std::iter::from_fn(move || {
        let line = lines.next()?;
        // The last one has no line break after it, so a `\r` there is part of the line.
        let ends = lines.peek().is_some();
        Some(line.strip_suffix('\r').filter(|_| ends).unwrap_or(line))
    })
}
