//! The messages of `kangentic-ipc-task-handlers`.

use std::collections::HashSet;
use std::sync::Arc;

use jiff::Timestamp;
use kangentic_artifacts::artifacts::design_guide_store::DesignGuideStore;
use kangentic_artifacts::canvas::board_pick::PickInput;
use kangentic_artifacts::pictures::picture_size::PictureCrop;
use kangentic_error_reporting::refusal::RefusalError;
use kangentic_ipc_task_handlers::git::git_actions::GitActionMessages;
use kangentic_ipc_task_handlers::git::git_diff::{GitDiffMessages, PendingChangesQuestion};
use kangentic_ipc_task_handlers::leftover_processes::LeftoverProcessMessages;
use kangentic_ipc_task_handlers::local_artifacts::LocalArtifactMessages;
use kangentic_ipc_task_handlers::mcp_server::McpServerMessages;
use kangentic_ipc_task_handlers::mobile_bridge::MobileBridgeMessages;
use kangentic_ipc_task_handlers::monitor::MonitorMessages;
use kangentic_ipc_task_handlers::pop_out::PopOutMessages;
use kangentic_ipc_task_handlers::projects::ProjectMessages;
use kangentic_ipc_task_handlers::projects::project_paused_tasks::PausedTaskMessages;
use kangentic_ipc_task_handlers::search::{AnswerQuestion, SearchMessages};
use kangentic_ipc_task_handlers::task_move::TaskMover;
use kangentic_shared_types::{ArtifactPublishing, Number};
use kangentic_window_api::messages;
use serde_json::json;

use super::{Answers, Has, later, now, retyped};
use crate::app::Failure;
use crate::project_boards::ProjectBoardMessages;

/// `registerProjectHandlers`
pub fn projects(to: &mut impl Answers, part: &impl Has<ProjectMessages>) {
    use messages::projects::*;

    now(to, part, |part, _, _: List| Ok(part.list()));
    later(to, part, |part, _, asked: Create| async move {
        part.create(&asked.input).await
    });
    later(to, part, |part, _, asked: Delete| async move {
        part.delete(&asked.id).await
    });
    now(to, part, |part, _, asked: Open| part.open(&asked.id));
    now(to, part, |part, _, _: GetCurrent| Ok(part.current()));
    later(to, part, |part, _, asked: OpenByPath| async move {
        part.open_by_path(&asked.path, asked.overrides.as_ref())
            .await
    });
    later(to, part, |part, _, asked: ProbePath| async move {
        part.probe_path(&asked.path).await
    });
    later(to, part, |part, _, asked: EnsureGit| async move {
        Ok(part.ensure_git(&asked.path).await)
    });
    later(to, part, |part, _, asked: SearchEntries| async move {
        part.search_entries(&asked.input).await
    });
    now(to, part, |part, _, asked: Rename| {
        part.rename(&asked.id, &asked.name)
    });
    now(to, part, |part, _, asked: SetDefaultAgent| {
        part.set_default_agent(&asked.id, &asked.agent_name)
    });
    now(to, part, |part, _, asked: SetDefaultModel| {
        part.set_default_model(&asked.id, asked.model.as_deref())
    });
    now(to, part, |part, _, asked: SetDefaultEffort| {
        part.set_default_effort(&asked.id, asked.effort.as_deref())
    });
    now(to, part, |part, _, asked: Reorder| part.reorder(&asked.ids));
    now(to, part, |part, _, asked: SetGroup| {
        part.set_group(&asked.project_id, asked.group_id.as_deref())
    });
    later(to, part, |part, _, asked: Relocate| async move {
        let options = asked.options.unwrap_or_default();
        part.relocate(&asked.id, &asked.new_path, options).await
    });
    project_groups(to, part);
}

