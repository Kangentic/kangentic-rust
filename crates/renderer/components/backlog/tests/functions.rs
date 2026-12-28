//! The plain functions beside what the originals answered.

#![expect(
    clippy::expect_used,
    reason = "markup that does not read as expected fails its test"
)]

use dioxus::prelude::*;
use kangentic_port_fixtures::load;
use kangentic_shared_types::{ExternalIssue, ImportSource, OrUnknown, TaskIssueLinkChanges};
use kangentic_ui_backlog::import_dialog::ImportIssueRow;
use kangentic_ui_backlog::import_dialog::issues::{
    LoadedIssue, display_id, search_haystack, sort_by_created_desc,
};
use kangentic_ui_backlog::import_providers::{
    PROVIDERS, ProviderMark, get_provider_for_source, get_provider_label, get_saved_source_label,
    get_source_form_title, get_source_icon, get_source_label, get_source_type_option,
};
use kangentic_ui_backlog::import_source_label::label_from_source_text;
use kangentic_ui_backlog::issue_links::issue_link_draft::{
    draft_add_issue_link, draft_remove_issue_link, has_issue_link_changes, preview_issue_links,
};
use kangentic_ui_backlog::trello::group_boards::group_boards_by_workspace;
use kangentic_ui_backlog::view::column_widths::{
    fit_labels, label_pill_width_px, layout_labels, priority_column_width_px,
    updated_column_width_px,
};
use kangentic_ui_utils_text::text_measure::TextMeasurer;
use serde_json::{Value, json};

mod drawn;

const HERE: &str = env!("CARGO_MANIFEST_DIR");

#[test]
fn a_draft_of_issue_links_changes_as_in_the_original() {
    for case in load(HERE, "preview-issue-links") {
        let (saved, draft): (Vec<_>, TaskIssueLinkChanges) = (case.argument(0), case.argument(1));
        case.assert_returns(&preview_issue_links(&saved, &draft));
    }
    for case in load(HERE, "draft-add-issue-link") {
        let (draft, saved): (TaskIssueLinkChanges, Vec<_>) = (case.argument(0), case.argument(2));
        case.assert_returns(&draft_add_issue_link(&draft, &case.argument(1), &saved));
    }
    for case in load(HERE, "draft-remove-issue-link") {
        let (url, saved): (String, Vec<_>) = (case.argument(1), case.argument(2));
        case.assert_returns(&draft_remove_issue_link(&case.argument(0), &url, &saved));
    }
    for case in load(HERE, "has-issue-link-changes") {
        case.assert_returns(&has_issue_link_changes(&case.argument(0)));
    }
}

#[test]
fn a_new_source_is_named_after_its_link() {
    for case in load(HERE, "label-from-source-text") {
        case.assert_returns(&label_from_source_text(&case.argument::<String>(0)));
    }
}

#[test]
fn boards_stand_under_their_workspace() {
    for case in load(HERE, "group-boards-by-workspace") {
        case.assert_returns(&group_boards_by_workspace(&case.argument::<Vec<_>>(0)));
    }
}

/// Every letter is 10 pixels wide, and 15 in the medium weight, as in the original's tests. A dot is 2.25.
struct TenPixels;

impl TextMeasurer for TenPixels {
    fn body_font_family(&self) -> Option<String> {
        None
    }

    fn text_width(&self, text: &str, font: &str) -> Option<f64> {
        let is_dot = |unit: &u16| *unit == u16::from(b'.');
        let dots = u32::try_from(text.encode_utf16().filter(is_dot).count()).ok()?;
        let letters = u32::try_from(text.encode_utf16().count()).ok()? - dots;
        let letter = if font.starts_with("500 ") { 15.0 } else { 10.0 };
        Some(f64::from(letters) * letter + f64::from(dots) * 2.25)
    }
}

#[test]
fn a_column_is_as_wide_as_in_the_original() {
    for case in load(HERE, "priority-column-width") {
        let head: String = case.argument(0);
        case.assert_returns(&priority_column_width_px(
            &head,
            case.argument(1),
            &TenPixels,
        ));
    }
    for case in load(HERE, "updated-column-width") {
        let (head, samples): (String, Vec<String>) = (case.argument(0), case.argument(1));
        case.assert_returns(&updated_column_width_px(&head, &samples, &TenPixels));
    }
}

