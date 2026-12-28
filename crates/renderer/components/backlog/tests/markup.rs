//! What each component draws first beside what the original draws with the same props. `fixtures/record/markup.ts`
//! has the same cases by the same names.

#![expect(
    clippy::expect_used,
    clippy::panic,
    reason = "a case that does not read as expected fails its test"
)]

use std::panic::AssertUnwindSafe;
use std::rc::Rc;

use dioxus::core::NoOpMutations;
use dioxus::prelude::*;
use indexmap::IndexMap;
use kangentic_port_fixtures::load;
use kangentic_shared_types::{IssueTracker, TaskIssueLink, TaskIssueLinkChanges};
use kangentic_ui_backlog::connect::connect_parts::{
    ConnectChoice, ConnectChoices, ConnectError, ConnectField, ConnectFooter, ConnectFootnote,
    ConnectOpenLink, ConnectStep, ConnectStepText, ConnectSteps, ConnectWaiting,
};
use kangentic_ui_backlog::github_icon::GitHubIcon;
use kangentic_ui_backlog::hex_color_picker::HexColorPicker;
use kangentic_ui_backlog::import_submenu::{ImportSubmenuBack, ImportSubmenuHeader};
use kangentic_ui_backlog::issue_links::issue_kebab_items::IssueKebabItems;
use kangentic_ui_backlog::issue_links::issues_field::IssuesField;
use kangentic_ui_backlog::page_text::PageText;
use kangentic_ui_backlog::view::backlog_labels::BacklogLabels;
use kangentic_ui_common::outside::{LinkOpener, Outside, use_outside_provider};
use kangentic_ui_common::tooltip::TooltipRow;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{GLOBE, KEY_ROUND};
use kangentic_ui_kit::link::{Core, FakeCore, use_core_provider};
use kangentic_ui_utils_text::text_measure::TextMeasurer;

mod drawn;

fn icon() -> Element {
    rsx! {
        Icon { icon: KEY_ROUND, size: 14.0 }
    }
}

fn github(number: u32, title: Option<&str>) -> TaskIssueLink {
    TaskIssueLink {
        url: format!("https://github.com/acme/web/issues/{number}"),
        tracker: IssueTracker::Github.into(),
        issue_id: number.to_string(),
        display_id: format!("#{number}"),
        repository: Some("acme/web".to_owned()),
        title: title.map(str::to_owned),
    }
}

fn linear() -> TaskIssueLink {
    TaskIssueLink {
        url: "https://linear.app/acme/issue/ENG-7".to_owned(),
        tracker: IssueTracker::Linear.into(),
        issue_id: "ENG-7".to_owned(),
        display_id: "ENG-7".to_owned(),
        repository: Some("acme".to_owned()),
        title: Some("Dark \"mode\" & more".to_owned()),
    }
}

fn kebab(issue_links: Vec<TaskIssueLink>) -> Element {
    rsx! {
        IssueKebabItems { task_id: "t", issue_links, close: |()| {}, onlinkissue: |()| {} }
    }
}

fn issues(issue_links: Vec<TaskIssueLink>, changes: TaskIssueLinkChanges) -> Element {
    rsx! {
        IssuesField {
            task_id: "t",
            project_id: "p",
            issue_links,
            changes,
            onchange: |_| {},
        }
    }
}

fn field(secret: bool, value: &str) -> Element {
    rsx! {
        ConnectField {
            id: "site",
            label: "Site",
            value,
            onchange: |_| {},
            placeholder: "your-site",
            secret,
            test_id: "jira-site",
        }
    }
}

fn error(message: Option<&str>) -> Element {
    let message = message.map(str::to_owned);
    rsx! {
        ConnectError { message, test_id: "jira-error" }
    }
}

