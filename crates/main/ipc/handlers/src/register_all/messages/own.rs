//! The messages of this crate.

use kangentic_config::config::Values;
use kangentic_shared_types::{BoardConfigGetShortcutsResultItem, BoardProfile, Number};
use kangentic_task_detail::OwnedDetail;
use kangentic_window_api::messages;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use super::{Answers, Has, later, now, retyped};
use crate::accounts::AccountMessages;
use crate::app::Failure;
use crate::backlog::BacklogMessages;
use crate::board::BoardMessages;
use crate::browser::BrowserMessages;
use crate::command_terminals::CommandTerminals;
use crate::register_all::renderer_reports::{
    UsageCounts, track_feature_used, track_renderer_error,
};
use crate::tasks::task_detail_ownership::TaskDetails;
use crate::tasks::task_runtime_override::TaskSettings;

/// `registerAccountHandlers`
pub fn accounts(to: &mut impl Answers, part: &impl Has<AccountMessages>) {
    use messages::accounts::*;

    later(
        to,
        part,
        |part, _, _: List| async move { part.list().await },
    );
    later(to, part, |part, _, asked: StartLogin| async move {
        part.start_login(&json!(asked.request)).await
    });
    now(to, part, |part, _, asked: LoginBacklog| {
        Ok(part.login_backlog(&json!(asked.login_id)))
    });
    now(to, part, |part, _, asked: LoginInput| {
        part.login_input(&json!(asked.login_id), &json!(asked.data));
        Ok(())
    });
    now(to, part, |part, _, asked: LoginResize| {
        part.login_resize(
            &json!(asked.login_id),
            &json!(asked.cols),
            &json!(asked.rows),
        );
        Ok(())
    });
    now(to, part, |part, _, asked: CancelLogin| {
        part.cancel_login(&json!(asked.login_id));
        Ok(())
    });
    later(to, part, |part, _, asked: AddKeyFile| async move {
        part.add_key_file(&json!(asked.agent)).await
    });
    now(to, part, |part, _, asked: Remove| {
        part.remove(&json!(asked.account_id))
    });
    now(to, part, |part, _, asked: Reorder| {
        part.reorder(&json!(asked.agent), &json!(asked.ordered_ids))
    });
    later(to, part, |part, _, asked: SwitchTo| async move {
        part.switch_to(&json!(asked.account_id)).await
    });
    later(to, part, |part, _, _: RefreshUsage| async move {
        part.refresh_usage().await.map_err(Failure::from)
    });
    later(to, part, |part, _, asked: CheckPlan| async move {
        part.check_plan(&json!(asked.account_id)).await
    });
}

/// `registerTaskRuntimeOverrideHandlers`
pub fn task_settings(to: &mut impl Answers, part: &impl Has<TaskSettings>) {
    use messages::tasks::*;

    later(
        to,
        part,
        |part, page, asked: SetRuntimeOverride| async move {
            let project_id = asked.project_id.as_deref();
            part.set_runtime_override(Some(page), &asked.input, project_id)
                .await
        },
    );
}

/// `registerTransientSessionHandlers` and `registerCommandTerminalRestoreHandlers`
pub fn command_terminals(to: &mut impl Answers, part: &impl Has<CommandTerminals>) {
    use messages::sessions::*;

    later(
        to,
        part,
        |part, _, asked: ListCommandTerminalHistory| async move {
            part.history_list(&json!(asked.project_id)).await
        },
    );
    now(to, part, |part, _, asked: RenameCommandTerminalHistory| {
        let conversation = json!(asked.agent_session_id);
        part.history_rename(&json!(asked.project_id), &conversation, &json!(asked.name))
    });
    now(to, part, |part, _, asked: RemoveCommandTerminalHistory| {
        part.history_remove(&json!(asked.project_id), &json!(asked.agent_session_id))
    });
    later(
        to,
        part,
        |part, _, asked: SearchCommandTerminalHistory| async move {
            part.history_search(&json!(asked.project_id), &json!(asked.query))
                .await
        },
    );
    later(to, part, |part, _, asked: SpawnTransient| async move {
        part.spawn_transient(asked.input).await
    });
    later(
        to,
        part,
        |part, _, asked: messages::own::ReadyTransient| async move {
            part.make_ready(&asked.project_id).await;
            Ok(())
        },
    );
    now(to, part, |part, _, asked: SetTransientBranch| {
        part.set_transient_branch(&asked.session_id, &asked.branch);
        Ok(())
    });
    now(to, part, |part, _, asked: RenameTransient| {
        Ok(part.rename_transient(&json!(asked.session_id), &json!(asked.name)))
    });
    later(to, part, |part, _, asked: SendBoardPrompt| async move {
        part.send_board_prompt(&json!(asked.session_id), &json!(asked.prompt_id))
            .await
    });
    now(to, part, |part, _, asked: KillTransient| {
        let is_respawn = asked.options.and_then(|options| options.respawn);
        part.kill_transient(&asked.session_id, is_respawn.unwrap_or(false))
    });
    now(to, part, |part, _, asked: InjectSettings| {
        Ok(part.inject_settings(&asked.input))
    });
    later(
        to,
        part,
        |part, _, asked: WaitForCommandTerminalRestore| async move {
            part.restore_wait(&json!(asked.project_id)).await
        },
    );
}