/// The messages of `registerProjectHandlers` about the groups of the sidebar.
fn project_groups(to: &mut impl Answers, part: &impl Has<ProjectMessages>) {
    use messages::project_groups::*;

    now(to, part, |part, _, _: List| Ok(part.groups()));
    now(to, part, |part, _, asked: Create| {
        part.create_group(&asked.input.name)
    });
    now(to, part, |part, _, asked: Update| {
        part.update_group(&asked.id, &asked.name)
    });
    now(to, part, |part, _, asked: Delete| {
        part.delete_group(&asked.id)
    });
    now(to, part, |part, _, asked: Reorder| {
        part.reorder_groups(&asked.ids)
    });
    now(to, part, |part, _, asked: SetCollapsed| {
        part.set_group_collapsed(&asked.id, asked.collapsed)
    });
}

/// `registerProjectPausedTasksHandlers`
pub fn paused_tasks(to: &mut impl Answers, part: &impl Has<PausedTaskMessages>) {
    now(to, part, |part, _, _: messages::projects::PausedTasks| {
        Ok(part.paused_tasks())
    });
}

/// The boards of the projects in the sidebar.
pub fn project_boards(to: &mut impl Answers, part: &impl Has<ProjectBoardMessages>) {
    use messages::project_boards::*;

    later(to, part, |part, page, _: List| async move {
        part.list(page).await
    });
    later(to, part, |part, _, asked: Create| async move {
        part.create(&asked.project_id, asked.input).await
    });
    later(to, part, |part, _, asked: Rename| async move {
        part.rename(&asked.project_id, asked.board_id, asked.name)
            .await
    });
    later(to, part, |part, _, asked: Reorder| async move {
        part.reorder(&asked.project_id, asked.board_ids).await
    });
    later(to, part, |part, _, asked: Delete| async move {
        part.delete(&asked.project_id, &asked.board_id).await
    });
}

/// `registerTaskMoveHandlers`
pub fn task_moves(to: &mut impl Answers, part: &impl Has<TaskMover>) {
    use messages::tasks::*;

    later(to, part, |part, page, asked: Move| async move {
        let project_id = asked.project_id.as_deref();
        part.move_from_page(Some(page), asked.input, project_id)
            .await
    });
    now(to, part, |part, _, _: GetSpawnProgress| {
        Ok(part.spawn_progress())
    });
    now(to, part, |part, _, asked: TakeConversationExpired| {
        Ok(part.take_conversation_expired(Some(&asked.project_id)))
    });
}

/// `registerGitDiffHandlers`
pub fn git_diff(to: &mut impl Answers, part: &impl Has<GitDiffMessages>) {
    use messages::git::*;

    later(to, part, |part, _, asked: DiffFiles| async move {
        part.diff_files(&asked.input).await
    });
    later(to, part, |part, _, asked: FileContent| async move {
        part.file_content(&asked.input).await
    });
    later(to, part, |part, _, asked: FileImage| async move {
        part.file_image(&asked.input).await
    });
    now(to, part, |part, page, asked: SubscribeDiff| {
        part.subscribe(page.id, &asked.worktree_path);
        Ok(())
    });
    now(to, part, |part, page, asked: UnsubscribeDiff| {
        part.unsubscribe(page.id, &asked.worktree_path);
        Ok(())
    });
    later(to, part, |part, _, asked: CheckPendingChanges| async move {
        let question: PendingChangesQuestion = retyped(asked.input)?;
        part.check_pending_changes(&question).await
    });
    later(to, part, |part, _, asked: PrefetchRemotes| async move {
        part.prefetch_remotes(&json!(asked.check_path)).await;
        Ok(())
    });
    later(
        to,
        part,
        |part, _, asked: messages::own::ReadyBaseBranch| async move {
            part.ready_base_branch(&asked.project_id, asked.task_id.as_deref())
                .await
        },
    );
    later(to, part, |part, _, asked: BranchSummary| async move {
        part.branch_summary(&asked.input)
            .await
            .map_err(Failure::from)
    });
    later(to, part, |part, _, asked: WorkState| async move {
        part.work_state(&asked.input).await.map_err(Failure::from)
    });
    later(to, part, |part, _, asked: PrSignInsMissing| async move {
        Ok(part.pr_sign_ins_missing(&json!(asked.pr_urls)).await)
    });
    later(to, part, |part, _, asked: WorktreeHead| async move {
        Ok(part.worktree_head(&asked.input).await)
    });
    later(to, part, |part, _, asked: CommitGraph| async move {
        Ok(part.commit_graph(&asked.input).await)
    });
    later(to, part, |part, _, asked: TaskChanges| async move {
        part.task_changes(&asked.input).await
    });
    later(to, part, |part, _, asked: FileHistory| async move {
        Ok(part.file_history(&asked.input).await)
    });
    later(to, part, |part, _, asked: Blame| async move {
        Ok(part.blame(&asked.input).await)
    });
}

