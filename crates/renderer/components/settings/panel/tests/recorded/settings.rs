use std::collections::HashSet;
use std::rc::Rc;

use kangentic_shared_types::Project;
use kangentic_ui_settings_panel::setting_props;
use kangentic_ui_settings_panel::settings::mcp_tool_manifest::{
    MCP_SERVER_DOCS_URL, MCP_TOOL_MANIFEST, McpToolCategory, mcp_tool_docs_url,
};
use kangentic_ui_settings_panel::settings::saved_item_copy_name::copy_name;
use kangentic_ui_settings_panel::settings::setting_scope::SettingScope;
use kangentic_ui_settings_panel::settings::settings_registry::{
    PROJECT_TAB_GLOBALS, registry_of, setting_by_id,
};
use kangentic_ui_settings_panel::settings::settings_search::{
    SettingsSearch, compute_search_results,
};
use kangentic_ui_settings_panel::settings::settings_tabs::{
    SettingsTab, SettingsTabCategory, SettingsTabTier,
};
use kangentic_ui_settings_panel::settings::settings_target_project::resolve_settings_project;
use kangentic_ui_settings_panel::settings::split_path_list::split_path_list;
use kangentic_ui_stores::Shared;
use proptest::prelude::*;
use serde_json::{Value, json};

use super::{load, only};

#[test]
fn tabs() {
    let tabs: Vec<Value> = SettingsTab::ALL
        .iter()
        .map(|tab| {
            let label = tab.label().show();
            json!([
                tab.as_str(),
                label,
                tab.category().as_str(),
                tab.tier().map(SettingsTabTier::as_str),
                label
            ])
        })
        .collect();
    only("setting-tabs").assert_returns(&tabs);
    for tab in SettingsTab::ALL {
        assert_eq!(SettingsTab::from_id(tab.as_str()), Some(*tab));
        // A project's tab is in no group, and each of the system's is in one.
        assert_eq!(
            tab.tier().is_some(),
            tab.category() == SettingsTabCategory::System
        );
    }
    assert_eq!(SettingsTab::from_id("gone"), None);

    let tiers = [SettingsTabTier::Advanced, SettingsTabTier::Other];
    only("setting-tiers")
        .assert_returns(&tiers.map(|tier| (tier.as_str(), tier.label().map(|label| label.show()))));
    assert_eq!(SettingsTabTier::Core.label(), None);
}

#[test]
fn registry() {
    let settings: Vec<Value> = registry_of(false)
        .map(|setting| {
            let props = setting.props();
            let mut description = props.description;
            if setting.id == "autoUpdate" {
                // An update waits for an end or a start of the app since 0.74.0, and the setting says so.
                assert_eq!(
                    description,
                    "Install new versions when you close or open Kangentic."
                );
                description = "Install new versions on their own while no agent is working.".into();
            }
            json!([
                setting.id,
                setting.tab.as_str(),
                setting.scope.as_str(),
                setting.section.map(|section| section.show()),
                setting.keywords,
                { "searchId": props.search_id, "label": props.label, "description": description }
            ])
        })
        .collect();
    only("setting-registry").assert_returns(&settings);
    only("project-tab-globals").assert_returns(&PROJECT_TAB_GLOBALS);
}

/// The recorder runs as a packaged build does, which has none of these.
#[test]
fn a_development_build_has_four_settings_more() {
    let packaged: HashSet<&str> = registry_of(false).map(|setting| setting.id).collect();
    let more: Vec<(&str, usize)> = registry_of(true)
        .enumerate()
        .filter(|(_, setting)| !packaged.contains(setting.id))
        .map(|(place, setting)| (setting.id, place))
        .collect();
    let expected = [
        "developer.previewInspectionServer",
        "developer.previewEvalEnabled",
        "developer.stallProfiler",
        "developer.devTriggers",
    ];
    assert_eq!(more.iter().map(|(id, _)| *id).collect::<Vec<_>>(), expected);
    // They stand together, before the phone's.
    assert!(more.windows(2).all(|pair| pair[0].1 + 1 == pair[1].1));
    let next = registry_of(true)
        .nth(more[3].1 + 1)
        .expect("a setting after them");
    assert_eq!(next.id, "mobileBridge.enabled");
    for (id, place) in more {
        let setting = registry_of(true)
            .nth(place)
            .expect("the setting at its place");
        assert_eq!(
            setting_by_id(id).is_some(),
            cfg!(feature = "devtools"),
            "{id}"
        );
        assert_eq!(
            (setting.tab, setting.scope),
            (SettingsTab::Developer, SettingScope::Global)
        );
    }
}

/// The hard rule of `settings-tab-scope-parity.test.ts`.
#[test]
fn each_setting_stands_on_a_tab_of_its_scope() {
    let is_allowed = |id: &str| {
        PROJECT_TAB_GLOBALS
            .iter()
            .any(|(allowed, _)| *allowed == id)
    };
    let mut ids = HashSet::new();
    for setting in registry_of(true) {
        assert!(ids.insert(setting.id), "{} is there twice", setting.id);
        let is_project_tab = setting.tab.category() == SettingsTabCategory::Project;
        let is_global = setting.scope == SettingScope::Global;
        assert_eq!(
            is_project_tab,
            !is_global || is_allowed(setting.id),
            "{}",
            setting.id
        );
    }
    assert!(PROJECT_TAB_GLOBALS.iter().all(|(id, _)| ids.contains(id)));
}

