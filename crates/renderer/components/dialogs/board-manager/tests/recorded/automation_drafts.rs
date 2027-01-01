//! `automation-drafts.ts`

use kangentic_shared_content::automations::manifest::{
    AutomationColumnFacts, AutomationRunnability,
};
use kangentic_shared_types::{
    AutomationTrigger, AutomationType, ColumnAutomation, Number, SwimlaneRole, TextMatchSource,
};
use kangentic_ui_board_manager::automation::automation_drafts::*;
use kangentic_ui_common::outside::{TemplateSegment, TemplateVariableTrigger};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::load;

fn ids<'drafts>(drafts: impl IntoIterator<Item = &'drafts AutomationDraft>) -> Vec<&'drafts str> {
    drafts.into_iter().map(|draft| draft.id.as_str()).collect()
}

/// The row with its config's keys sorted, for the types where the recording has them sorted.
fn sorted(row: impl serde::Serialize) -> Value {
    let mut row = serde_json::to_value(row).unwrap();
    if ["webhook", "notify", "move_to_column"].contains(&row["type"].as_str().unwrap()) {
        row["config"].as_object_mut().unwrap().sort_keys();
    }
    row
}

/// `new:` and a UUID, which are not in the recording.
fn without_id(draft: &AutomationDraft) -> Value {
    let mut members = sorted(draft);
    members.as_object_mut().unwrap().shift_remove("id");
    members
}

fn row(id: &str, name: &str, trigger: AutomationTrigger) -> AutomationDraft {
    AutomationDraft {
        id: id.to_owned(),
        name: name.to_owned(),
        r#type: AutomationType::Webhook,
        trigger,
        enabled: true,
        config: serde_json::from_value(json!({ "url": "https://example.com" })).unwrap(),
        condition: None,
        final_line: None,
        text_match_source: TextMatchSource::Agent,
        filter: None,
        max_runs: None,
    }
}

/// `five` of the recorder.
fn five() -> Vec<AutomationDraft> {
    use AutomationTrigger::{Enter, Exit, TurnEnd};
    vec![
        row("a1", "One", Enter),
        row("a2", "Two", Enter),
        row("a3", "Three", Enter),
        AutomationDraft {
            r#type: AutomationType::MoveToColumn,
            config: serde_json::from_value(json!({ "targetColumn": "Testing" })).unwrap(),
            ..row("t1", "Hand off", TurnEnd)
        },
        row("x1", "Out", Exit),
    ]
}

/// `everyRow` of the recorder.
fn every_row() -> Vec<AutomationDraft> {
    let mut rows: Vec<AutomationDraft> = Vec::new();
    for automation_type in AutomationType::ALL {
        for trigger in TRIGGERS {
            let id = format!("{} {}", automation_type.as_str(), trigger.as_str());
            rows.push(AutomationDraft {
                r#type: *automation_type,
                ..row(&id, "Ping", *trigger)
            });
        }
    }
    let with_text = |id: &str, trigger, line: &str, source| AutomationDraft {
        final_line: Some(line.to_owned()),
        text_match_source: source,
        ..row(id, "Ping", trigger)
    };
    rows.push(AutomationDraft {
        enabled: false,
        ..row("off", "Ping", AutomationTrigger::Enter)
    });
    rows.push(with_text(
        "user text",
        AutomationTrigger::TurnEnd,
        "*signed off*",
        TextMatchSource::User,
    ));
    rows.push(with_text(
        "user text on enter",
        AutomationTrigger::Enter,
        "*signed off*",
        TextMatchSource::User,
    ));
    rows.push(with_text(
        "agent text",
        AutomationTrigger::TurnEnd,
        "Done",
        TextMatchSource::Agent,
    ));
    rows
}

#[test]
fn makes_drafts_of_the_rows() {
    for case in load("drafts-by-column") {
        let automations: Vec<ColumnAutomation> = case.argument(0);
        let columns: Vec<_> = drafts_by_column(&automations)
            .into_iter()
            .map(|(column_id, drafts)| {
                let sentences: Vec<String> = drafts.iter().map(describe_draft).collect();
                (column_id, drafts, sentences)
            })
            .collect();
        case.assert_returns(&columns);
    }
}