/// `registerGitActionHandlers`
pub fn git_actions(to: &mut impl Answers, part: &impl Has<GitActionMessages>) {
    use messages::git::*;

    later(to, part, |part, page, asked: Commit| async move {
        let project_id = asked.project_id.as_deref();
        let done = part
            .commit(page, asked.target, &asked.input, project_id)
            .await;
        done.map_err(Failure::from)
    });
    later(to, part, |part, page, asked: Push| async move {
        let done = part
            .push(page, asked.target, asked.project_id.as_deref())
            .await;
        done.map_err(Failure::from)
    });
    later(to, part, |part, page, asked: PullPullRequest| async move {
        let project_id = asked.project_id.as_deref();
        let done = part.pull_pull_request(page, asked.target, project_id).await;
        done.map_err(Failure::from)
    });
    later(
        to,
        part,
        |part, page, asked: CreatePullRequest| async move {
            let project_id = asked.project_id.as_deref();
            let done = part
                .create_pull_request(page, asked.target, &asked.input, project_id)
                .await;
            done.map_err(Failure::from)
        },
    );
    later(to, part, |part, _, asked: StageFiles| async move {
        let done = part
            .stage_files(asked.target, &asked.input, asked.project_id.as_deref())
            .await;
        done.map_err(Failure::from)
    });
    later(to, part, |part, _, asked: FileSnapshot| async move {
        let done = part
            .file_snapshot(asked.target, &asked.path, asked.project_id.as_deref())
            .await;
        done.map_err(Failure::from)
    });
    later(to, part, |part, _, asked: DiscardFile| async move {
        let done = part
            .discard_file(asked.target, &asked.input, asked.project_id.as_deref())
            .await;
        done.map_err(Failure::from)
    });
    later(to, part, |part, _, asked: DraftText| async move {
        let done = part
            .draft_text(asked.target, &asked.input, asked.project_id.as_deref())
            .await;
        done.map_err(Failure::from)
    });
}

/// `registerSearchHandlers`
pub fn search(to: &mut impl Answers, part: &impl Has<SearchMessages>) {
    use messages::knowledge_graph::*;
    use messages::search::Everything;

    later(to, part, |part, _, asked: Everything| async move {
        part.everything(&asked.input).await.map_err(Failure::from)
    });
    later(to, part, |part, _, _: GetStatus| async move {
        Ok(part.status().await)
    });
    now(to, part, |part, _, asked: Prewarm| {
        part.prewarm(asked.chat).map_err(Failure::from)
    });
    now(to, part, |part, _, asked: EndChat| {
        part.end_chat(&asked.chat_id);
        Ok(())
    });
    later(to, part, |part, _, _: RebuildPlan| async move {
        part.rebuild_plan().await.map_err(Failure::from)
    });
    later(to, part, |part, _, _: RebuildIndex| async move {
        part.rebuild_index().await.map_err(Failure::from)
    });
    later(to, part, |part, _, asked: TaskSummary| async move {
        let summary = part.task_summary(&asked.project_id, &asked.task_id).await;
        summary.map_err(Failure::from)
    });
    later(to, part, |part, _, asked: GraphSnapshot| async move {
        let known = asked.known_projection_key.as_deref();
        part.snapshot(asked.project_id, known)
            .await
            .map_err(Failure::from)
    });
    later(to, part, |part, _, _: GraphProjects| async move {
        part.projects().await.map_err(Failure::from)
    });
    later(to, part, |part, _, asked: RefreshGraph| async move {
        part.refresh(asked.project_id).await.map_err(Failure::from)
    });
    later(to, part, |part, _, asked: AnswerFromGraph| async move {
        let question = AnswerQuestion {
            question: asked.question,
            project_id: asked.project_id,
            granularity: asked.granularity.map(retyped).transpose()?,
            request_id: asked.request_id.unwrap_or_default(),
            context: asked.context.unwrap_or_default(),
        };
        Ok(part.answer(question).await)
    });
}

