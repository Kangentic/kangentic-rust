//! Branches, worktrees, the Stop script and pull requests: `GitTab.tsx`.

use dioxus::prelude::*;
use kangentic_artifact_viewer::bridge::messages::board_config::{
    SetDefaultBaseBranch, SetStopScript,
};
use kangentic_artifact_viewer::bridge::messages::config::Get;
use kangentic_i18n::t;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_domain::js;
use kangentic_shared_types::AppConfig;
use kangentic_ui_backlog::asking::{Show as _, ask, go_on};
use kangentic_ui_dialogs::branch_picker::{BranchPicker, BranchPickerVariant};
use kangentic_ui_kit::icon::{CIRCLE_STOP, GIT_BRANCH, GIT_FORK, GIT_PULL_REQUEST};
use kangentic_ui_kit::link::Core;
use kangentic_ui_kit::use_core;
use kangentic_ui_settings_panel::app::use_stats_accounts_app;
use kangentic_ui_settings_panel::settings::setting_scope::{SettingScope, use_scoped_update};
use kangentic_ui_settings_panel::settings::settings_card::{
    CardRow, CardToggleRow, SettingTag, SettingsCard,
};
use kangentic_ui_settings_panel::settings::shared::SettingTextInput;
use kangentic_ui_settings_panel::settings::split_path_list::split_path_list;
use kangentic_ui_settings_panel::settings::use_settings_project::use_settings_project;
use kangentic_ui_stores::Shared;
use kangentic_ui_stores_board::screen::{Life, use_effect_on};

use crate::tile::{change, glyph, ids, saves, tile};
use crate::toast::failure_toast;

/// A project's Stop script, as the main process has it.
#[derive(Debug, Clone, PartialEq)]
struct Loaded {
    project_id: String,
    script: String,
}

async fn load(core: &Core, project_id: String) -> Result<Loaded, CaughtError> {
    let asked = Get {
        project_id: Some(project_id.clone()),
    };
    let config = ask(core, asked).await?;
    Ok(Loaded {
        project_id,
        script: config.git.stop_script.unwrap_or_default(),
    })
}

/// Its own setting on this computer, which is not in the settings the panel has.
#[component]
fn StopScriptRow() -> Element {
    let core = use_core();
    let toasts = use_stats_accounts_app().toasts.clone();
    let project_id = use_settings_project().map(|project| project.id.clone());
    let mut loaded = use_signal(|| None::<Loaded>);
    use_effect_on(project_id.clone(), {
        let core = core.clone();
        move |project_id: &Option<String>| {
            let project_id = project_id.clone()?;
            let life = Life::default();
            let asked = life.clone();
            spawn(async move {
                match load(&core, project_id).await {
                    Ok(read) if !asked.is_over() => loaded.set(Some(read)),
                    Ok(_) => {}
                    Err(error) => {
                        tracing::warn!(?error, "[SETTINGS] Could not read the Stop script")
                    }
                }
            });
            Some(life.end_on_drop())
        }
    });
    let script = loaded()
        .filter(|loaded| Some(&loaded.project_id) == project_id.as_ref())
        .map(|loaded| loaded.script);
    let fields = [project_id].map(|project_id| {
        let (core, toasts) = (core.clone(), toasts.clone());
        let key = project_id.clone().unwrap_or_default();
        let commit = move |next: String| {
            let Some(project_id) = project_id.clone() else {
                return;
            };
            let (core, toasts) = (core.clone(), toasts.clone());
            drop(go_on(async move {
                let asked = SetStopScript {
                    project_id: project_id.clone(),
                    script: Some(next).filter(|next| !next.is_empty()),
                };
                let saved = match ask(&core, asked).await {
                    Ok(()) => load(&core, project_id).await,
                    Err(error) => Err(error),
                };
                match saved {
                    Ok(read) => loaded.show(Some(read)),
                    Err(error) => {
                        toasts.add_toast(failure_toast(t!("Couldn't save Stop script"), &error));
                    }
                }
            }));
        };
        rsx! {
            SettingTextInput {
                key: "{key}",
                value: script.clone().unwrap_or_default(),
                disabled: script.is_none(),
                oncommit: commit,
                placeholder: "npm run stop",
                aria_label: t!("Stop script"),
                class: "placeholder-fg-faint",
            }
        }
    });
    tile!(CardRow, "git.stopScript", { { fields.into_iter() } })
}

