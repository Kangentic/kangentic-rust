//! A task's issues, and the parts of a dialog that connects a tracker.

use dioxus::prelude::*;
use kangentic_core_link::Failure;
use kangentic_shared_types::{
    Is, IssueLinkRefusal, IssueTracker, ResolveIssueLinkResult, TaskIssueLink, TaskIssueLinkChanges,
};
use kangentic_ui_backlog::connect::connect_parts::{
    ConnectChoice, ConnectChoices, ConnectError, ConnectField, ConnectFooter, ConnectFootnote,
    ConnectOpenLink, ConnectStep, ConnectStepText, ConnectSteps, ConnectWaiting,
};
use kangentic_ui_backlog::import::import_submenu::{ImportSubmenuBack, ImportSubmenuHeader};
use kangentic_ui_backlog::issue_links::issue_kebab_items::IssueKebabItems;
use kangentic_ui_backlog::issue_links::issues_field::IssuesField;
use kangentic_ui_backlog::messages::ResolveIssueLink;
use kangentic_ui_common::controls::kebab_menu::KebabMenu;
use kangentic_ui_common::messages::OpenExternal;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{GLOBE, KEY_ROUND};
use kangentic_ui_kit::link::FakeCore;

use crate::Case;

fn link(number: &str, title: Option<&str>) -> TaskIssueLink {
    TaskIssueLink {
        url: format!("https://github.com/acme/web/issues/{number}"),
        tracker: IssueTracker::Github.into(),
        issue_id: number.to_owned(),
        display_id: format!("#{number}"),
        repository: Some("acme/web".to_owned()),
        title: title.map(str::to_owned),
    }
}

fn saved() -> Vec<TaskIssueLink> {
    vec![
        link("1089", Some("The menu closes when the pointer leaves it")),
        TaskIssueLink {
            url: "https://linear.app/acme/issue/ENG-7".to_owned(),
            tracker: IssueTracker::Linear.into(),
            issue_id: "ENG-7".to_owned(),
            display_id: "ENG-7".to_owned(),
            repository: Some("acme".to_owned()),
            title: None,
        },
    ]
}

pub fn answer(fake: &FakeCore) {
    fake.answer(|_: OpenExternal| Ok(()));
    fake.answer(|asked: ResolveIssueLink| {
        let refused = |refusal| ResolveIssueLinkResult::Failed {
            ok: Is,
            refusal,
            message: String::new(),
        };
        match asked.text.trim() {
            "throw" => Err(Failure::new("Error", "The network is down")),
            "own" => Ok(refused(IssueLinkRefusal::OwnPullRequest)),
            "remote" => Ok(refused(IssueLinkRefusal::NoRemote)),
            "missing" => Ok(refused(IssueLinkRefusal::NotFound)),
            text => Ok(match text.strip_prefix('#') {
                Some(number) => ResolveIssueLinkResult::Ok {
                    ok: Is,
                    link: link(number, Some("Found")),
                },
                None => refused(IssueLinkRefusal::NotAnIssue),
            }),
        }
    });
}

#[component]
fn Editing(issue_links: Vec<TaskIssueLink>) -> Element {
    let mut changes = use_signal(TaskIssueLinkChanges::default);
    rsx! {
        IssuesField {
            task_id: "t",
            project_id: "p",
            issue_links,
            changes: changes(),
            onchange: move |edit: kangentic_ui_backlog::issue_links::issue_link_draft::IssueLinkEdit| {
                let changed = edit.apply(&changes.peek());
                changes.set(changed);
            },
        }
    }
}

#[component]
fn Kebab(issue_links: Vec<TaskIssueLink>) -> Element {
    rsx! {
        KebabMenu {
            draw: move |close: Callback<()>| rsx! {
                IssueKebabItems {
                    task_id: "t",
                    issue_links: issue_links.clone(),
                    close,
                    onlinkissue: |()| {},
                }
            },
        }
    }
}

#[component]
pub fn Issues() -> Element {
    let mut text = use_signal(String::new);
    let icon = rsx! {
        Icon { icon: KEY_ROUND, size: 14.0 }
    };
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
            icon: icon.clone(),
            label: "Token".to_owned(),
            sublabel: "Paste one".to_owned(),
            accent: false,
            test_id: "choose-token",
        },
    ];
    let steps = vec![
        ConnectStep {
            title: rsx! { "Create a token" },
            content: rsx! {
                ConnectStepText { "Do it there" }
                ConnectOpenLink { href: "https://example.com", label: "Open settings", test_id: "open" }
            },
        },
        ConnectStep {
            title: rsx! { "Paste it" },
            content: rsx! {
                ConnectField {
                    id: "token",
                    label: "Token",
                    value: text(),
                    onchange: move |value| text.set(value),
                    placeholder: "abc",
                    secret: true,
                    test_id: "token",
                }
                ConnectError { message: "It said no", test_id: "error" }
                ConnectFootnote {}
            },
        },
    ];
    rsx! {
        main { "data-gallery": "true", style: "height: 100vh; overflow-y: auto;",
            Case { name: "no-issues",
                Editing { issue_links: vec![] }
            }
            Case { name: "issues",
                Editing { issue_links: saved() }
            }
            Case { name: "kebab-one",
                Kebab { issue_links: vec![link("1089", None)] }
            }
            Case { name: "kebab-many",
                Kebab { issue_links: saved() }
            }
            Case { name: "choices",
                ConnectChoices { choices, onchoose: |_| {} }
            }
            Case { name: "steps",
                ConnectSteps { steps }
            }
            Case { name: "waiting",
                ConnectWaiting {
                    message: rsx! { "Approve it in the browser" },
                    onreopen: |()| {},
                    test_id_prefix: "jira",
                }
            }
            Case { name: "footers",
                ConnectFooter { oncancel: |()| {}, test_id_prefix: "one" }
                ConnectFooter {
                    onback: |()| {},
                    oncancel: |()| {},
                    onconnect: |()| {},
                    submitting: true,
                    test_id_prefix: "two",
                }
            }
            Case { name: "submenu",
                ImportSubmenuHeader { icon: icon.clone(), heading: "GitLab", trailing: icon }
                ImportSubmenuBack { onback: |()| {} }
            }
        }
    }
}
