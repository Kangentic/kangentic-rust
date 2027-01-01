//! `src/main/remote/record-host.ts`

use kangentic_agent_common::agent::cli::cli_target::parse_stored_cli_target;
use kangentic_shared_types::StoredCliTarget;

/// The host a session record's agent ran on, from the record's `cli_target`. `None` for this computer.
#[must_use]
pub fn host_of_record(cli_target: Option<&str>) -> Option<String> {
    match parse_stored_cli_target(cli_target)? {
        StoredCliTarget::StoredSshCliTarget(target) => Some(target.host_id),
        StoredCliTarget::StoredWslCliTarget(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::host_of_record;

    #[test]
    fn reads_the_host() {
        for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "host-of-record") {
            case.assert_returns(&host_of_record(
                case.argument::<Option<String>>(0).as_deref(),
            ));
        }
    }
}
