//! What each button of the test panel does.

use std::rc::Rc;

use indexmap::IndexSet;
use kangentic_core_link::Request;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_content::retrieval::embedding_models::EMBEDDING_MODELS;
use kangentic_shared_types::{
    ConfigPatch, DevSeedKnowledgeGraphOptions, DevSeedKnowledgeGraphRealOptions,
    DevSeedKnowledgeGraphRealOutcome, Number, OrUnknown, SwimlaneRole, TaskCreateInput,
    TaskCreateInputPendingAttachment,
};
use kangentic_ui_hooks::ipc_error::{as_sentence, describe_ipc_error};
use kangentic_ui_kit::link::Core;
use kangentic_ui_stores::window::ToastVariant;
use kangentic_ui_stores_board::screen::caught;
use serde_json::{Map, json};

use super::lorem::{self, random_int};
use crate::actions::DevActions;
use crate::messages::{
    CreateEphemeralProject, SeedArtifacts, SeedGitChanges, SeedKnowledgeGraph,
    SeedKnowledgeGraphReal, SeedLargeConversation, SeedUsageData, SimulateLowMemory,
};

/// Enough to make the conversation viewer work, and still done in one click.
pub const LARGE_CONVERSATION_SEED_TURNS: u32 = 3000;
/// Fills a month, and gives All Time a point for each day.
pub const USAGE_DATA_SEED_DAYS: u32 = 60;
/// How many conversations are made up when there is no real index to copy.
pub const KNOWLEDGE_GRAPH_SEED_DOCUMENTS: u32 = 240;

/// A button that is off while it works.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Seed {
    Task,
    Project,
    Changes,
    LargeConversation,
    UsageData,
    Artifacts,
    KnowledgeGraph,
}

/// What of the page the buttons use.
pub trait SeedPage {
    /// `Math.random()`
    fn random(&self) -> f64;
    /// A card with a text on it, as the data URL of a PNG. `None` when the page cannot draw, and then nobody
    /// asks for its `hue`.
    fn draw_card(&self, hue: &dyn Fn() -> u32, caption: &str) -> Option<String>;
    /// Shows whether a button works.
    fn show_work(&self, seed: Seed, works: bool);
}

/// The buttons, over the app and the page they are in.
#[derive(Clone)]
pub struct Seeding {
    pub actions: Rc<dyn DevActions>,
    pub page: Rc<dyn SeedPage>,
}

/// Work that shows until this is dropped.
struct Shown {
    page: Rc<dyn SeedPage>,
    seed: Seed,
}

impl Drop for Shown {
    fn drop(&mut self) {
        self.page.show_work(self.seed, false);
    }
}

/// `1 repo`, `2 repos`
fn counted(count: Number, noun: &str) -> String {
    let ending = if count == 1.0 { "" } else { "s" };
    format!("{count} {noun}{ending}")
}

fn pending_note(pending_chunks: Number) -> String {
    if pending_chunks > 0.0 {
        format!(", the newest {pending_chunks} left for the embedding drain")
    } else {
        String::new()
    }
}

fn task_input(title: String, description: String, swimlane_id: String) -> TaskCreateInput {
    TaskCreateInput {
        title,
        description,
        swimlane_id,
        labels: None,
        priority: None,
        external_id: None,
        external_source: None,
        external_repository: None,
        external_url: None,
        issue_links: None,
        base_branch: None,
        use_worktree: None,
        custom_branch_name: None,
        model_override: None,
        effort_override: None,
        agent_override: None,
        permission_mode: None,
        auto_command: None,
        profile_id: None,
        run_mode: None,
        automations_disabled: None,
        pending_attachments: None,
        artifacts: None,
        artifact_source: None,
        dismissed_artifacts: None,
        created_at: None,
        workflow: None,
    }
}

async fn ask<Message: Request>(
    dev: &Core,
    message: Message,
) -> Result<Message::Answer, CaughtError> {
    dev.request(&message).await.map_err(caught)
}

impl Seeding {
    pub async fn run(&self, seed: Seed) {
        let (done, failure) = match seed {
            Seed::Task => (self.create_task().await, "Couldn't create test task"),
            Seed::Project => (self.create_project().await, "Couldn't create project"),
            Seed::Changes => (self.seed_changes().await, "Couldn't seed changes"),
            Seed::LargeConversation => (
                self.seed_large_conversation().await,
                "Couldn't seed large conversation",
            ),
            Seed::UsageData => (self.seed_usage_data().await, "Couldn't seed usage data"),
            Seed::Artifacts => (self.seed_artifacts().await, "Couldn't seed artifacts"),
            Seed::KnowledgeGraph => (
                self.seed_knowledge_graph().await,
                "Couldn't seed the knowledge graph",
            ),
        };
        if let Err(error) = done {
            self.fail(failure, &error);
        }
    }

    fn work(&self, seed: Seed) -> Shown {
        self.page.show_work(seed, true);
        Shown {
            page: Rc::clone(&self.page),
            seed,
        }
    }