#[test]
fn makes_a_new_row() {
    for case in load("new-automation") {
        let created = make_new_automation(case.argument(0), case.argument(1));
        case.assert_returns(&json!({
            "rest": without_id(&created),
            "isUnsaved": is_unsaved(&created),
            "hasUuid": created.id.len() == "new:".len() + 36,
        }));
    }
    let ids =
        [(); 2].map(|()| make_new_automation(AutomationType::Notify, AutomationTrigger::Enter).id);
    assert_ne!(ids[0], ids[1]);
}

#[test]
fn copies_a_row() {
    for case in load("copy-automation") {
        let taken: Vec<String> = case.argument(2);
        let copied = copy_automation(&case.argument(0), case.argument(1), &taken);
        case.assert_returns(
            &json!({ "rest": without_id(&copied), "isUnsaved": is_unsaved(&copied) }),
        );
    }
}

#[test]
fn changes_a_list() {
    let five = five();
    for case in load("automation-rows") {
        let (id, trigger): (String, AutomationTrigger) = (case.argument(0), case.argument(1));
        let over_id: Option<String> = case.argument(3);
        let moved = move_row(&five, &id, trigger, case.argument(2));
        let replaced = replace_row(&five, &row(&id, "Replaced", AutomationTrigger::Enter));
        let off = set_enabled(&five, &id, false);
        let appended = append_row(&five, row(&id, "Ping", AutomationTrigger::Enter));
        case.assert_returns(&json!({
            "moved": moved.iter().map(|row| (&row.id, row.trigger)).collect::<Vec<_>>(),
            "dropIndex": drop_index_for(&five, trigger, over_id.as_deref()),
            "group": ids(rows_for(&five, trigger)),
            "removed": ids(&remove_row(&five, &id)),
            "replaced": replaced.iter().map(|row| &row.name).collect::<Vec<_>>(),
            "off": off.iter().map(|row| row.enabled).collect::<Vec<_>>(),
            "appended": ids(&appended),
            "takenNames": [taken_names_for(&five, Some(&id)), taken_names_for(&five, None)],
        }));
    }
}

#[test]
fn finds_a_name() {
    for case in load("automation-names") {
        let (names, name): (Vec<String>, String) = (case.argument(0), case.argument(1));
        let rows: Vec<AutomationDraft> = names
            .iter()
            .enumerate()
            .map(|(index, name)| row(&format!("a{index}"), name, AutomationTrigger::Enter))
            .collect();
        let without_first = taken_names_for(&rows, Some("a0"));
        case.assert_returns(&json!({
            "conflict": find_name_conflict(names.iter().map(String::as_str), &name),
            "exceptFirst": find_name_conflict(without_first.iter().map(String::as_str), &name),
            "empty": find_empty_name(&rows).map(|row| &row.id),
        }));
    }
}

#[test]
fn says_what_runs() {
    #[derive(Deserialize)]
    struct Column {
        auto_spawn: bool,
        role: Option<SwimlaneRole>,
        #[serde(rename = "reportsTurnEnd")]
        reports_turn_end: Option<bool>,
        #[serde(rename = "reportsUserMessages")]
        reports_user_messages: Option<bool>,
    }
    let reason = |runnable: AutomationRunnability| runnable.err().map(|reason| reason.english());
    let rows = every_row();
    for case in load("automations-that-run") {
        let column: Column = case.argument(0);
        let facts = AutomationColumnFacts {
            auto_spawn: column.auto_spawn,
            role: column.role,
            reports_turn_end: column.reports_turn_end,
            reports_user_messages: column.reports_user_messages,
        };
        let picker = |trigger: &AutomationTrigger| -> Vec<_> {
            picker_types(&facts, *trigger)
                .into_iter()
                .map(|offered| (offered.automation_type, reason(offered.runnable)))
                .collect()
        };
        let running = TRIGGERS
            .iter()
            .map(|trigger| ids(runnable_rows(&rows, &facts, *trigger)));
        case.assert_returns(&json!({
            "reasons": rows.iter().map(|row| (&row.id, reason(can_run_row(row, &facts)))).collect::<Vec<_>>(),
            "counts": automation_counts(&rows),
            "runnable": runnable_automation_counts(&rows, &facts),
            "rows": running.collect::<Vec<_>>(),
            "picker": TRIGGERS.iter().map(picker).collect::<Vec<_>>(),
        }));
    }
}

