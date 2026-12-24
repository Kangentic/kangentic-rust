//! The hosts of `~/.ssh/config` that a typed address may mean.

use kangentic_shared_domain::js;
use kangentic_shared_types::SshConfigHost;

pub const MAX_SUGGESTED_HOSTS: usize = 8;

/// The hosts whose alias has the typed text in it, but not the one it names in full.
#[must_use]
pub fn matching_config_hosts(hosts: &[SshConfigHost], typed: &str) -> Vec<SshConfigHost> {
    let wanted = js::trim(typed).to_lowercase();
    if wanted.is_empty() {
        return Vec::new();
    }
    let matches = |host: &&SshConfigHost| {
        let alias = host.alias.to_lowercase();
        alias.contains(&wanted) && alias != wanted
    };
    hosts
        .iter()
        .filter(matches)
        .take(MAX_SUGGESTED_HOSTS)
        .cloned()
        .collect()
}

/// Where an alias goes: `user@host`, or the part of it the config has.
#[must_use]
pub fn describe_config_host(host: &SshConfigHost) -> String {
    match (&host.user, &host.host_name) {
        (Some(user), Some(host_name)) => format!("{user}@{host_name}"),
        (Some(user), None) => format!("{user}@"),
        (None, Some(host_name)) => host_name.clone(),
        (None, None) => String::new(),
    }
}
