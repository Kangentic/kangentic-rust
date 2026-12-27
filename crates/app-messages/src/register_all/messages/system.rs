//! `registerSystemHandlers`, one function for each of its parts, and the conversations and the usage numbers.
//!
//! The original registers all of the system at once. Some of it belongs to the window's own program here, such as the
//! dialogs and the clipboard, so each part can start by itself.

use kangentic_app_config::config::{Values, app_config};
use kangentic_app_messages_sessions::system::agent_commands::AgentCommandMessages;
use kangentic_app_messages_sessions::system::agents::AgentMessages;
use kangentic_app_messages_sessions::system::clipboard::ClipboardMessages;
use kangentic_app_messages_sessions::system::dialogs::DialogMessages;
use kangentic_app_messages_sessions::system::git::GitMessages;
use kangentic_app_messages_sessions::system::handoffs::HandoffMessages;
use kangentic_app_messages_sessions::system::notifications::NotificationMessages;
use kangentic_app_messages_sessions::system::settings::SettingsMessages;
use kangentic_app_messages_sessions::system::shell::ShellMessages;
use kangentic_app_messages_sessions::system::windows::WindowMessages;
use kangentic_app_messages_sessions::transcripts::TranscriptMessages;
use kangentic_app_messages_sessions::usage_stats::UsageStatsMessages;
use kangentic_artifact_viewer::bridge::messages;
use kangentic_shared_types::{Bytes, ConfigPatch, Number};
use serde::de::DeserializeOwned;
use serde_json::{from_str, json};

use crate::app::Failure;

use super::{Answers, Has, later, now, retyped};

/// An answer of the worker, which can be megabytes. The thread that has every other message goes on meanwhile.
async fn parsed<Answer: DeserializeOwned + Send + 'static>(text: String) -> Result<Answer, Failure> {
    let parsing = tokio::task::spawn_blocking(move || from_str(&text));
    Ok(parsing.await??)
}

/// `registerTranscriptHandlers`
pub fn transcripts(to: &mut impl Answers, part: &impl Has<TranscriptMessages>) {
    use messages::transcripts::*;

    later(to, part, |part, _, asked: Get| async move {
        parsed(part.get(&asked.input).await?).await
    });
    later(to, part, |part, _, asked: Page| async move {
        parsed(part.page(&json!(asked.input)).await?).await
    });
    later(to, part, |part, _, asked: Locate| async move {
        parsed(part.locate(&json!(asked.input)).await?).await
    });
    later(to, part, |part, _, asked: Timeline| async move {
        Ok(part.timeline(&json!(asked.input)).await)
    });
    now(to, part, |part, _, asked: ListSessions| {
        part.sessions_of(&asked.task_id, asked.project_id.as_deref())
    });
}

/// `registerUsageStatsHandlers`
pub fn usage_stats(to: &mut impl Answers, part: &impl Has<UsageStatsMessages>) {
    use messages::usage::*;

    later(to, part, |part, _, asked: GetDashboardStats| async move {
        part.dashboard_stats(asked.scope, asked.period, asked.drill, asked.custom_window)
            .await
    });
}

/// The settings, and the keys that reach the app from outside it.
pub fn settings(to: &mut impl Answers, part: &impl Has<SettingsMessages>) {
    use messages::config::*;

    let patch = |overrides: Option<Values>| overrides.map(ConfigPatch);
    later(to, part, |part, _, asked: Get| async move {
        let settings = part.get(asked.project_id.as_deref()).await?;
        Ok(app_config(&settings))
    });
    now(to, part, |part, _, _: GetGlobal| {
        Ok(app_config(&part.get_global()))
    });
    later(to, part, |part, _, asked: Set| async move {
        Ok(part.set(&asked.config.0).await)
    });
    now(to, part, |part, _, asked: SetSync| {
        // The page is closing, and nobody reads whether it was written.
        let _ = part.set_now(&asked.config.0);
        Ok(())
    });
    later(to, part, move |part, _, _: GetProjectOverrides| async move {
        Ok(patch(part.get_project().await))
    });
    later(to, part, |part, _, asked: SetProjectOverrides| async move {
        part.set_project(asked.overrides.0).await
    });
    later(
        to,
        part,
        move |part, _, asked: GetProjectOverridesByPath| async move {
            Ok(patch(part.get_project_by_path(&asked.project_path).await?))
        },
    );
    later(to, part, |part, _, asked: SetProjectOverridesByPath| async move {
        part.set_project_by_path(&asked.project_path, asked.overrides.0)
            .await
    });
    later(to, part, |part, _, asked: SyncDefaultToProjects| async move {
        let written = part.sync_default_to_projects(&asked.partial.0).await?;
        Ok(Number::from(u32::try_from(written)?))
    });
    now(to, part, |part, _, asked: messages::keybindings::ProbeGlobal| {
        retyped(part.probe_global_keys(asked.combos))
    });
}

