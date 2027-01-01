//! The git actions in a menu: `GitMenuItems.tsx`.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_domain::git::GitPushAction;
use kangentic_ui_common::controls::kebab_menu::KebabMenuItem;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{ARROW_UP, GIT_COMMIT_HORIZONTAL, GIT_PULL_REQUEST_CREATE};

use super::use_git_actions::GitActions;

/// `onclose` closes the menu, before the action starts.
#[component]
pub fn GitMenuItems(git: GitActions, onclose: EventHandler<()>) -> Element {
    let then = move |action: Callback<()>| {
        move |_: MouseEvent| {
            onclose.call(());
            action.call(());
        }
    };
    rsx! {
        if git.available.commit {
            KebabMenuItem {
                icon: rsx! {
                    Icon { icon: GIT_COMMIT_HORIZONTAL, size: 14.0 }
                },
                label: t!("Commit..."),
                onclick: then(git.open_commit),
                disabled: git.commit_disabled_reason.is_some(),
                disabled_reason: git.commit_disabled_reason,
                test_id: "kebab-git-commit",
            }
        }
        if let Some(push) = git.available.push {
            KebabMenuItem {
                icon: rsx! {
                    Icon { icon: ARROW_UP, size: 14.0 }
                },
                label: match push {
                    GitPushAction::Publish => t!("Publish branch"),
                    GitPushAction::Push => t!("Push", context: "git action"),
                },
                onclick: then(git.push),
                disabled: git.push_disabled_reason.is_some(),
                disabled_reason: git.push_disabled_reason,
                tip: git.push_tip,
                test_id: "kebab-git-push",
            }
        }
        if git.available.create_pull_request {
            KebabMenuItem {
                icon: rsx! {
                    Icon { icon: GIT_PULL_REQUEST_CREATE, size: 14.0 }
                },
                label: t!("Create pull request..."),
                onclick: then(git.open_create_pull_request),
                disabled: git.create_pull_request_disabled_reason.is_some(),
                disabled_reason: git.create_pull_request_disabled_reason,
                test_id: "kebab-git-create-pr",
            }
        }
    }
}