#[test]
fn the_macro_gives_the_texts_of_a_setting() {
    let props = setting_props!("git.autoFetch");
    assert_eq!(
        Some(&props),
        setting_by_id("git.autoFetch")
            .map(|setting| setting.props())
            .as_ref()
    );
    assert!(props.description.starts_with("Fetches every "));
}

#[test]
fn search() {
    for case in load("setting-search") {
        let results = compute_search_results(&case.argument::<String>(0), registry_of(false));
        let mut ids: Vec<&str> = results.matching_ids.iter().copied().collect();
        ids.sort_unstable();
        let counts: Vec<(&str, usize)> = results
            .tab_match_counts
            .iter()
            .map(|(tab, count)| (tab.as_str(), *count))
            .collect();
        case.assert_returns(&json!([ids, counts]));
    }
}

/// The cases of `useAnySettingVisible` in `settings-search.test.ts`, and of `useSettingVisible`.
#[test]
fn what_a_search_hides() {
    let search = |query: &str, ids: &[&'static str]| {
        SettingsSearch::new(query.to_owned(), Rc::new(ids.iter().copied().collect()))
    };
    let idle = search("  ", &[]);
    assert!(idle.shows(Some("theme")) && idle.shows_any(&["theme"]));
    let finds_one = search("theme", &["theme"]);
    assert!(finds_one.shows(None) && finds_one.shows(Some("")) && finds_one.shows(Some("theme")));
    assert!(!finds_one.shows(Some("stayAwake")));
    assert!(finds_one.shows_any(&[]) && finds_one.shows_any(&["stayAwake", "theme"]));
    assert!(!finds_one.shows_any(&["stayAwake", "git.autoFetch"]));
}

#[test]
fn mcp_tools() {
    let categories = McpToolCategory::ALL.map(|category| {
        (
            category.as_str(),
            category.label().show(),
            category.starts_closed(),
        )
    });
    let tools: Vec<Value> = MCP_TOOL_MANIFEST
        .iter()
        .map(|tool| {
            json!([
                tool.name,
                tool.label,
                tool.blurb,
                tool.category.as_str(),
                mcp_tool_docs_url(tool.name)
            ])
        })
        .collect();
    // 0.74.0 does not have these tools, or says something else of them.
    let newer = load("newer/mcp-tool");
    for case in &newer {
        let name: String = case.argument(0);
        let tool = tools.iter().find(|tool| tool[0] == json!(name));
        case.assert_returns(tool.expect("a tool of the list"));
    }
    let is_newer = |tool: &Value| {
        let mut newer = newer.iter();
        newer.any(|case| json!(case.argument::<String>(0)) == tool[0])
    };
    let original = only("mcp-tools").returned().expect("an answer");
    let original = original.as_array().expect("a list");
    assert_eq!(original[0], json!(MCP_SERVER_DOCS_URL));
    assert_eq!(original[1], json!(categories));
    let recorded = original[2].as_array().expect("the tools");
    let is_recorded = |tool: &Value| recorded.iter().any(|known| known[0] == tool[0]);
    let (known, added): (Vec<_>, Vec<_>) = tools.iter().partition(|tool| is_recorded(tool));
    assert!(added.into_iter().all(is_newer));
    assert_eq!(recorded.len(), known.len());
    for (recorded, tool) in recorded.iter().zip(known) {
        assert_eq!(recorded[0], tool[0], "the order");
        assert!(is_newer(tool) || recorded == tool, "{tool}");
    }
}

/// The recording has only what the function reads.
fn project(value: &Value) -> Shared<Project> {
    let mut whole = json!({
        "github_url": null, "default_agent": "claude", "default_model": null, "default_effort": null,
        "group_id": null, "position": 0, "last_opened": "", "created_at": "",
    });
    let members = whole.as_object_mut().expect("an object");
    members.extend(value.as_object().expect("a project").clone());
    Shared::new(serde_json::from_value(whole).expect("a project"))
}

#[test]
fn settings_project() {
    for case in load("settings-project") {
        let path: Option<String> = case.argument(0);
        let current: Option<Value> = case.argument(1);
        let projects: Vec<Value> = case.argument(2);
        let current = current.as_ref().map(project);
        let projects: Vec<Shared<Project>> = projects.iter().map(project).collect();
        let found = resolve_settings_project(path.as_deref(), current.as_ref(), &projects);
        case.assert_returns(&found.map(|project| project.name.clone()));
    }
}

#[test]
fn path_list() {
    for case in load("path-list") {
        case.assert_returns(&split_path_list(&case.argument::<String>(0)));
    }
}

#[test]
fn copy_names() {
    for case in load("copy-name") {
        let (base, taken, suffix): (String, Vec<String>, String) =
            (case.argument(0), case.argument(1), case.argument(2));
        case.assert_returns(&copy_name(&base, &taken, &suffix));
    }
}

proptest! {
    /// What the field shows after a save reads as the same list.
    #[test]
    fn a_path_list_survives_its_field(paths in prop::collection::vec("[a-z.*]{1,5}(\\{[a-z]{1,2},[a-z]{1,2}\\})?", 0..5)) {
        prop_assert_eq!(split_path_list(&paths.join(", ")), paths);
    }

    #[test]
    fn a_copy_never_takes_a_name_that_is_used(base in "[A-Za-z][A-Za-z ]{0,90}", count in 0_usize..5) {
        let mut taken: Vec<String> = Vec::new();
        for _ in 0..count {
            let name = copy_name(&base, &taken, "copy");
            prop_assert!(!taken.contains(&name));
            prop_assert!(name.encode_utf16().count() <= 80);
            taken.push(name);
        }
    }
}