#[component]
pub fn GitTab(config: Shared<AppConfig>) -> Element {
    let core = use_core();
    let toasts = use_stats_accounts_app().toasts.clone();
    let update_project = use_scoped_update(SettingScope::Project);
    let git = &config.git;
    let worktrees_enabled = git.worktrees_enabled;
    let has_init_script = git
        .init_script
        .as_deref()
        .is_some_and(|script| !js::trim(script).is_empty());
    let choose_base = move |branch: String| {
        update_project.save(change("git.defaultBaseBranch", &branch));
        let (core, toasts) = (core.clone(), toasts.clone());
        drop(go_on(async move {
            if let Err(error) = ask(&core, SetDefaultBaseBranch { branch }).await {
                toasts.add_toast(failure_toast(t!("Couldn't save base branch"), &error));
            }
        }));
    };
    rsx! {
        div { class: "space-y-4",
            SettingsCard {
                icon: glyph(GIT_BRANCH),
                label: t!("Branches"),
                description: t!("Where new work starts, and how current it stays."),
                search_ids: ids(["git.defaultBaseBranch", "git.autoFetch"]),
                {tile!(CardRow, "git.defaultBaseBranch", {
                    BranchPicker {
                        variant: BranchPickerVariant::Input,
                        value: git.default_base_branch.clone(),
                        default_branch: "main",
                        onchange: choose_base,
                    }
                })}
                {tile!(CardToggleRow, "git.autoFetch", {
                    checked: git.auto_fetch,
                    onchange: saves(update_project, "git.autoFetch"),
                })}
            }
            {tile!(SettingsCard, "git.worktreesEnabled", {
                icon: glyph(GIT_FORK),
                search_ids: ids([
                    "git.autoCleanup",
                    "git.linkNodeModules",
                    "git.linkFolders",
                    "git.copyFiles",
                    "git.initScript",
                    "git.holdPromptForInitScript",
                ]),
                checked: worktrees_enabled,
                onchange: saves(update_project, "git.worktreesEnabled"),
                if worktrees_enabled {
                    {tile!(CardToggleRow, "git.autoCleanup", {
                        checked: git.auto_cleanup,
                        onchange: saves(update_project, "git.autoCleanup"),
                    })}
                    {tile!(CardToggleRow, "git.linkNodeModules", {
                        checked: git.link_node_modules,
                        onchange: saves(update_project, "git.linkNodeModules"),
                    })}
                    {tile!(CardRow, "git.linkFolders", {
                        SettingTextInput {
                            value: git.link_folders.join(", "),
                            oncommit: move |next: String| {
                                update_project.save(change("git.linkFolders", split_path_list(&next)));
                            },
                            placeholder: ".cache, data/models",
                            aria_label: t!("Folders to link into a worktree"),
                            class: "placeholder-fg-faint",
                        }
                    })}
                    {tile!(CardRow, "git.copyFiles", {
                        SettingTextInput {
                            value: git.copy_files.join(", "),
                            oncommit: move |next: String| {
                                update_project.save(change("git.copyFiles", split_path_list(&next)));
                            },
                            placeholder: ".env, config/, *.local.json",
                            aria_label: t!("Files to copy into a worktree"),
                            class: "placeholder-fg-faint",
                        }
                    })}
                    {tile!(CardRow, "git.initScript", {
                        SettingTextInput {
                            value: git.init_script.clone().unwrap_or_default(),
                            oncommit: move |next: String| {
                                let next = Some(next).filter(|next| !next.is_empty());
                                update_project.save(change("git.initScript", next));
                            },
                            placeholder: "npm install",
                            aria_label: t!("Worktree init script"),
                            class: "placeholder-fg-faint",
                        }
                    })}
                    if has_init_script {
                        {tile!(CardToggleRow, "git.holdPromptForInitScript", {
                            checked: git.hold_prompt_for_init_script,
                            onchange: saves(update_project, "git.holdPromptForInitScript"),
                        })}
                    }
                }
            })}
            SettingsCard {
                icon: glyph(CIRCLE_STOP),
                label: t!("Leftover processes"),
                description: t!("How this project stops what a task leaves running."),
                search_ids: ids(["git.stopScript"]),
                StopScriptRow {}
            }
            SettingsCard {
                icon: glyph(GIT_PULL_REQUEST),
                label: t!("Pull requests"),
                description: t!("How linked PRs are kept up to date."),
                search_ids: ids(["git.prAutoRefresh", "git.prBypassCountsAsReady"]),
                {tile!(CardToggleRow, "git.prAutoRefresh", {
                    checked: git.pr_auto_refresh,
                    onchange: saves(update_project, "git.prAutoRefresh"),
                })}
                {tile!(CardToggleRow, "git.prBypassCountsAsReady", {
                    checked: git.pr_bypass_counts_as_ready,
                    onchange: saves(update_project, "git.prBypassCountsAsReady"),
                    label_trailing: rsx! {
                        SettingTag { "GitHub" }
                    },
                })}
            }
        }
    }
}