/// `registerBoardHandlers`
pub fn board(to: &mut impl Answers, part: &impl Has<BoardMessages>) {
    {
        use messages::attachments::*;

        now(to, part, |part, _, asked: List| {
            part.list_attachments(&asked.task_id)
        });
        now(to, part, |part, page, asked: Add| {
            part.add_attachment(Some(page), &asked.input)
        });
        now(to, part, |part, page, asked: Remove| {
            part.remove_attachment(Some(page), &asked.id)
        });
        now(to, part, |part, _, asked: GetDataUrl| {
            part.attachment_data_url(&asked.id)
        });
        later(to, part, |part, _, asked: Open| async move {
            part.open_attachment(&asked.id).await
        });
    }
    {
        use messages::swimlanes::*;

        now(to, part, |part, _, asked: List| {
            part.list_columns(asked.project_id.as_deref())
        });
        now(to, part, |part, _, asked: Create| {
            part.create_column(asked.input, asked.project_id.as_deref())
        });
        now(to, part, |part, _, asked: Update| {
            part.update_column(asked.input, asked.project_id.as_deref())
        });
        later(to, part, |part, _, asked: Delete| async move {
            part.delete_column(&asked.id, asked.project_id.as_deref())
                .await
        });
        now(to, part, |part, _, asked: Reorder| {
            part.reorder_columns(asked.ids, asked.project_id.as_deref())
        });
    }
    {
        use messages::automations::*;

        now(to, part, |part, _, asked: List| {
            part.list_automations(asked.project_id.as_deref())
        });
        later(to, part, |part, _, asked: ReplaceForColumn| async move {
            let project_id = asked.project_id.as_deref();
            part.replace_automations(&asked.swimlane_id, &asked.rows, project_id)
                .await
        });
        now(to, part, |part, _, asked: RunsForTask| {
            part.automation_runs(&asked.task_id, asked.project_id.as_deref())
        });
        later(to, part, |part, _, asked: RunAgain| async move {
            let project_id = asked.project_id.as_deref();
            part.run_automation_again(&asked.automation_id, &asked.task_id, project_id)
                .await
        });
    }
    board_file(to, part);
}

fn read<Entry: DeserializeOwned>(entry: &Values) -> Option<Entry> {
    retyped(entry).ok()
}

/// The entries of a board's file that a window can read. The original hands on what somebody broke in the file too.
fn readable<Entry: DeserializeOwned>(entries: Vec<Values>) -> Vec<Entry> {
    entries.iter().filter_map(read).collect()
}

/// A shortcut as a window reads it. What somebody broke of it in the file is empty, so that a save, which replaces the
/// whole list, does not delete it.
fn shown(shortcut: &Values) -> Option<BoardConfigGetShortcutsResultItem> {
    let text = |name| {
        shortcut
            .get(name)
            .and_then(Value::as_str)
            .map(str::to_owned)
    };
    Some(BoardConfigGetShortcutsResultItem {
        id: text("id"),
        label: text("label").unwrap_or_default(),
        icon: text("icon"),
        command: text("command").unwrap_or_default(),
        source: serde_json::from_value(shortcut.get("source")?.clone()).ok()?,
    })
}

