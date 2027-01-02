//! The commands behind the tools, on the app's thread: what a call of the server is to them, and what their answer
//! is to the server.

use std::rc::Rc;
use std::sync::Arc;

use futures_util::future::LocalBoxFuture;
use kangentic_agent_commands::app::{App, CommandReports, DeliveredPicture, PictureFolder};
use kangentic_agent_commands::{
    AskedMove, BoardAsked as AskedOfCommands, Caller, CapturedKit, CommandContext, CommandError,
    PictureType, ProjectInMove, describe_project_move, move_task_to_project, require_board, run,
};
use kangentic_agent_launch::running_work::ApprovalDeed;
use kangentic_agent_mcp_http::error::ToolError;
use kangentic_agent_mcp_http::reports::ToolReports;
use kangentic_agent_mcp_http::request::board_changes::BoardAsked;
use kangentic_agent_mcp_http::request::context::{
    CallFacts, CommandResponse, Picture, ProjectMove, ProjectMoveAsker, SavePicture,
};
use kangentic_analytics::analytics::handled_report::{
    ChokepointDetails, ChokepointReporter, ErrorReports, ReportLevel,
};
use kangentic_app_traits::PartError;
use kangentic_shared_types::ProjectBoard;
use serde_json::{Map, Value};

use super::ProjectContext;
use super::failures::{caught_of, tool_error};

/// What of the commands answers later.
pub trait ToolCommands {
    /// `commandHandlers[command]`, of a command there is.
    fn run(
        &self,
        project: ProjectContext,
        command: String,
        params: Map<String, Value>,
        facts: CallFacts,
    ) -> LocalBoxFuture<'static, Result<CommandResponse, ToolError>>;

    /// `describeProjectMove`
    fn describe_project_move(
        &self,
        source: ProjectContext,
        target: ProjectContext,
        asked: ProjectMove,
        asker: ProjectMoveAsker,
    ) -> LocalBoxFuture<'static, Result<Option<ApprovalDeed>, ToolError>>;

    /// `handleMoveTaskToProject`
    fn move_task_to_project(
        &self,
        source: ProjectContext,
        target: ProjectContext,
        asked: ProjectMove,
        may_end_work: bool,
    ) -> LocalBoxFuture<'static, Result<CommandResponse, ToolError>>;

    /// The one board of the project that a call means.
    fn find_board(
        &self,
        project: ProjectContext,
        asked: BoardAsked,
    ) -> LocalBoxFuture<'static, Result<ProjectBoard, ToolError>>;
}

/// The app as the commands of one project see it. [`ProjectContext`] fills what a project's context has.
pub type AppOfProject = Rc<dyn Fn(ProjectContext) -> Rc<App>>;

/// The commands themselves.
#[derive(Clone)]
pub struct AppCommands(pub AppOfProject);

impl AppCommands {
    fn context(&self, project: ProjectContext, caller: Caller) -> CommandContext {
        CommandContext {
            project_id: project.project_id.clone(),
            app: (self.0)(project),
            caller,
        }
    }
}