#[test]
fn plans_a_save() {
    for case in load("automation-save") {
        let (originals, drafts): (AutomationDraftsByColumn, AutomationDraftsByColumn) =
            (case.argument(0), case.argument(1));
        let rows = || drafts.values().flatten();
        let plan: Vec<Value> = plan_automation_save(&originals, &drafts)
            .into_iter()
            .map(|save| {
                let rows: Vec<Value> = save.automations.iter().map(sorted).collect();
                json!({ "columnId": save.column_id, "automations": rows })
            })
            .collect();
        case.assert_returns(&json!({
            "dirty": dirty_column_ids(&originals, &drafts),
            "firstIsDirty": is_column_dirty(originals.get("lane-1"), drafts.get("lane-1")),
            "count": count_automation_changes(&originals, &drafts),
            "lines": describe_automation_changes(&originals, &drafts, |column_id| format!("Column {column_id}")),
            "plan": plan,
            "serialized": rows().map(serialize_automation).collect::<Vec<_>>(),
            "kinds": rows().map(draft_condition_kinds).collect::<Vec<_>>(),
        }));
    }
    for case in load("automation-guards") {
        let (condition, max_runs): (Option<String>, Option<Number>) =
            (case.argument(0), case.argument(1));
        case.assert_returns(&(
            normalize_draft_condition(condition.as_deref()),
            normalize_draft_max_runs(max_runs),
        ));
    }
}

#[test]
fn follows_the_columns() {
    for case in load("automation-column-renames") {
        let (drafts, renames): (AutomationDraftsByColumn, Vec<ColumnRename>) =
            (case.argument(0), case.argument(1));
        let renamed = rename_columns_in_drafts(&drafts, &renames);
        case.assert_returns(&json!({
            "rows": renamed.values().flatten().collect::<Vec<_>>(),
            "same": renamed == drafts,
        }));
    }
    let drafts = AutomationDraftsByColumn::from([
        (
            "new:1".to_owned(),
            vec![row("a1", "Ping", AutomationTrigger::Enter)],
        ),
        (
            "lane-2".to_owned(),
            vec![row("a2", "Ping", AutomationTrigger::Enter)],
        ),
    ]);
    let shown = |lists: AutomationDraftsByColumn| -> Vec<Value> {
        lists
            .iter()
            .map(|(column_id, rows)| json!([column_id, ids(rows)]))
            .collect()
    };
    for case in load("automation-column-ids") {
        let (from, to): (String, String) = (case.argument(0), case.argument(1));
        case.assert_returns(&json!({
            "remapped": shown(remap_draft_ids(&drafts, &from, &to)),
            "pruned": shown(prune_column_rows(&drafts, &from)),
        }));
    }
}

#[test]
fn edits_a_template() {
    for case in load("splice-at-range") {
        let (value, inserted): (String, String) = (case.argument(0), case.argument(3));
        let spliced = splice_at_range(&value, case.argument(1), case.argument(2), &inserted);
        case.assert_returns(&json!({ "text": spliced.text, "cursor": spliced.cursor }));
    }
    for case in load("split-template-segments") {
        let segments = split_template_segments(&case.argument::<String>(0));
        let shown = |segment: &TemplateSegment| json!({ "text": segment.text, "variable": segment.variable });
        case.assert_returns(&segments.iter().map(shown).collect::<Vec<_>>());
    }
    for case in load("template-variable-trigger") {
        let value: String = case.argument(0);
        let shown = |trigger: Option<TemplateVariableTrigger>| {
            trigger.map(|trigger| {
                json!({
                    "query": trigger.query,
                    "rangeStart": trigger.range_start,
                    "rangeEnd": trigger.range_end,
                })
            })
        };
        let carets = 0..value.encode_utf16().count() + 2;
        let mut triggers: Vec<_> = carets
            .map(|caret| shown(detect_template_variable_trigger(&value, caret, caret)))
            .collect();
        triggers.push(shown(detect_template_variable_trigger(&value, 0, 1)));
        case.assert_returns(&triggers);
    }
}

#[test]
fn reads_header_lines() {
    for case in load("header-lines") {
        let value: String = case.argument(0);
        let headers = parse_header_lines(&value);
        case.assert_returns(&json!({
            "lines": parse_line_list(&value).collect::<Vec<_>>(),
            "headers": headers.iter().collect::<Vec<_>>(),
            "text": format_header_lines(Some(&headers)),
        }));
    }
}