/// `registerLocalArtifactHandlers`, for the artifacts of a task.
pub fn artifacts(to: &mut impl Answers, part: &impl Has<LocalArtifactMessages>) {
    use messages::local_artifacts::*;

    later(to, part, |part, _, asked: List| async move {
        part.list(&asked.task_id, &asked.project_id)
            .await
            .map_err(Failure::from)
    });
    later(to, part, |part, _, asked: Urls| async move {
        let urls = part
            .urls(&asked.task_id, &asked.artifact_id, &asked.project_id)
            .await;
        urls.map_err(Failure::from)
    });
    later(to, part, |part, _, asked: DeleteVersion| async move {
        let (task, artifact) = (&asked.task_id, &asked.artifact_id);
        let deleted = part
            .delete_version(task, artifact, asked.version, &asked.project_id)
            .await;
        deleted.map_err(Failure::from)
    });
    later(
        to,
        part,
        |part, _, asked: DeletePreviousVersions| async move {
            let (task, artifact) = (&asked.task_id, &asked.artifact_id);
            let deleted = part
                .delete_previous_versions(task, artifact, asked.version, &asked.project_id)
                .await;
            deleted.map_err(Failure::from)
        },
    );
    later(to, part, |part, _, asked: Delete| async move {
        let deleted = part
            .delete(&asked.task_id, &asked.artifact_id, &asked.project_id)
            .await;
        deleted.map_err(Failure::from)
    });
    later(to, part, |part, _, asked: NewCanvas| async move {
        let canvas = part.new_canvas(&asked.task_id, &asked.project_id).await;
        canvas.map_err(Failure::from)
    });
    later(to, part, |part, _, asked: Still| async move {
        let (task, artifact) = (&asked.task_id, &asked.artifact_id);
        let still = part
            .still(task, artifact, &asked.project_id, asked.version.as_ref())
            .await;
        Ok(still?.map(|still| still.to_string()))
    });
    later(to, part, |part, _, asked: CopyPicture| async move {
        let crop = asked.crop.map(|crop| PictureCrop {
            x: crop.x.get(),
            y: crop.y.get(),
            width: crop.width.get(),
            height: crop.height.get(),
        });
        let (task, artifact) = (&asked.task_id, &asked.artifact_id);
        let copied = part
            .copy_picture(
                task,
                artifact,
                &asked.project_id,
                &asked.version,
                asked.board,
                crop,
            )
            .await;
        copied.map_err(Failure::from)
    });
    later(to, part, |part, _, asked: Send| async move {
        let sent = part
            .send(&asked.task_id, json!(asked.input), &asked.project_id)
            .await;
        sent.map_err(Failure::from)
    });
    later(to, part, |part, _, asked: Publish| async move {
        let (task, artifact) = (&asked.task_id, &asked.artifact_id);
        let published = part
            .publish(task, artifact, asked.version, &asked.project_id)
            .await;
        published.map_err(Failure::from)
    });
    now(to, part, |part, _, asked: Publishing| {
        let now = part
            .publishing(&asked.task_id, &asked.project_id)?
            .into_iter();
        let now = now.map(|publishing| ArtifactPublishing {
            artifact_id: publishing.artifact_id,
            version: publishing.version,
        });
        Ok(now.collect())
    });
    now(to, part, |part, _, asked: WarmAgent| {
        part.warm_agent(&asked.task_id, &asked.project_id)
            .map_err(Failure::from)
    });
    artifact_views(to, part);
}