impl ToolCommands for AppCommands {
    fn run(
        &self,
        project: ProjectContext,
        command: String,
        params: Map<String, Value>,
        facts: CallFacts,
    ) -> LocalBoxFuture<'static, Result<CommandResponse, ToolError>> {
        let context = self.context(project, caller_of(facts));
        Box::pin(async move {
            match run(&command, &params, &context).await {
                Some(answer) => answered(answer),
                None => Err(ToolError::new(&format!("Unknown command: {command}"))),
            }
        })
    }

    fn describe_project_move(
        &self,
        source: ProjectContext,
        target: ProjectContext,
        asked: ProjectMove,
        asker: ProjectMoveAsker,
    ) -> LocalBoxFuture<'static, Result<Option<ApprovalDeed>, ToolError>> {
        let caller = Caller {
            task_id: asker.task_id,
            ..Caller::default()
        };
        let source = self.context(source, caller);
        let target = self.context(target, Caller::default());
        Box::pin(async move {
            let source = ProjectInMove {
                context: &source,
                shown: &asker.source,
            };
            let target = ProjectInMove {
                context: &target,
                shown: &asker.target,
            };
            let described = describe_project_move(asked_move(&asked), source, target).await;
            described.map_err(|error| tool_error(&error))
        })
    }

    fn move_task_to_project(
        &self,
        source: ProjectContext,
        target: ProjectContext,
        asked: ProjectMove,
        may_end_work: bool,
    ) -> LocalBoxFuture<'static, Result<CommandResponse, ToolError>> {
        let source = self.context(source, Caller::default());
        let target = self.context(target, Caller::default());
        Box::pin(async move {
            answered(move_task_to_project(
                asked_move(&asked),
                may_end_work,
                &source,
                &target,
            ))
        })
    }

    fn find_board(
        &self,
        project: ProjectContext,
        asked: BoardAsked,
    ) -> LocalBoxFuture<'static, Result<ProjectBoard, ToolError>> {
        let context = self.context(project, Caller::default());
        Box::pin(async move {
            let board = asked.board.map(Value::String);
            let asked = AskedOfCommands {
                project_id: &asked.project_id,
                board: board.as_ref(),
                own_task_id: asked.own_task_id.as_deref(),
                consequence: asked.consequence,
            };
            let found = require_board(&asked, &context).map_err(|error| tool_error(&error))?;
            found.ok_or_else(|| ToolError::new("The project's database was not read."))
        })
    }
}

fn asked_move(asked: &ProjectMove) -> AskedMove<'_> {
    AskedMove {
        task_id: &asked.task,
        column: asked.column.as_deref(),
        board: asked.board.as_deref(),
    }
}

fn answered(
    answer: Result<kangentic_agent_commands::CommandResponse, CommandError>,
) -> Result<CommandResponse, ToolError> {
    let answer = answer.map_err(|error| tool_error(&error))?;
    Ok(CommandResponse {
        success: answer.success,
        data: answer.data.unwrap_or_default(),
        error: answer.error,
        message: answer.message,
        picture: answer.picture.map(|picture| Picture {
            base64: picture.base64,
            mime_type: match picture.mime_type {
                PictureType::Png => "image/png",
                PictureType::Jpeg => "image/jpeg",
            }
            .to_owned(),
        }),
    })
}

/// What a call says of itself, as the commands ask it. Only a phone's call has files with it, and no phone calls
/// here.
fn caller_of(facts: CallFacts) -> Caller {
    let captured_kit = facts.captured_kit.map(|captured| {
        Rc::new(match captured {
            Ok(captured) => CapturedKit::Read {
                url: captured.url,
                kit: captured.kit,
            },
            Err(detail) => CapturedKit::Failed { detail },
        })
    });
    let folder = |save| Rc::new(CallersFolder(save)) as Rc<dyn PictureFolder>;
    Caller {
        task_id: facts.task_id,
        own_board_task_id: facts.own_board_task_id,
        session_id: facts.session_id,
        is_agent: facts.is_agent,
        is_phone: false,
        staged_attachments: Rc::default(),
        design_role: facts.design_role,
        captured_original: facts.captured_original.map(Rc::new),
        captured_kit,
        picture_folder: facts.save_picture.map(folder),
    }
}

/// The folder of the agent that calls.
struct CallersFolder(SavePicture);

impl PictureFolder for CallersFolder {
    fn save(&self, png: Vec<u8>) -> LocalBoxFuture<'_, Result<DeliveredPicture, CommandError>> {
        let saving = (self.0)(png);
        Box::pin(async move {
            // The commands tell the agent why a picture did not reach its host, by the class of the error.
            let saved = saving
                .await
                .map_err(|ToolError(error)| PartError::Failed(error))?;
            Ok(DeliveredPicture {
                file_path: saved.file_path,
                location: saved.location,
                local_file_path: saved.local_file_path,
                bytes: u64::try_from(saved.bytes).unwrap_or(u64::MAX),
            })
        })
    }
}

/// `mcpCommandReporter`, which the server reports with too, and `artifactToolsReporter`.
pub struct AppCommandReports {
    tools: Arc<ToolReports>,
    artifacts: ChokepointReporter,
}

impl AppCommandReports {
    /// `tools` is the one the server has, because a failure is reported once a run.
    #[must_use]
    pub fn new(reports: Arc<dyn ErrorReports>, tools: Arc<ToolReports>) -> Self {
        Self {
            tools,
            artifacts: ChokepointReporter::new("artifact_tools", reports),
        }
    }
}