/// The members of a column in a profile that the window can change.
const ENTRY_MEMBERS: [&str; 10] = [
    "agentOverride",
    "modelOverride",
    "effortOverride",
    "permissionMode",
    "autoCommand",
    "autoCommandMode",
    "autoSpawn",
    "handoffContext",
    "sessionTarget",
    "sessionSpawnStrategy",
];

fn values_of(entry: impl Serialize) -> Result<Values, serde_json::Error> {
    serde_json::from_value(serde_json::to_value(entry)?)
}

/// The profiles to save, in the order of the file and with all that the window never saw. The original's window hands
/// back the objects it got, and a team commits the file, so a save moves none of its lines.
fn as_filed(
    there: Vec<Values>,
    mut asked: Vec<BoardProfile>,
) -> Result<Vec<Values>, serde_json::Error> {
    let mut saved = Vec::new();
    for filed in there {
        let Some(shown) = read::<BoardProfile>(&filed) else {
            // The window never saw it, so it did not delete it.
            saved.push(filed);
            continue;
        };
        if let Some(place) = asked.iter().position(|profile| profile.id == shown.id) {
            saved.push(changed(filed, &shown, asked.remove(place))?);
        }
    }
    for profile in asked {
        saved.push(values_of(profile)?);
    }
    Ok(saved)
}

/// The profile of the file with what is new in `asked`. `shown` is what the window got of it.
fn changed(
    mut filed: Values,
    shown: &BoardProfile,
    asked: BoardProfile,
) -> Result<Values, serde_json::Error> {
    filed.insert("name".to_owned(), json!(asked.name));
    if asked.description != shown.description {
        match asked.description {
            Some(description) => filed.insert("description".to_owned(), json!(description)),
            None => filed.shift_remove("description"),
        };
    }
    let mut columns = Values::default();
    for (column, entry) in asked.columns {
        let there = filed
            .get("columns")
            .and_then(|columns| columns.get(&column));
        let entry = match there {
            Some(there) if shown.columns.get(&column) == Some(&entry) => there.clone(),
            // As `carryUnmappedEntryKeys` of the original: first what no field of the window stands for.
            _ => {
                let mut members = there
                    .and_then(Value::as_object)
                    .cloned()
                    .unwrap_or_default();
                members.retain(|name, _| !ENTRY_MEMBERS.contains(&name.as_str()));
                members.extend(values_of(entry)?);
                Value::Object(members)
            }
        };
        columns.insert(column, entry);
    }
    filed.insert("columns".to_owned(), Value::Object(columns));
    Ok(filed)
}

/// The messages of `registerBoardHandlers` about `kangentic.json`.
fn board_file(to: &mut impl Answers, part: &impl Has<BoardMessages>) {
    use messages::board_config::*;

    later(to, part, |part, _, _: Exists| async move {
        part.has_board_file().await
    });
    later(to, part, |part, _, _: Export| async move {
        part.export_board_file().await
    });
    later(to, part, |part, _, asked: Apply| async move {
        part.apply_board_file(&asked.project_id).await
    });
    now(to, part, |part, _, asked: GetLastWarnings| {
        Ok(part.last_warnings(&asked.project_id))
    });
    later(to, part, |part, _, asked: GetBoardProfiles| async move {
        Ok(readable(
            part.board_profiles(asked.project_id.as_deref()).await?,
        ))
    });
    later(to, part, |part, _, asked: SetBoardProfiles| async move {
        let profiles = asked.profiles;
        part.change_board_profiles(asked.project_id.as_deref(), move |there| {
            Ok(as_filed(there(), profiles)?)
        })
        .await
    });
    later(to, part, |part, _, _: GetShortcuts| async move {
        Ok(part.shortcuts().await?.iter().filter_map(shown).collect())
    });
    later(to, part, |part, _, asked: SetShortcuts| async move {
        part.set_shortcuts(asked.actions, asked.target).await
    });
    later(to, part, |part, _, asked: GetPrompts| async move {
        part.prompts(&json!(asked.project_path)).await
    });
    later(to, part, |part, _, asked: ApplyPromptChange| async move {
        part.apply_prompt_change(&json!(asked.project_path), &json!(asked.change))
            .await
    });
    later(
        to,
        part,
        |part, _, asked: SetDefaultBaseBranch| async move {
            part.set_default_base_branch(&asked.branch).await
        },
    );
    later(to, part, |part, _, asked: SetStopScript| async move {
        part.set_stop_script(&asked.project_id, asked.script.as_deref())
            .await
    });
}