/// The messages of `registerLocalArtifactHandlers` about originals, and about what a window shows.
fn artifact_views(to: &mut impl Answers, part: &impl Has<LocalArtifactMessages>) {
    use messages::local_artifacts::*;

    later(to, part, |part, page, asked: ImportFile| async move {
        let (task, project) = (&asked.task_id, &asked.project_id);
        let imported = part.import_file(page.id, task, &asked.input, project).await;
        imported.map_err(Failure::from)
    });
    now(to, part, |part, _, asked: CancelImport| {
        part.cancel_import(&asked.import_id, &asked.project_id);
        Ok(())
    });
    later(to, part, |part, _, asked: SnapshotOriginal| async move {
        let copy = part
            .snapshot_original(&asked.task_id, &asked.url, &asked.project_id)
            .await;
        copy.map_err(Failure::from)
    });
    later(to, part, |part, _, asked: RetakeOriginal| async move {
        let (task, artifact) = (&asked.task_id, &asked.artifact_id);
        let taken = part
            .retake_original(task, artifact, &asked.project_id)
            .await;
        taken.map_err(Failure::from)
    });
    now(to, part, |part, page, asked: MarkLiveLinkGuest| {
        let guest = page_id(asked.web_contents_id)?;
        part.live_link_guest(page.id, guest).map_err(Failure::from)
    });
    later(to, part, |part, page, asked: PickElement| async move {
        let input = PickInput {
            page_id: json!(asked.web_contents_id),
            frame_url: json!(asked.frame_url),
            x: json!(asked.x),
            y: json!(asked.y),
            width: json!(asked.width),
            height: json!(asked.height),
        };
        part.pick_element(page.id, &input)
            .await
            .map_err(Failure::from)
    });
    now(to, part, |part, page, asked: ShowPublishButtons| {
        part.show_publish_buttons(page.id, asked.keys);
        Ok(())
    });
    now(to, part, |part, _, _: OpenSettings| {
        part.open_settings();
        Ok(())
    });
}

/// The id of a page that a screen names. No page has a whole number that is none of these.
fn page_id(asked: Number) -> Result<u32, RefusalError> {
    let is_whole = asked.get().fract() == 0.0;
    retyped(asked).map_err(|_| {
        RefusalError::new(if is_whole {
            "That page is not in this window."
        } else {
            "That is not a page."
        })
    })
}

/// The message of `registerLocalArtifactHandlers` that goes to the guide itself. `clock` is `new Date()`.
pub fn design_guide(
    to: &mut impl Answers,
    guide: &impl Has<Arc<DesignGuideStore>>,
    clock: impl Fn() -> Timestamp + 'static,
) {
    now(
        to,
        guide,
        move |guide, _, asked: messages::local_artifacts::SaveDesignGuide| {
            guide
                .save_edited(&json!(asked.edit), clock())
                .map_err(Failure::from)
        },
    );
}

/// `registerMonitorHandlers`
pub fn monitor(to: &mut impl Answers, part: &impl Has<MonitorMessages>) {
    use messages::monitor::*;

    later(to, part, |part, _, _: GetSnapshot| async move {
        Ok(part.snapshot().await)
    });
    later(to, part, |part, page, _: Subscribe| async move {
        Ok(part.subscribe(page.id).await)
    });
    now(to, part, |part, page, _: Unsubscribe| {
        part.unsubscribe(page.id);
        Ok(())
    });
    now(to, part, |part, _, asked: RevealTask| {
        part.reveal_task(&asked.project_id, &asked.task_id);
        Ok(())
    });
    now(to, part, |part, _, asked: GetTaskDetail| {
        part.task_detail(&asked.project_id, &asked.task_id)
    });
    now(to, part, |part, page, asked: SetPeekSubscribed| {
        let sessions = asked.session_ids.map(HashSet::from_iter);
        part.set_peek_subscribed(page.id, asked.subscribed, sessions);
        Ok(())
    });
}