    fn succeed(&self, title: &str, message: String) {
        self.actions
            .add_toast(ToastVariant::Success, title, message);
    }

    fn warn(&self, title: &str, message: &str) {
        self.actions
            .add_toast(ToastVariant::Warning, title, message.to_owned());
    }

    fn fail(&self, title: &str, error: &CaughtError) {
        let reason = as_sentence(&describe_ipc_error(error, None));
        self.actions.add_toast(ToastVariant::Error, title, reason);
    }

    fn todo_lane(&self) -> Option<String> {
        let lanes = self.actions.swimlanes();
        let todo = lanes
            .iter()
            .find(|lane| lane.role == Some(OrUnknown::Known(SwimlaneRole::Todo)));
        todo.map(|lane| lane.id.clone())
    }

    fn attachments(&self) -> Vec<TaskCreateInputPendingAttachment> {
        let random = || self.page.random();
        let count = random_int(&random, 1, 2);
        let attachment = |number| {
            let caption = format!("attachment-{}-{number}", random_int(&random, 1000, 9999));
            let picture = self
                .page
                .draw_card(&|| random_int(&random, 0, 359), &caption)?;
            let data = picture.split(',').nth(1).unwrap_or_default().to_owned();
            Some(TaskCreateInputPendingAttachment {
                filename: format!("{caption}.png"),
                data,
                media_type: "image/png".to_owned(),
            })
        };
        (1..=count).filter_map(attachment).collect()
    }

    async fn create_task(&self) -> Result<(), CaughtError> {
        let Some(swimlane_id) = self.todo_lane() else {
            self.warn("No To Do column", "Add one to create a test task in it.");
            return Ok(());
        };
        let _shown = self.work(Seed::Task);
        let random = || self.page.random();
        let plain = task_input(
            lorem::title(&random),
            lorem::description(&random),
            swimlane_id,
        );
        let input = TaskCreateInput {
            labels: Some(lorem::labels(&random)),
            priority: Some(lorem::priority(&random)),
            pending_attachments: Some(self.attachments()),
            ..plain
        };
        let task = self.actions.create_task(input).await?;
        self.succeed("Test task created", format!("#{}", task.display_id));
        Ok(())
    }

    /// Adds a throwaway project and goes there, to try what a change of the project does.
    async fn create_project(&self) -> Result<(), CaughtError> {
        let _shown = self.work(Seed::Project);
        let Some(dev) = self.actions.dev() else {
            self.warn(
                "Dev preview only",
                "Ephemeral projects work only in the dev preview.",
            );
            return Ok(());
        };
        let project = ask(&dev, CreateEphemeralProject {}).await?;
        self.actions.load_projects().await;
        self.actions.open_project(&project.id).await;
        // As in the original, it says so even when the project did not open.
        self.succeed("Project created", format!("\"{}\" is open.", project.name));
        Ok(())
    }

    /// Changes files in the project and in the worktree of every task, so there is something to see wherever the
    /// Changes view is opened.
    async fn seed_changes(&self) -> Result<(), CaughtError> {
        let Some(project) = self.actions.current_project() else {
            self.warn("No project open", "Open a project first to seed changes.");
            return Ok(());
        };
        let tasks = self.actions.tasks();
        let worktrees = tasks.iter().filter_map(|task| task.worktree_path.clone());
        let worktrees = worktrees.filter(|path| !path.is_empty());
        let targets: IndexSet<String> = std::iter::once(project.path.clone())
            .chain(worktrees)
            .collect();
        let _shown = self.work(Seed::Changes);
        let Some(dev) = self.actions.dev() else {
            self.warn(
                "Dev preview only",
                "Seeding changes works only in the dev preview.",
            );
            return Ok(());
        };
        let target_paths = targets.into_iter().collect();
        let seeded = ask(&dev, SeedGitChanges { target_paths }).await?;
        self.succeed(
            "Changes seeded",
            format!(
                "{} in {}: {} commits, {} staged, {} working.",
                seeded.dir,
                counted(seeded.repos, "repo"),
                seeded.commits,
                seeded.staged,
                seeded.working
            ),
        );
        Ok(())
    }

    async fn seed_large_conversation(&self) -> Result<(), CaughtError> {
        if self.actions.current_project().is_none() {
            self.warn(
                "No project open",
                "Open a project first to seed a large conversation.",
            );
            return Ok(());
        }
        let _shown = self.work(Seed::LargeConversation);
        let Some(dev) = self.actions.dev() else {
            self.warn(
                "Dev preview only",
                "Seeding a large conversation works only in the dev preview.",
            );
            return Ok(());
        };
        let count = LARGE_CONVERSATION_SEED_TURNS.into();
        let seeded = ask(&dev, SeedLargeConversation { count }).await?;
        self.actions.show_conversation(&seeded.session_id);
        self.succeed(
            "Conversation seeded",
            format!(
                "Added {} turns ({} in all) to {}.",
                seeded.turns_added, seeded.total_turns, seeded.file_path
            ),
        );
        Ok(())
    }