/// The agents that are installed, their servers, and the names an agent gives to tasks.
pub fn agents(to: &mut impl Answers, part: &impl Has<AgentMessages>) {
    use messages::agents::*;

    later(to, part, |part, _, asked: List| async move {
        part.list(asked.force_refresh, asked.project_path).await
    });
    later(to, part, |part, _, asked: ProbeExecutionServer| async move {
        Ok(part.probe_execution_server(&asked.agent_name).await)
    });
    later(
        to,
        part,
        |part, _, asked: messages::agent::Summarize| async move { Ok(part.summarize(asked.input).await) },
    );
}

/// The commands an agent would find in a folder.
pub fn agent_commands(to: &mut impl Answers, part: &impl Has<AgentCommandMessages>) {
    now(to, part, |part, _, asked: messages::agent::ListCommands| {
        Ok(part.list(asked.cwd))
    });
}

/// The version of the app, the shells, and what the system opens or starts for the user.
pub fn shell(to: &mut impl Answers, part: &impl Has<ShellMessages>) {
    use messages::shell::*;

    now(to, part, |part, _, _: messages::app::GetVersion| {
        Ok(part.version().to_owned())
    });
    later(to, part, |part, _, _: GetAvailable| async move {
        Ok(part.available().await)
    });
    later(to, part, |part, _, _: GetDefault| async move {
        Ok(part.default_shell().await)
    });
    later(to, part, |part, _, asked: OpenPath| async move {
        Ok(part.open_path(&asked.dir_path).await)
    });
    later(to, part, |part, _, asked: OpenExternal| async move {
        match part.open_external(&asked.url) {
            Some(opening) => opening.await,
            None => Ok(()),
        }
    });
    now(to, part, |part, _, asked: ShowItemInFolder| {
        part.show_item_in_folder(&asked.full_path);
        Ok(())
    });
    later(to, part, |part, _, asked: Exec| async move {
        part.exec(&asked.command, &asked.cwd).await
    });
}

/// Git itself, and the branches of a project.
pub fn project_git(to: &mut impl Answers, part: &impl Has<GitMessages>) {
    use messages::git::*;

    later(to, part, |part, _, asked: Detect| async move {
        Ok(part.detect(asked.force_refresh).await)
    });
    later(to, part, |part, _, asked: ListBranches| async move {
        part.list_branches(asked.project_id.as_deref()).await
    });
    later(to, part, |part, _, asked: ResolveRef| async move {
        let (project, options) = (json!(asked.project_id), json!(asked.options));
        part.resolve_ref(&json!(asked.r#ref), &project, &options).await
    });
}

/// What one agent left for the next.
pub fn handoffs(to: &mut impl Answers, part: &impl Has<HandoffMessages>) {
    now(to, part, |part, _, asked: messages::handoffs::List| {
        part.list(&asked.task_id)
    });
}

/// The dialogs that pick a file or a folder.
pub fn dialogs(to: &mut impl Answers, part: &impl Has<DialogMessages>) {
    use messages::dialog::*;

    later(to, part, |part, _, asked: SelectFolder| async move {
        part.select_folder(asked.options).await
    });
    later(to, part, |part, _, asked: SelectFile| async move {
        part.select_file(asked.options).await
    });
}

/// The window that asks.
pub fn windows(to: &mut impl Answers, part: &impl Has<WindowMessages>) {
    use messages::window::*;

    now(to, part, |part, page, _: Minimize| {
        part.minimize(page.id);
        Ok(())
    });
    now(to, part, |part, page, _: Maximize| {
        part.maximize(page.id);
        Ok(())
    });
    now(to, part, |part, page, _: Close| {
        part.close(page.id);
        Ok(())
    });
    now(to, part, |part, page, asked: FlashFrame| {
        part.flash_frame(page.id, asked.flash);
        Ok(())
    });
    now(to, part, |part, page, _: IsFocused| Ok(part.is_focused(page.id)));
    later(to, part, |part, page, asked: CaptureRegion| async move {
        Ok(part.capture_region(page.id, &json!(asked.rect)).await)
    });
}

/// The notices of the system, and their sounds.
pub fn notifications(to: &mut impl Answers, part: &impl Has<NotificationMessages>) {
    use messages::notifications::*;

    now(to, part, |part, _, asked: Show| {
        part.show(asked.input);
        Ok(())
    });
    later(to, part, |part, _, asked: PickSound| async move {
        part.pick_sound(retyped(asked.event_key)?).await
    });
    later(to, part, |part, _, asked: ReadSound| async move {
        let sound = part.read_sound(retyped(asked.event_key)?).await?;
        Ok(sound.map(Bytes))
    });
}

/// The clipboard.
pub fn clipboard(to: &mut impl Answers, part: &impl Has<ClipboardMessages>) {
    use messages::clipboard::*;

    later(to, part, |part, _, _: ReadImage| async move {
        Ok(part.read_image().await)
    });
    now(to, part, |part, _, asked: SaveImage| {
        Ok(part.save_image(Some(&asked.png_bytes.0)))
    });
    now(to, part, |part, _, asked: ReadSavedImage| {
        Ok(part.read_saved_image(&json!(asked.file_path)))
    });
    later(to, part, |part, _, asked: WriteText| async move {
        part.write_text(&json!(asked.text)).await
    });
}