fn component(name: &str) -> Element {
    match name {
        "choices" => {
            let choices = vec![
                ConnectChoice {
                    id: "browser",
                    icon: rsx! {
                        Icon { icon: GLOBE, size: 16.0 }
                    },
                    label: "Browser".to_owned(),
                    sublabel: "Say yes there".to_owned(),
                    accent: true,
                    test_id: "choose-browser",
                },
                ConnectChoice {
                    id: "token",
                    icon: icon(),
                    label: "Token".to_owned(),
                    sublabel: "Paste one".to_owned(),
                    accent: false,
                    test_id: "choose-token",
                },
            ];
            rsx! {
                ConnectChoices { choices, onchoose: |_| {} }
            }
        }
        "steps" => {
            let steps = vec![
                ConnectStep {
                    title: rsx! { "First" },
                    content: rsx! {
                        ConnectStepText { "Do \"this\"" }
                    },
                },
                ConnectStep {
                    title: rsx! { "Second" },
                    content: rsx! { "Then that" },
                },
            ];
            rsx! {
                ConnectSteps { steps }
            }
        }
        "open link" => rsx! {
            ConnectOpenLink { href: "https://example.com", label: "Open settings", test_id: "open" }
        },
        "field" => field(false, "acme"),
        "field secret" => field(true, ""),
        "footnote" => rsx! {
            ConnectFootnote {}
        },
        "waiting" => rsx! {
            ConnectWaiting {
                message: rsx! { "Approve it in the browser" },
                onreopen: |()| {},
                test_id_prefix: "jira",
            }
        },
        "error" => error(Some("It said no")),
        "error empty" => error(Some("")),
        "error none" => error(None),
        "footer" => rsx! {
            ConnectFooter { oncancel: |()| {}, test_id_prefix: "jira" }
        },
        "footer connect" => rsx! {
            ConnectFooter {
                onback: |()| {},
                oncancel: |()| {},
                onconnect: |()| {},
                test_id_prefix: "jira",
            }
        },
        "footer disabled" => rsx! {
            ConnectFooter {
                oncancel: |()| {},
                onconnect: |()| {},
                connect_disabled: true,
                test_id_prefix: "jira",
            }
        },
        "footer submitting" => rsx! {
            ConnectFooter {
                onback: |()| {},
                oncancel: |()| {},
                onconnect: |()| {},
                submitting: true,
                test_id_prefix: "jira",
            }
        },
        "submenu header" => rsx! {
            ImportSubmenuHeader { icon: icon(), heading: "GitLab", trailing: icon() }
        },
        "submenu header bare" => rsx! {
            ImportSubmenuHeader { heading: "GitLab" }
        },
        "submenu back" => rsx! {
            ImportSubmenuBack { onback: |()| {} }
        },
        "github" => rsx! {
            GitHubIcon {}
        },
        "github small" => rsx! {
            GitHubIcon { size: 14.0 }
        },
        "issue items none" => rsx! {
            IssueKebabItems { task_id: "t", issue_links: vec![], close: |()| {} }
        },
        "issue items link" => kebab(vec![]),
        "issue items one" => kebab(vec![linear()]),
        "issue items two" => kebab(vec![github(1, None), linear()]),
        "issues empty" => issues(vec![], TaskIssueLinkChanges::default()),
        "issues saved" => issues(
            vec![github(1, None), linear()],
            TaskIssueLinkChanges::default(),
        ),
        "issues changed" => issues(
            vec![github(1, None), linear()],
            TaskIssueLinkChanges {
                add: Some(vec![github(3, Some(""))]),
                remove: Some(vec![github(1, None).url]),
            },
        ),
        other => panic!("{other} is drawn nowhere"),
    }
}

/// An app where a link opens in the default browser.
struct Plain;

impl Outside for Plain {
    fn use_link_opener(&self, _task_id: Option<&str>) -> LinkOpener {
        let row = TooltipRow {
            label: "Open in default browser".to_owned(),
            keys: vec!["Click".to_owned()],
            ..TooltipRow::default()
        };
        LinkOpener {
            rows: vec![row],
            open: use_callback(|_| {}),
        }
    }
}

#[component]
fn Shows(name: String) -> Element {
    use_outside_provider(|| Rc::new(Plain));
    use_core_provider(|| Core::new(FakeCore::default()));
    component(&name)
}

#[component]
fn Picker(color: String) -> Element {
    rsx! {
        HexColorPicker { color, onchange: |_| {}, class: "w-full" }
    }
}

/// Every letter is as wide.
struct Even;

impl TextMeasurer for Even {
    fn body_font_family(&self) -> Option<String> {
        None
    }

    fn text_width(&self, text: &str, _font: &str) -> Option<f64> {
        Some(f64::from(u32::try_from(text.len()).ok()? * 6))
    }
}

/// The labels of a row, with the color of one from the root.
#[component]
fn Labels(labels: Vec<String>) -> Element {
    let color = use_context::<Signal<&'static str>>();
    let label_colors = IndexMap::from([("bug".to_owned(), color().to_owned())]);
    rsx! {
        BacklogLabels {
            labels,
            label_colors: Rc::new(label_colors),
            font_family: "sans-serif",
            text: PageText(Rc::new(Even)),
        }
    }
}

/// React only warns of two pills with one key and draws both.
#[test]
fn a_label_a_task_has_twice_is_drawn_again() {
    let page = |color: &'static str| {
        let labels = ["bug", "web", "bug"].map(str::to_owned).to_vec();
        let mut page = VirtualDom::new_with_props(Labels, LabelsProps { labels });
        let shown = page.in_scope(ScopeId::ROOT, || Signal::new(color));
        page.provide_root_context(shown);
        page.rebuild_in_place();
        (page, shown)
    };
    let (mut changed, mut color) = page("#111111");
    let before = dioxus_ssr::render(&changed);
    changed.in_scope(ScopeId::ROOT, || color.set("#222222"));
    changed.render_immediate(&mut NoOpMutations);
    let after = dioxus_ssr::render(&changed);
    assert_ne!(before, after, "the color changed");
    assert_eq!(after, dioxus_ssr::render(&page("#222222").0));
    assert_eq!(after.matches(">bug<").count(), 2, "{after}");
}

#[test]
fn a_component_draws_what_the_original_draws() {
    assert_draws("markup", |name| {
        VirtualDom::new_with_props(Shows, ShowsProps { name })
    });
}

#[test]
fn the_color_picker_stands_where_the_original_does() {
    assert_draws("hex-color-picker", |color| {
        VirtualDom::new_with_props(Picker, PickerProps { color })
    });
}

fn assert_draws(recording: &str, page: impl Fn(String) -> VirtualDom) {
    let mut different = 0;
    for case in load(env!("CARGO_MANIFEST_DIR"), recording) {
        let mut page = page(case.argument(0));
        page.rebuild_in_place();
        let drawn = drawn::drawn(&dioxus_ssr::render(&page));
        // Every case that differs is printed, not just the first.
        let is_same = std::panic::catch_unwind(AssertUnwindSafe(|| case.assert_returns(&drawn)));
        different += usize::from(is_same.is_err());
    }
    assert_eq!(different, 0, "cases differ");
}