    /// An open usage dashboard moves to the new numbers.
    async fn seed_usage_data(&self) -> Result<(), CaughtError> {
        let _shown = self.work(Seed::UsageData);
        let Some(dev) = self.actions.dev() else {
            self.warn(
                "Dev preview only",
                "Seeding usage data works only in the dev preview.",
            );
            return Ok(());
        };
        let days = USAGE_DATA_SEED_DAYS.into();
        let seeded = ask(&dev, SeedUsageData { days }).await?;
        self.actions.reload_usage();
        self.succeed(
            "Usage data seeded",
            format!(
                "{} sessions and {} turns over {} days in {}.",
                seeded.sessions,
                seeded.turns,
                seeded.days,
                counted(seeded.projects, "project")
            ),
        );
        Ok(())
    }

    async fn seed_artifacts(&self) -> Result<(), CaughtError> {
        let parts = (
            self.actions.dev(),
            self.actions.current_project(),
            self.todo_lane(),
        );
        let (Some(dev), Some(project), Some(swimlane_id)) = parts else {
            // As in the original, it says so for a board without a To Do column too.
            self.warn("No project open", "Open a project first to seed artifacts.");
            return Ok(());
        };
        let _shown = self.work(Seed::Artifacts);
        let input = task_input(
            "Sample artifacts".to_owned(),
            "One sample of each kind of file the Artifacts view draws, and a canvas with three versions."
                .to_owned(),
            swimlane_id,
        );
        let task = self.actions.create_task(input).await?;
        let seeds = SeedArtifacts {
            project_id: project.id.clone(),
            task_id: task.id.clone(),
        };
        ask(&dev, seeds).await?;
        self.actions.open_artifacts_view(&task.id);
        Ok(())
    }

    /// A new preview has semantic search off. This turns it on with the model the vectors came from. Another
    /// model would throw them away, so a model nobody knows changes nothing.
    async fn search_with_seeded_model(&self, model_tag: &str) -> Result<(), CaughtError> {
        let Some(model) = EMBEDDING_MODELS
            .iter()
            .find(|model| model.model_tag == model_tag)
        else {
            return Ok(());
        };
        let settings = json!({ "enabled": true, "localModel": model.id });
        let patch = Map::from_iter([("knowledgeGraph".to_owned(), settings)]);
        self.actions.update_config(ConfigPatch(patch)).await
    }

    /// Copies the real index of the project the preview came from, or makes one up where there is none.
    async fn seed_knowledge_graph(&self) -> Result<(), CaughtError> {
        let Some(dev) = self.actions.dev() else {
            self.warn(
                "Dev preview only",
                "Seeding the knowledge graph works only in the dev preview.",
            );
            return Ok(());
        };
        let _shown = self.work(Seed::KnowledgeGraph);
        let options = DevSeedKnowledgeGraphRealOptions::default();
        let unavailable = match ask(&dev, SeedKnowledgeGraphReal { options }).await? {
            DevSeedKnowledgeGraphRealOutcome::DevSeedKnowledgeGraphRealResult(mirrored) => {
                self.search_with_seeded_model(&mirrored.model_tag).await?;
                self.actions.load_board().await;
                self.succeed(
                    "Knowledge graph seeded",
                    format!(
                        "Mirrored {} conversations and {} chunks from \"{}\"{}.",
                        mirrored.documents,
                        mirrored.chunks,
                        mirrored.source_project,
                        pending_note(mirrored.pending_chunks)
                    ),
                );
                return Ok(());
            }
            DevSeedKnowledgeGraphRealOutcome::DevSeedKnowledgeGraphRealUnavailable(why) => {
                why.unavailable
            }
        };
        tracing::info!("[test-harness] synthetic knowledge graph seed: {unavailable}");
        let options = DevSeedKnowledgeGraphOptions {
            document_count: Some(KNOWLEDGE_GRAPH_SEED_DOCUMENTS.into()),
            ..DevSeedKnowledgeGraphOptions::default()
        };
        let synthetic = ask(&dev, SeedKnowledgeGraph { options }).await?;
        self.search_with_seeded_model(&synthetic.model_tag).await?;
        self.actions.load_board().await;
        self.succeed(
            "Synthetic knowledge graph seeded",
            format!(
                "{} conversations and {} chunks in {} clusters{}.",
                synthetic.documents,
                synthetic.chunks,
                synthetic.clusters,
                pending_note(synthetic.pending_chunks)
            ),
        );
        Ok(())
    }

    /// Makes every reading of the memory say it is low, or no longer. Gives back whether that worked.
    pub async fn simulate_low_memory(&self, on: bool) -> bool {
        let asked = match self.actions.dev() {
            Some(dev) => ask(&dev, SimulateLowMemory { on }).await,
            None => Ok(()),
        };
        if let Err(error) = &asked {
            self.fail("Couldn't simulate low memory", error);
        }
        asked.is_ok()
    }
}