/// `registerPopOutHandlers`
pub fn pop_outs(to: &mut impl Answers, part: &impl Has<PopOutMessages>) {
    use messages::pop_out::*;

    now(to, part, |part, page, asked: Open| {
        part.open(page.id, asked.descriptor, asked.seed)
    });
    now(to, part, |part, _, asked: Close| {
        part.close(&asked.descriptor);
        Ok(())
    });
    now(to, part, |part, page, asked: Focus| {
        Ok(part.focus(page.id, &asked.descriptor))
    });
    now(to, part, |part, _, asked: IsOpen| {
        Ok(part.is_open(&asked.descriptor))
    });
    now(to, part, |part, _, _: ListOpen| Ok(part.list_open()));
    later(to, part, |part, page, _: AwaitAdoption| async move {
        Ok(part.adopt(page.id).await)
    });
    now(to, part, |part, page, asked: SetPrewarmDemand| {
        part.prewarm(page.id, asked.kind, asked.wanted);
        Ok(())
    });
}

/// `registerMcpServerHandlers`
pub fn mcp_server(to: &mut impl Answers, part: &impl Has<McpServerMessages>) {
    later(
        to,
        part,
        |part, _, asked: messages::mcp_server::CheckConnection| async move {
            let is_explicit = asked.options.and_then(|options| options.explicit);
            Ok(part.check_connection(is_explicit.unwrap_or(false)).await)
        },
    );
}

/// `registerLeftoverProcessHandlers`
pub fn leftover_processes(to: &mut impl Answers, part: &impl Has<LeftoverProcessMessages>) {
    use messages::leftover_processes::*;

    later(to, part, |part, _, asked: Stop| async move {
        Ok(part.stop(&json!(asked.process_id)).await)
    });
    later(to, part, |part, _, asked: Check| async move {
        Ok(part.check(&json!(asked.process_ids)).await)
    });
}

/// `registerMobileBridgeHandlers`
pub fn phone_settings(to: &mut impl Answers, part: &impl Has<MobileBridgeMessages>) {
    use messages::mobile::*;

    later(to, part, |part, _, _: GetStatus| async move {
        part.status().await
    });
    later(to, part, |part, _, _: StartPairing| async move {
        part.service.start_pairing().await
    });
    now(to, part, |part, _, _: CancelPairing| {
        part.service.cancel_pairing()
    });
    later(to, part, |part, _, _: ListDevices| async move {
        part.devices().await
    });
    now(to, part, |part, _, asked: RevokeDevice| {
        part.service.revoke_device(&asked.device_id)
    });
    now(to, part, |part, _, asked: RenameDevice| {
        part.service
            .rename_device(&asked.device_id, &asked.display_name)
    });
    now(to, part, |part, _, asked: SetDeviceCapabilities| {
        let capabilities: Vec<_> = retyped(asked.capabilities)?;
        part.service
            .set_device_capabilities(&asked.device_id, &capabilities)
    });
    later(to, part, |part, _, asked: TestRelay| async move {
        Ok(part.test_relay(&asked.relay_url).await)
    });
    now(to, part, |part, _, _: GetTerminalStreams| {
        Ok(part.service.streamed_terminals())
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `IPC.ARTIFACTS_LIVE_LINK_GUEST` takes any whole number, and then finds no such page.
    #[test]
    fn a_page_has_a_whole_number() {
        let refused = |number| page_id(Number::new(number)).unwrap_err().to_string();
        assert_eq!(page_id(Number::new(3.0)).unwrap(), 3);
        assert_eq!(refused(-1.0), "That page is not in this window.");
        assert_eq!(refused(4_294_967_296.0), "That page is not in this window.");
        assert_eq!(refused(1.5), "That is not a page.");
    }
}