#[test]
fn as_many_labels_fit_as_in_the_original() {
    let family = "sans-serif";
    for case in load(HERE, "label-pill-width") {
        let text: String = case.argument(0);
        case.assert_returns(&label_pill_width_px(
            &text,
            case.argument(1),
            &TenPixels,
            family,
        ));
    }
    for case in load(HERE, "fit-labels") {
        let widths: Vec<f64> = case.argument(0);
        let chip =
            |hidden: usize| label_pill_width_px(&format!("+{hidden}"), false, &TenPixels, family);
        case.assert_returns(&fit_labels(&widths, case.argument(1), chip));
    }
    for case in load(HERE, "layout-labels") {
        let labels: Vec<String> = case.argument(0);
        let layout = layout_labels(
            &labels,
            &case.argument(1),
            &TenPixels,
            family,
            case.argument(2),
        );
        case.assert_returns(&layout);
    }
}

#[test]
fn an_issue_is_named_found_and_drawn_as_in_the_original() {
    for case in load(HERE, "import-issue-ids") {
        let issue: ExternalIssue = case.argument(0);
        case.assert_returns(
            &json!({ "displayId": display_id(&issue), "haystack": search_haystack(&issue) }),
        );
    }
    for case in load(HERE, "import-issue-order") {
        let issues = sort_by_created_desc(case.argument(0));
        let ids: Vec<_> = issues.into_iter().map(|issue| issue.external_id).collect();
        case.assert_returns(&ids);
    }
    for case in load(HERE, "import-issue-row") {
        let issue: ExternalIssue = case.argument(0);
        let (selected, source_task_label) = (case.argument(1), case.argument(2));
        let mut page = VirtualDom::new_with_props(
            IssueRow,
            IssueRowProps {
                issue: issue.into(),
                selected,
                source_task_label,
            },
        );
        page.rebuild_in_place();
        case.assert_returns(&drawn::drawn(&dioxus_ssr::render(&page)));
    }
}

#[component]
fn IssueRow(issue: LoadedIssue, selected: bool, source_task_label: Option<String>) -> Element {
    rsx! {
        ImportIssueRow { issue, selected, ontoggle: |_| {}, source_task_label }
    }
}

/// What an icon draws. It has to be asked for inside a page.
fn draw(icon: Element) -> Vec<String> {
    drawn::drawn(&dioxus_ssr::render_element(icon))
}

fn mark(mark: ProviderMark) -> Vec<String> {
    draw(mark.draw())
}

/// Runs `check` in a page, which a component needs for its context.
fn in_a_page(check: impl FnOnce()) {
    let dom = VirtualDom::new(VNode::empty);
    dom.in_scope(ScopeId::ROOT, check);
}

fn providers() -> Vec<Value> {
    let provider = |provider: &kangentic_ui_backlog::import_providers::Provider| {
        let source_types = provider.source_types.iter().map(|option| {
            json!({
                "value": option.value,
                "label": option.label.show(),
                "title": get_source_form_title(provider, option),
                "description": option.description.show(),
                "placeholder": option.placeholder,
                "hint": option.hint.map(|hint| hint.show()),
                "icon": option.icon.map(mark),
                "picker": option.picker.is_some(),
                "folderDialogTitle": option.folder_dialog_title.map(|title| title.show()),
                "fieldLabel": option.field_label.map(|label| label.show()),
                "itemsHaveNoState": option.items_have_no_state,
                "multiline": option.multiline,
                "named": option.named,
            })
        });
        json!({
            "id": provider.id,
            "label": provider.label.show(),
            "icon": mark(provider.icon),
            "available": provider.available,
            "comingSoon": provider.coming_soon,
            "signsIn": provider.auth.is_some(),
            "checksPastedLink": provider.auth.is_some_and(|auth| auth.checks_pasted_link),
            "reconnect": provider.auth.is_some_and(|auth| auth.reconnect),
            "sourceTypes": source_types.collect::<Vec<_>>(),
        })
    };
    PROVIDERS.iter().map(provider).collect()
}

#[test]
fn a_provider_has_the_names_marks_and_sources_of_the_original() {
    in_a_page(|| {
        for case in load(HERE, "providers") {
            case.assert_returns(&providers());
        }
        for case in load(HERE, "source-labels") {
            let text: String = case.argument(0);
            let source = OrUnknown::from_text(&text);
            case.assert_returns(&json!({
                "label": get_source_label(&source),
                "provider": get_provider_label(&text),
                "providerId": get_provider_for_source(&source).map(|provider| provider.id),
                "option": get_source_type_option(&source).map(|option| option.value),
                "icon": draw(get_source_icon(&source, None)),
                "small": draw(get_source_icon(&source, Some(13.0))),
            }));
        }
        for case in load(HERE, "saved-source-labels") {
            case.assert_returns(&get_saved_source_label(&case.argument::<ImportSource>(0)));
        }
    });
}