/// `registerBacklogHandlers`
pub fn backlog(to: &mut impl Answers, part: &impl Has<BacklogMessages>) {
    {
        use messages::backlog::*;

        now(to, part, |part, _, _: List| part.list());
        now(to, part, |part, _, asked: Create| part.create(asked.input));
        now(to, part, |part, _, asked: Update| part.update(asked.input));
        now(to, part, |part, _, asked: Delete| part.delete(&asked.id));
        now(to, part, |part, _, asked: Reorder| {
            part.reorder(&asked.ids, asked.moved_id.as_deref())
        });
        now(to, part, |part, _, asked: BulkDelete| {
            part.bulk_delete(&asked.ids)
        });
        now(to, part, |part, _, asked: Promote| {
            part.promote(&asked.input)
        });
        later(to, part, |part, page, asked: Demote| async move {
            let project_id = asked.project_id.as_deref();
            part.demote(Some(page), &asked.input, project_id).await
        });
        now(to, part, |part, _, asked: RenameLabel| {
            retyped(part.rename_label(&asked.old_name, &asked.new_name)?)
        });
        now(to, part, |part, _, asked: DeleteLabel| {
            retyped(part.delete_label(&asked.name)?)
        });
        now(to, part, |part, _, asked: RemapPriorities| {
            retyped(part.remap_priorities(&asked.mapping)?)
        });
        later(to, part, |part, _, asked: ImportCheckCli| async move {
            let source = retyped(asked.source)?;
            part.check_import(&source, asked.repository.as_deref())
                .await
        });
        now(to, part, |part, _, asked: ImportGetCached| {
            retyped(part.cached_issues(&asked.input)?)
        });
        later(to, part, |part, _, asked: ImportReconcile| async move {
            retyped(part.reconcile_issues(&asked.input).await?)
        });
        later(to, part, |part, _, asked: ImportExecute| async move {
            part.import_issues(asked.input).await
        });
        now(to, part, |part, _, _: ImportSourcesList| {
            part.list_sources()
        });
        later(to, part, |part, _, asked: ImportSourcesAdd| async move {
            part.add_source(&asked.input).await
        });
        now(to, part, |part, _, asked: ImportSourcesUpdate| {
            part.update_source(&asked.input)
        });
        now(to, part, |part, _, asked: ImportSourcesRemove| {
            part.remove_source(&asked.id)
        });
    }
    {
        use messages::backlog_attachments::*;

        now(to, part, |part, _, asked: List| {
            part.list_attachments(&asked.backlog_task_id)
        });
        now(to, part, |part, _, asked: Add| {
            part.add_attachment(&asked.input)
        });
        now(to, part, |part, _, asked: Remove| {
            part.remove_attachment(&asked.id)
        });
        now(to, part, |part, _, asked: GetDataUrl| {
            part.attachment_data_url(&asked.id)
        });
        later(to, part, |part, _, asked: Open| async move {
            part.open_attachment(&asked.id).await
        });
    }
}

/// `registerBrowserHandlers`
pub fn browser(to: &mut impl Answers, part: &impl Has<BrowserMessages>) {
    use messages::browser::*;

    later(to, part, |part, _, asked: CaptureAndSend| async move {
        part.capture_and_send(json!(asked.input)).await
    });
    later(to, part, |part, _, asked: LoadAnnotations| async move {
        let project_id = asked.project_id.as_deref();
        retyped(part.load_draft(&asked.task_id, project_id).await?)
    });
    later(to, part, |part, _, asked: SaveAnnotations| async move {
        let project_id = asked.project_id.as_deref();
        part.save_draft(&asked.task_id, &json!(asked.draft), project_id)
            .await
    });
    later(
        to,
        part,
        |part, _, asked: SaveAnnotationCapture| async move {
            let project_id = asked.project_id.as_deref();
            part.save_draft_capture(&asked.task_id, &asked.png_base64, project_id)
                .await
        },
    );
    later(to, part, |part, _, asked: DiscardAnnotations| async move {
        part.discard_draft(&asked.task_id, asked.project_id.as_deref())
            .await
    });
    now(to, part, |part, _, asked: GetUrls| {
        part.urls(&asked.task_id, asked.project_id.as_deref())
    });
    now(to, part, |part, _, asked: SetTaskUrl| {
        part.set_task_url(&asked.task_id, &asked.url, asked.project_id.as_deref())
    });
    now(to, part, |part, _, asked: ClearTaskUrl| {
        part.clear_task_url(&asked.task_id, asked.project_id.as_deref())
    });
    later(to, part, |part, _, _: ClearStorage| async move {
        part.clear_storage().await
    });
    later(to, part, |part, page, asked: EnsureJar| async move {
        part.ensure_jar(page, &asked.task_id, asked.project_id.as_deref())
            .await;
        Ok(())
    });
    browser_panes(to, part);
}