fn details<const COUNT: usize>(
    tags: [Option<(&str, &str)>; COUNT],
    is_warning: bool,
) -> ChokepointDetails {
    let tags = tags.into_iter().flatten();
    ChokepointDetails {
        tags: tags
            .map(|(name, value)| (name.to_owned(), value.to_owned()))
            .collect(),
        level: if is_warning {
            ReportLevel::Warning
        } else {
            ReportLevel::Error
        },
        ..ChokepointDetails::default()
    }
}

impl CommandReports for AppCommandReports {
    fn report(
        &self,
        error: &CommandError,
        command: &'static str,
        stage: Option<&'static str>,
        is_warning: bool,
    ) {
        let tags = [
            Some(("command", command)),
            stage.map(|stage| ("stage", stage)),
        ];
        self.tools
            .commands
            .report(&caught_of(error), details(tags, is_warning));
    }

    fn report_artifacts(&self, error: &CommandError, stage: &'static str, is_warning: bool) {
        let details = details([Some(("stage", stage))], is_warning);
        self.artifacts.report(&caught_of(error), details);
    }

    fn report_picture(&self, error: &CommandError, cause: &'static str) {
        let tags = [
            Some(("stage", "picture_capture")),
            Some(("capture_cause", cause)),
        ];
        self.artifacts
            .report(&caught_of(error), details(tags, true));
    }
}

#[cfg(test)]
mod tests {
    use kangentic_agent_mcp_http::tools::browser_capture_file::DeliveredCapture;
    use kangentic_analytics::analytics::caught::Caught;
    use kangentic_artifacts::design_kit::PageKit;
    use kangentic_artifacts::originals::pane::PaneKit;
    use kangentic_remote_hosts::files::host_transfer::HOST_TRANSFER_ERROR_NAME;
    use kangentic_shared_types::ValueLocation;
    use serde_json::json;

    use super::*;

    #[test]
    fn an_answer_keeps_its_data_and_its_picture() {
        let answer = kangentic_agent_commands::CommandResponse {
            success: true,
            data: Some(json!({ "id": 1 })),
            error: None,
            message: Some("Done.".to_owned()),
            picture: Some(kangentic_agent_commands::Picture {
                base64: "aGk=".to_owned(),
                mime_type: PictureType::Jpeg,
            }),
        };
        let expected = CommandResponse {
            success: true,
            data: json!({ "id": 1 }),
            error: None,
            message: Some("Done.".to_owned()),
            picture: Some(Picture {
                base64: "aGk=".to_owned(),
                mime_type: "image/jpeg".to_owned(),
            }),
        };
        assert_eq!(answered(Ok(answer)).unwrap(), expected);
    }

    #[test]
    fn a_png_reaches_the_agent_as_a_png() {
        let answer = kangentic_agent_commands::CommandResponse {
            success: true,
            data: None,
            error: None,
            message: None,
            picture: Some(kangentic_agent_commands::Picture {
                base64: "aGk=".to_owned(),
                mime_type: PictureType::Png,
            }),
        };
        let picture = answered(Ok(answer)).unwrap().picture.unwrap();
        assert_eq!(picture.mime_type, "image/png");
    }

    #[test]
    fn the_design_kit_of_the_callers_page_goes_with_its_call() {
        let page = PageKit {
            page: "<main></main>".to_owned(),
            ..PageKit::default()
        };
        let caller = caller_of(CallFacts {
            captured_kit: Some(Ok(PaneKit {
                url: "http://localhost:3000/".to_owned(),
                kit: page.clone(),
            })),
            ..CallFacts::default()
        });
        let kit = caller.captured_kit.unwrap();
        assert!(matches!(
            &*kit,
            CapturedKit::Read { url, kit } if url == "http://localhost:3000/" && *kit == page
        ));
    }

    #[test]
    fn a_call_says_who_makes_it() {
        let caller = caller_of(CallFacts {
            is_agent: true,
            task_id: Some("t1".to_owned()),
            session_id: Some("s1".to_owned()),
            captured_kit: Some(Err("The page is gone.".to_owned())),
            ..CallFacts::default()
        });
        assert_eq!((caller.is_agent, caller.is_phone), (true, false));
        assert_eq!(
            (caller.task_id.as_deref(), caller.session_id.as_deref()),
            (Some("t1"), Some("s1"))
        );
        let kit = caller.captured_kit.unwrap();
        assert!(matches!(&*kit, CapturedKit::Failed { detail } if detail == "The page is gone."));
        assert!(caller.captured_original.is_none() && caller.picture_folder.is_none());
    }

