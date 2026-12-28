use kangentic_shared_domain::browser::*;
use serde_json::json;

use crate::{assert_constant, each_case, text};

#[test]
fn names_a_crash() {
    each_case("browser-crash-kind", |case| {
        case.assert_returns(&browser_crash_kind(text(case, 0).as_deref()));
    });
}

#[test]
fn reads_and_writes_owner_keys() {
    each_case("browser-owner", |case| {
        let key: String = case.argument(0);
        let terminal = parse_command_terminal_browser_owner(&key);
        case.assert_returns(&json!({
            "kind": browser_owner_kind(&key),
            "isDesignAgent": is_design_agent_browser_owner(&key),
            "designAgent": parse_design_agent_browser_owner(&key),
            "isCommandTerminal": is_command_terminal_browser_owner(&key),
            "commandTerminal": terminal.map(|owner| json!({ "projectId": owner.project_id, "slot": owner.slot })),
        }));
    });
    each_case("browser-owner-keys", |case| {
        let (first, second) = (case.argument::<String>(0), case.argument::<String>(1));
        case.assert_returns(&(
            design_agent_browser_owner(&first),
            command_terminal_browser_owner(&first, &second),
        ));
    });
}

/// Answers with the shortcut's keys and the match the original had for this very case.
struct Recorded {
    combo: String,
    matches: bool,
    is_mac: bool,
}

impl Shortcuts for Recorded {
    fn effective_combo(&self, id: &str) -> String {
        assert_eq!(id, "browser.inspect");
        self.combo.clone()
    }

    fn matches_combo(&self, _input: &GuestKeyInput, combo: &str, is_mac: bool) -> bool {
        assert_eq!((combo, is_mac), (self.combo.as_str(), self.is_mac));
        self.matches
    }
}

#[test]
fn finds_a_shortcut_typed_into_a_page() {
    assert_constant("guest-shortcuts", &GUEST_INTERCEPTED_BROWSER_SHORTCUTS);
    each_case("guest-shortcut-for", |case| {
        let is_mac = case.argument::<String>(1) == "darwin";
        let shortcuts = Recorded {
            combo: case.argument(2),
            matches: case.argument(3),
            is_mac,
        };
        case.assert_returns(&guest_shortcut_for(&case.argument(0), is_mac, &shortcuts));
    });
}

#[test]
fn a_shortcut_with_no_keys_never_matches() {
    let unset = Recorded {
        combo: String::new(),
        matches: true,
        is_mac: false,
    };
    let input: GuestKeyInput = serde_json::from_value(json!({
        "type": "keyDown", "key": "M", "code": "KeyM", "control": true, "meta": false, "shift": true, "alt": false,
    }))
    .unwrap();
    assert_eq!(guest_shortcut_for(&input, false, &unset), None);
}

#[test]
fn names_the_profiles() {
    each_case("browser-partitions", |case| {
        let (project, owner) = (text(case, 0), text(case, 1));
        let (project, owner) = (project.as_deref(), owner.as_deref());
        case.assert_returns(&[
            browser_partition_for_task(project, owner),
            browser_partition_for_command_terminals(project),
            browser_partition_for_owner(project, owner),
            browser_partition_for_project_identity(project),
        ]);
    });
    assert_constant(
        "browser-partition-constants",
        &[BROWSER_PARTITION, LEGACY_BROWSER_PARTITION_DIR_NAME],
    );
    each_case("partition-dir-name", |case| {
        case.assert_returns(&partition_dir_name(&case.argument::<String>(0)));
    });
}

#[test]
fn reads_a_profiles_folder_name() {
    each_case("parse-kng-partition-dir", |case| {
        let name: String = case.argument(0);
        let parsed = parse_kng_partition_dir(&name).map(|parsed| match parsed {
            ParsedPartitionDir::Task {
                project_id,
                task_id,
            } => {
                json!({ "kind": "task", "projectId": project_id, "taskId": task_id })
            }
            ParsedPartitionDir::Identity { project_id } => {
                json!({ "kind": "identity", "projectId": project_id })
            }
            ParsedPartitionDir::Terminals { project_id } => {
                json!({ "kind": "terminals", "projectId": project_id })
            }
        });
        case.assert_returns(&(
            parsed,
            is_kng_partition_dir_name(&name),
            is_legacy_worktree_jar_dir_name(&name),
        ));
    });
}

#[test]
fn allows_addresses_by_scheme() {
    assert_constant(
        "url-schemes",
        &[
            &TERMINAL_LINK_SCHEMES[..],
            &EXTERNAL_OPEN_SCHEMES[..],
            &EMBEDDED_BROWSER_SCHEMES[..],
        ],
    );
    each_case("is-allowed-external-url", |case| {
        let schemes: Vec<String> = case.argument(1);
        let schemes: Vec<&str> = schemes.iter().map(String::as_str).collect();
        case.assert_returns(&is_allowed_external_url(
            &case.argument::<String>(0),
            &schemes,
        ));
    });
}

#[test]
fn steps_the_zoom() {
    assert_constant(
        "zoom-constants",
        &(ZOOM_STEPS, MIN_ZOOM, MAX_ZOOM, WHEEL_ZOOM_STEP),
    );
    each_case("zoom-steps", |case| {
        let current = case.argument(0);
        case.assert_returns(&[
            wheel_zoom_target(current, ZoomDirection::In),
            wheel_zoom_target(current, ZoomDirection::Out),
            step_zoom(current, ZoomDirection::In),
            step_zoom(current, ZoomDirection::Out),
        ]);
    });
}