/// The messages of `registerBrowserHandlers` about a pane that is open.
fn browser_panes(to: &mut impl Answers, part: &impl Has<BrowserMessages>) {
    use messages::browser::*;
    use messages::own::AgentInputArmed;

    now(to, part, |part, _, asked: RegisterPane| {
        part.register_pane(asked.input)
    });
    now(to, part, |part, page, asked: UnregisterPane| {
        part.unregister_pane(page, asked.web_contents_id);
        Ok(())
    });
    now(to, part, |part, _, asked: ClosePaneByUser| {
        part.close_pane(asked.web_contents_id);
        Ok(())
    });
    now(to, part, |part, _, asked: SetPaneVisibility| {
        part.set_pane_visibility(asked.web_contents_id, asked.visibility);
        Ok(())
    });
    now(to, part, |part, _, asked: NavigatePopOut| {
        Ok(part.navigate_pop_out(&asked.project_id, &asked.owner_key, &asked.url))
    });
    now(to, part, |part, _, asked: SetPaneWidgetSize| {
        part.set_pane_widget_size(asked.web_contents_id, asked.width, asked.height);
        Ok(())
    });
    now(to, part, |part, _, asked: GetViewportOverride| {
        Ok(part.viewport_override(asked.web_contents_id))
    });
    later(
        to,
        part,
        |part, _, asked: ClearViewportOverride| async move {
            Ok(part.clear_viewport(asked.web_contents_id).await)
        },
    );
    now(to, part, |part, _, asked: AgentInputArmed| {
        part.input_armed(asked.web_contents_id);
        Ok(())
    });
    now(to, part, |part, _, _: GetOffscreenSurfaces| {
        Ok(part.offscreen_surfaces())
    });
    now(to, part, |part, _, _: GetCrashedSurfaces| {
        Ok(part.crashed_surfaces())
    });
    now(to, part, |part, _, asked: CloseOffscreenSurface| {
        part.close_offscreen(&asked.task_id, asked.project_id.as_deref())
    });
    now(to, part, |part, _, asked: GetCommandTerminalState| {
        part.terminal_state(&asked.project_id, &asked.slot)
    });
    now(to, part, |part, _, asked: SetCommandTerminalState| {
        part.set_terminal_state(&asked.project_id, &asked.slot, &json!(asked.state))
    });
}

/// `registerTaskDetailOwnershipHandlers`
pub fn task_details(to: &mut impl Answers, part: &impl Has<TaskDetails>) {
    use messages::task_detail_ownership::*;

    now(to, part, |part, page, asked: RequestOpen| {
        let page = Number::new(f64::from(page.id));
        Ok(part.request_open(page, &asked.project_id, &asked.task_id, asked.host))
    });
    now(to, part, |part, page, asked: SyncOwned| {
        let entries = asked.entries.iter();
        let entries: Vec<_> = entries
            .map(|entry| OwnedDetail::new(&entry.project_id, &entry.task_id))
            .collect();
        part.sync_owned(Number::new(f64::from(page.id)), asked.host, &entries);
        Ok(())
    });
}

/// The three messages that `registerAllIpc` answers itself.
pub fn analytics(to: &mut impl Answers, counts: &impl Has<dyn UsageCounts>) {
    use messages::analytics::*;

    now(to, counts, |counts, _, asked: TrackRendererError| {
        let context = asked.context.map(|context| json!(context));
        track_renderer_error(counts, &json!(asked.message), context.as_ref());
        Ok(())
    });
    now(to, counts, |counts, _, asked: TrackFeatureUsed| {
        track_feature_used(counts, &json!(asked.feature));
        Ok(())
    });
    now(to, counts, |counts, _, _: GetClientId| {
        Ok(counts.client_id())
    });
}