    #[derive(Default)]
    struct Sent(std::sync::Mutex<Vec<(Value, ReportLevel)>>);

    impl ErrorReports for Sent {
        fn report_handled_error(
            &self,
            _: &Caught,
            details: kangentic_analytics::analytics::handled_report::ReportDetails,
        ) -> bool {
            self.0
                .lock()
                .unwrap()
                .push((json!(details.tags), details.level));
            true
        }

        fn is_shutting_down(&self) -> bool {
            false
        }
    }

    #[test]
    fn a_failure_is_reported_by_the_command_or_as_an_artifact() {
        let sent = Arc::new(Sent::default());
        let sink: Arc<dyn ErrorReports> = sent.clone();
        let reports = AppCommandReports::new(Arc::clone(&sink), Arc::new(ToolReports::new(&sink)));
        let error = || CommandError::App("a defect".into());
        reports.report(&error(), "create_task", Some("notify"), false);
        reports.report(&error(), "move_task", None, true);
        reports.report_artifacts(&error(), "save", true);
        reports.report_picture(&error(), "no_size");
        let sent = std::mem::take(&mut *sent.0.lock().unwrap());
        let of = |index: usize, tag: &str| sent[index].0[tag].as_str().map(str::to_owned);
        let tags = |index| ["source", "command", "stage"].map(|tag| of(index, tag));
        let picture = ["source", "stage", "capture_cause"].map(|tag| of(3, tag));
        let some = |text: &str| Some(text.to_owned());
        assert_eq!(
            tags(0),
            [some("mcp_command"), some("create_task"), some("notify")]
        );
        assert_eq!(tags(1), [some("mcp_command"), some("move_task"), None]);
        assert_eq!(tags(2), [some("artifact_tools"), None, some("save")]);
        assert_eq!(
            picture,
            [
                some("artifact_tools"),
                some("picture_capture"),
                some("no_size")
            ]
        );
        assert!(matches!(sent[0].1, ReportLevel::Error));
        assert!(matches!(
            (&sent[1].1, &sent[2].1, &sent[3].1),
            (
                ReportLevel::Warning,
                ReportLevel::Warning,
                ReportLevel::Warning
            )
        ));
    }

    fn folder(save: SavePicture) -> Rc<dyn PictureFolder> {
        let facts = CallFacts {
            save_picture: Some(save),
            ..CallFacts::default()
        };
        caller_of(facts).picture_folder.unwrap()
    }

    /// `isRefusal` in `artifact-commands.ts`: only the host's own no is an answer. Any other failure is reported.
    #[tokio::test]
    async fn a_picture_that_did_not_reach_its_host_is_a_no() {
        for (name, is_no) in [(HOST_TRANSFER_ERROR_NAME, true), ("Error", false)] {
            let fails: SavePicture = Arc::new(move |_| {
                Box::pin(async move { Err(ToolError(Caught::named(name, "The host is full."))) })
            });
            let error = folder(fails).save(vec![1]).await.unwrap_err();
            assert_eq!(matches!(error, CommandError::Declined(_)), is_no, "{name}");
            assert_eq!(error.to_string(), "The host is full.");
        }
        let saves: SavePicture = Arc::new(|png| {
            Box::pin(async move {
                Ok(DeliveredCapture {
                    file_path: "/home/dev/shot.png".to_owned(),
                    file_uri: String::new(),
                    bytes: png.len(),
                    location: ValueLocation::Host,
                    local_file_path: Some("C:\\Users\\dev\\shot.png".to_owned()),
                })
            })
        });
        let saved = folder(saves).save(vec![1, 2]).await.unwrap();
        assert_eq!((saved.bytes, saved.location), (2, ValueLocation::Host));
        assert_eq!(saved.file_path, "/home/dev/shot.png");
        assert_eq!(saved.local_file_path.unwrap(), "C:\\Users\\dev\\shot.png");
    }
}
