//! `artifact-tools.ts`: an agent saves pages, pictures and design canvases with its task, and reads them back.
//!
//! What a tool says of itself depends on who draws a task's designs: see [`DesignRole`].

use std::sync::Arc;

use kangentic_artifacts::artifacts::design_roles::{
    ArtifactToolTexts, DesignRole, NOTES_FOR_EVALUATION_PARAMETER, artifact_tool_texts,
    design_guide_description, notes_description,
};
use kangentic_artifacts::canvas::motion_steps::{
    MAX_STEP_PICTURES, MAX_STEP_WAIT_MS, MAX_STEPS, MAX_TOTAL_WAIT_MS,
};
use kangentic_artifacts::design_kit::FRAGMENT_NAME;
use kangentic_artifacts::originals::pane::{CallerBrowser, kit_from_pane, original_from_pane};
use kangentic_artifacts::page::page_copy::MAX_KIT_FRAGMENTS;
use kangentic_mcp_server::schema::{
    Schema, SchemaExt, array, boolean, literal, number, object, one_of, record, string, union,
    unknown,
};
use kangentic_mcp_server::{Access, Definition, ToolCall, ToolResult};
use kangentic_shared_domain::js::{in_property_order, trim};
use serde_json::{Map, Value, json};

use crate::js::{Arguments, pick};
use crate::request::context::{CallFacts, SavePicture};
use crate::request::forward::{Forward, project_selector};
use crate::request::handler_helpers::{Annotate, append_notice_line};
use crate::request::project_resolver::{RequestResolver, ResolvedProject};
use crate::request::toolbox::{Answer, Toolbox};
use crate::tools::browser_capture_file::{CapturePrefix, Captures};

/// The caller's own browser. It is made for each capture, because the settings that say what an agent may do
/// in it can change.
pub type OwnBrowser = Arc<dyn Fn() -> Arc<dyn CallerBrowser> + Send + Sync>;

/// What the artifact tools of one caller work with.
#[derive(Clone)]
pub struct ArtifactTools {
    pub browser: OwnBrowser,
    /// Where a picture goes. Without it the command says it cannot save one.
    pub captures: Option<Captures>,
    pub caller_task_id: Option<String>,
    pub caller_session_id: Option<String>,
    pub design_role: DesignRole,
}

impl ArtifactTools {
    /// Who calls, for a command that asks which task it is and who draws.
    fn caller(&self) -> CallFacts {
        CallFacts {
            task_id: self.caller_task_id.clone(),
            design_role: Some(self.design_role),
            ..CallFacts::default()
        }
    }

    /// [`Self::caller`], with the session that calls.
    fn caller_session(&self) -> CallFacts {
        CallFacts {
            session_id: self.caller_session_id.clone(),
            ..self.caller()
        }
    }

    fn save_picture(&self) -> Option<SavePicture> {
        let captures = self.captures.clone()?;
        Some(Arc::new(move |png| {
            let captures = captures.clone();
            Box::pin(async move { captures.save(CapturePrefix::Artifact, "png", png).await })
        }))
    }

    async fn original(&self, call: ToolCall, project: ResolvedProject) -> Answer {
        let mut facts = self.caller_session();
        let mut note = None;
        if trim(call.arguments.text("path").unwrap_or_default()).is_empty() {
            match original_from_pane(&*(self.browser)()).await {
                Ok(captured) => {
                    facts.captured_original = Some(captured.held);
                    note = captured.note;
                }
                Err(refusal) => return Ok(ToolResult::error(refusal.detail)),
            }
        }
        let params = pick(&call.arguments, &["path", "name", "artifactId", "taskId"]);
        let result = project
            .call(
                "artifact_original",
                params,
                facts,
                "Failed to save the Original",
            )
            .await;
        Ok(with_note(result, note.as_deref()))
    }

    async fn kit(&self, call: ToolCall, project: ResolvedProject) -> Answer {
        let nothing = Map::new();
        let fragments = call.arguments.get("fragments").and_then(Value::as_object);
        let fragments = fragments.unwrap_or(&nothing);
        if fragments.len() > MAX_KIT_FRAGMENTS {
            return Ok(ToolResult::error(format!(
                "Name at most {MAX_KIT_FRAGMENTS} fragments in one capture. Capture again for more."
            )));
        }
        let picks = in_property_order(fragments);
        if let Some((name, _)) = picks.iter().find(|(name, _)| !FRAGMENT_NAME.is_match(name)) {
            return Ok(ToolResult::error(format!(
                "\"{name}\" is not a fragment name. Use lowercase letters, digits and dashes, like \"task-card\", and not a Windows device name such as \"con\" or \"nul\"."
            )));
        }
        let selectors = picks.iter().map(|(_, selector)| selector.as_str());
        let selectors: Vec<_> = selectors
            .map(|selector| selector.unwrap_or_default().to_owned())
            .collect();
        let picks: Vec<_> = picks
            .into_iter()
            .map(|(name, selector)| json!({ "name": name, "selector": selector }))
            .collect();
        let mut params = Map::from_iter([("picks".to_owned(), Value::Array(picks))]);
        params.extend(pick(&call.arguments, &["taskId"]));
        let mut facts = self.caller_session();
        let mut note = None;
        // A page that cannot be read ends nothing: the command then copies the kit the project has.
        facts.captured_kit = Some(match kit_from_pane(&*(self.browser)(), &selectors).await {
            Ok(captured) => {
                note = captured.note;
                Ok(captured.held)
            }
            Err(refusal) => Err(refusal.detail),
        });
        let result = project
            .call(
                "artifact_kit",
                params,
                facts,
                "Failed to capture the design kit",
            )
            .await;
        Ok(with_note(result, note.as_deref()))
    }
}

/// What the capture has to say, after the answer of a command that did its work.
fn with_note(result: ToolResult, note: Option<&str>) -> ToolResult {
    match note.filter(|note| !note.is_empty()) {
        Some(note) => append_notice_line(result, note),
        None => result,
    }
}

fn task_id() -> Schema {
    string()
        .max(80)
        .optional()
        .describe("Task id or #number. Omit to use the task this session belongs to.")
}

fn fragments_description() -> String {
    format!(
        "Parts of the page to keep as files, by name: {{\"task-card\": \"[data-testid=task-card]\", \"column-header\": \".column header\"}}. Each takes the first element its CSS selector matches. Names are lowercase words joined by dashes. At most {MAX_KIT_FRAGMENTS}."
    )
}

fn steps_description() -> String {
    format!(
        "Up to {MAX_STEPS} steps run in order on the board: {{ \"click\": \"<selector>\" }}, {{ \"wheel\": {{ \"deltaY\": 400, \"selector\"?: \"<selector>\", \"deltaX\"?: 0, \"shiftKey\"?: false }} }}, {{ \"wait\": ms }} (up to {MAX_STEP_WAIT_MS} each, {MAX_TOTAL_WAIT_MS} in all) and {{ \"picture\": \"<label>\" }} (up to {MAX_STEP_PICTURES}). selector or crop cuts every picture. The answer shows every picture side by side."
    )
}

const SAVE_DESCRIPTION: &str = "Save an HTML page or a design canvas as one of the task's artifacts. It stays in the project, off the \
    web, and shows in the task's Artifacts view, where the owner reviews it and sends you notes. One turn \
    is one version (v1, v2, ...): your first save of an artifact in a turn makes the version, later saves \
    in that turn replace it, so save as you go, and once the turn ends or the owner's notes reach you that \
    version never changes. path is an .html file (saved as a page), one file of any other type (a picture, \
    PDF, video, Markdown or other text, a Word, Excel or PowerPoint file, shown as it is), or a folder. A \
    folder holds an index.html (a page) or a canvas.json (a canvas): {\"boards\": [{\"file\": \
    \"pricing.html\", \"title\": \"Pricing\", \"width\": 1280, \"options\": [{\"label\": \"A1\"}, \
    {\"label\": \"A2\", \"recommended\": true}]}, {\"file\": \"layout.html\", \"title\": \"One board or \
    several\", \"width\": 1280, \"fidelity\": \"wireframe\"}]}. A board drawn as a wireframe says \
    \"fidelity\": \"wireframe\"; any other board is drawn real. Boards are stacked top to bottom and the \
    view measures their heights; each board is its own HTML file drawn at its width. Pages and boards are \
    refused every fetch and connection to another origin and open no windows, so inline styles, scripts \
    and images, or keep them in the folder. Omit artifactId for a new artifact (name it); pass it to save \
    the next version. This tool publishes nothing. Put a page on the web only when the owner asks for that.";

const READ_DESCRIPTION: &str = "Find one version of a local artifact: the folder its files are in where you run, and for a canvas the \
    boards its canvas.json lists. Read the files from there, copy them to change them, and save the result \
    with kangentic_artifact_save. A note the owner sends names the version it was made on; read that one.";

const LIST_DESCRIPTION: &str = "List a task's local artifacts: each one's id, name, kind (page or canvas), its versions with their \
    sizes and times, and its Original when the owner started it from a link or a file.";

const ORIGINAL_DESCRIPTION: &str = "Save the app as it is now as a new artifact's Original, the page a design starts from. With no path \
    it saves the page open in your browser, so open the app's page there first \
    (kangentic_browser_open_pane). For an app with no web page, pass path to a screenshot you took of it. \
    A picture the owner pasted or attached is a reference for what they want. It is never the Original. \
    Then copy the Original into the folder this answers with, change the copy, and save it with \
    kangentic_artifact_save and this artifactId. For another screen of a canvas you already have, pass \
    that artifactId: the page in your browser is written into the drawing folder as one more board file, \
    no artifact is made, and the answer gives the canvas.json entry to add.";

const KIT_DESCRIPTION: &str = "Capture the page open in your browser into the project's design kit, the app's own stylesheet and \
    markup that a real drawing is built from. The page must be served from the current code, never an old \
    build. Open the app's page first (kangentic_browser_open_pane), unless Kangentic told you it serves \
    this task's worktree: this tool then opens that page for you. The kit is kept per build of the app, so \
    a later canvas starts from it: each capture adds the page, its stylesheets and the fragments you name \
    to that build's kit, and never touches another build's. With no page to capture it copies the \
    project's saved kit as it is and says how old it is and whether it is from this task's branch. It is \
    copied into your drawing folder: kit/styles.css and kit/assets/ for boards to link, and kit-markup/ \
    with the page and each fragment, one tag per line. The answer lists the files and their sizes, never \
    their contents: read them by search, never whole.";

/// The picture tool, around the sentence on the picture its answer shows.
const PICTURE_LEAD: &str = "Save a picture of one board as a PNG file you can read or attach, the way the owner's Copy image \
    grabs one. It is drawn at the board's own width. ";

const PICTURE_SHOWN: &str = "The answer shows you the picture too, so you need not open the file. ";

const PICTURE_REST: &str = "Pass artifactId for a saved version or the Original, or path for a file or folder you have not saved \
    yet, so you can check how it draws before you save it. Pass file to picture one HTML file as a board \
    of its own, whether or not canvas.json lists it. Pass selector to cut it to the element a CSS selector \
    finds on the board, or crop for a box in the board's own pixels; omit both for the whole board. It \
    writes a file in a Kangentic captures folder inside your working directory, saves no artifact and \
    never touches the clipboard. The reply names any frame on the board that did not load. Pass steps to \
    check a live prototype's motion: it clicks, scrolls, waits and takes a picture at each picture step, \
    in a hidden page with the board's loops playing, and saves one file per picture. Use it to check your \
    own drawing, and for a PR, an issue or a review that needs a picture of the design.";

/// The descriptions that depend on who draws.
struct Descriptions(Option<ArtifactToolTexts>);

impl Descriptions {
    fn save(&self) -> &'static str {
        self.0
            .as_ref()
            .map_or(SAVE_DESCRIPTION, |texts| texts.save_description)
    }

    fn read(&self) -> &'static str {
        self.0
            .as_ref()
            .map_or(READ_DESCRIPTION, |texts| texts.read_description)
    }

    fn original(&self) -> String {
        let lead = self
            .0
            .as_ref()
            .map(|texts| format!("{} ", texts.original_lead));
        lead.unwrap_or_default() + ORIGINAL_DESCRIPTION
    }

    fn kit(&self) -> String {
        let lead = self.0.as_ref().map(|texts| format!("{} ", texts.kit_lead));
        lead.unwrap_or_default() + KIT_DESCRIPTION
    }

    fn list(&self) -> String {
        let tail = self.0.as_ref().map(|texts| format!(" {}", texts.list_tail));
        format!("{LIST_DESCRIPTION}{}", tail.unwrap_or_default())
    }

    fn picture(&self) -> String {
        let shown = if self.0.is_some() { "" } else { PICTURE_SHOWN };
        format!("{PICTURE_LEAD}{shown}{PICTURE_REST}")
    }
}

pub fn register(tools: &mut Toolbox, resolver: &Arc<RequestResolver>, artifacts: &ArtifactTools) {
    let role = artifacts.design_role;
    let describe = Descriptions(artifact_tool_texts(role));
    // The tools a design is drawn with. An agent that draws has them from the start.
    let drawing = |definition: Definition| match role {
        DesignRole::Drawer => definition.always_loaded(),
        _ => definition,
    };
    let (caller, session) = (artifacts.caller(), artifacts.caller_session());

    let definition = Definition::new("kangentic_artifact_save")
        .description(describe.save())
        .arguments(
            object()
                .field(
                    "path",
                    string().max(4000).describe(
                        "Absolute path where you run: an .html file, one file of any other type, or a \
                            folder holding a canvas.json or an index.html.",
                    ),
                )
                .field(
                    "name",
                    string().max(200).optional().describe(
                        "A short title, not the page's heading: two to four words in sentence case \
                            that a person finds it by on the card, like \"Card links review\". 40 \
                            characters at most. Required for a new artifact; renames an existing one.",
                    ),
                )
                .field(
                    "artifactId",
                    string().max(40).optional().describe(
                        "The artifact to save a new version of, from this tool's last answer or \
                            kangentic_artifact_list. Omit to make a new artifact.",
                    ),
                )
                .field("taskId", task_id())
                .field("project", project_selector()),
        )
        .access(Access::Mutating);
    let save = Forward::to("artifact_save", "Failed to save the artifact")
        .pass(["path", "name", "artifactId", "taskId"])
        .by(&session);
    tools.forward(resolver, drawing(definition), save);

    let definition = Definition::new("kangentic_artifact_original")
        .description(describe.original())
        .arguments(
            object()
                .field(
                    "path",
                    string().max(4000).optional().describe(
                        "Absolute path where you run, of a screenshot of the app (.png, .jpg, .webp or \
                            .gif). Omit to save the page in your browser.",
                    ),
                )
                .field(
                    "name",
                    string().max(200).optional().describe(
                        "A short title, not the page's heading: two to four words in sentence case \
                            that a person finds it by on the card, like \"Pricing page\". 40 characters at \
                            most. Omit to use the page's title when that is short enough. With artifactId \
                            it is the board's title, and its file is named after it.",
                    ),
                )
                .field(
                    "artifactId",
                    string().max(80).optional().describe(
                        "An artifact of this task you are drawing. The page in your browser is added \
                            to its drawing folder as another board and no new artifact is made. Takes no \
                            path.",
                    ),
                )
                .field("taskId", task_id())
                .field("project", project_selector()),
        )
        .access(Access::Mutating);
    let own = artifacts.clone();
    tools.add_in_project(
        resolver,
        definition,
        Annotate::OtherProjects,
        move |call, project| {
            let own = own.clone();
            async move { own.original(call, project).await }
        },
    );

    let definition = Definition::new("kangentic_artifact_kit")
        .description(describe.kit())
        .arguments(
            object()
                .field(
                    "fragments",
                    record(string(), string().min(1).max(400))
                        .optional()
                        .describe(fragments_description()),
                )
                .field("taskId", task_id())
                .field("project", project_selector()),
        )
        .access(Access::Mutating);
    let own = artifacts.clone();
    let kit = drawing(definition);
    tools.add_in_project(
        resolver,
        kit,
        Annotate::OtherProjects,
        move |call, project| {
            let own = own.clone();
            async move { own.kit(call, project).await }
        },
    );

    let definition = Definition::new("kangentic_artifact_list")
        .description(describe.list())
        .arguments(
            object()
                .field("taskId", task_id())
                .field("project", project_selector()),
        )
        .access(Access::ReadOnly);
    let list = Forward::to("artifact_list", "Failed to list artifacts")
        .pass(["taskId"])
        .by(&caller);
    tools.forward(resolver, definition, list);

    let definition = Definition::new("kangentic_artifact_read")
        .description(describe.read())
        .arguments(
            object()
                .field(
                    "artifactId",
                    string()
                        .max(40)
                        .describe("The artifact, from kangentic_artifact_list."),
                )
                .field(
                    "version",
                    union([number().int().min(1).into(), literal("original")])
                        .optional()
                        .describe(
                            "A version number, or \"original\" for what the owner brought. Omit for the \
                            newest version.",
                        ),
                )
                .field("taskId", task_id())
                .field("project", project_selector()),
        )
        .access(Access::ReadOnly);
    let read = Forward::to("artifact_read", "Failed to read the artifact")
        .pass(["artifactId", "version", "taskId"])
        .by(&caller);
    tools.forward(resolver, drawing(definition), read);

    let definition = Definition::new("kangentic_artifact_picture")
        .description(describe.picture())
        .arguments(
            object()
                .field(
                    "artifactId",
                    string().max(40).optional().describe(
                        "A saved artifact, from kangentic_artifact_list. Pass this or path, not both.",
                    ),
                )
                .field(
                    "path",
                    string().max(4096).optional().describe(
                        "An absolute path where you work to what is not saved yet: an .html file, or a \
                            folder holding a canvas.json or an index.html, the shapes \
                            kangentic_artifact_save takes. Nothing is saved.",
                    ),
                )
                .field(
                    "version",
                    union([number().int().min(1).into(), literal("original")])
                        .optional()
                        .describe(
                            "With artifactId: a version number, or \"original\". Omit for the newest \
                            version.",
                        ),
                )
                .field(
                    "board",
                    number().int().min(0).optional().describe(
                        "Which board of a canvas, counted from 0 in its canvas.json order. Omit for \
                            the first. A page has one board.",
                    ),
                )
                .field(
                    "file",
                    string().max(240).optional().describe(
                        "An .html file by its path inside the version or folder, like \
                            \"frames/header.html\", pictured as a board of its own. Pass this or board, \
                            not both.",
                    ),
                )
                .field(
                    "width",
                    number().int().optional().describe(
                        "With file: the width to draw it at, in pixels. Omit for the width canvas.json \
                            gives the file, or 1280 when it lists none.",
                    ),
                )
                .field(
                    "selector",
                    string().max(500).optional().describe(
                        "A CSS selector on the board, like \"#pricing .plan-card\". The picture is cut \
                            to the first element it finds.",
                    ),
                )
                .field(
                    "crop",
                    object()
                        .field("x", number())
                        .field("y", number())
                        .field("width", number())
                        .field("height", number())
                        .optional()
                        .describe("A box in the board's own pixels, its top left at 0, 0."),
                )
                .field("steps", array(unknown()).optional().describe(steps_description()))
                .field("taskId", task_id())
                .field("project", project_selector()),
        )
        .access(Access::ReadOnly);
    let picture = Forward::to("artifact_picture", "Failed to save the picture")
        .pass([
            "artifactId",
            "path",
            "version",
            "board",
            "file",
            "width",
            "selector",
            "crop",
            "steps",
            "taskId",
        ])
        .by(&CallFacts {
            save_picture: artifacts.save_picture(),
            ..caller.clone()
        });
    tools.forward(resolver, drawing(definition), picture);

    let definition = Definition::new("kangentic_artifact_rename")
        .description(
            "Rename an artifact: the short title its card shows. Its versions do not change.",
        )
        .arguments(
            object()
                .field(
                    "artifactId",
                    string()
                        .max(40)
                        .describe("The artifact, from kangentic_artifact_list."),
                )
                .field(
                    "name",
                    string().max(200).describe(
                        "Two to four words in sentence case that a person finds it by on the card, \
                            like \"Card links review\". 40 characters at most.",
                    ),
                )
                .field("taskId", task_id())
                .field("project", project_selector()),
        )
        .access(Access::Mutating);
    let rename = Forward::to("artifact_rename", "Failed to rename the artifact")
        .pass(["artifactId", "name", "taskId"])
        .by(&caller);
    tools.forward(resolver, definition, rename);

    let definition = Definition::new("kangentic_artifact_delete")
        .description(
            "Delete a whole artifact, one of its versions, or every version before one. It cannot be \
            undone, so delete only what the owner asked you to. Pass version for one version, olderThan to \
            delete every version before that one, or neither to delete the whole artifact with its \
            Original.",
        )
        .arguments(
            object()
                .field(
                    "artifactId",
                    string()
                        .max(40)
                        .describe("The artifact, from kangentic_artifact_list."),
                )
                .field(
                    "version",
                    number()
                        .int()
                        .min(1)
                        .optional()
                        .describe("The one version to delete."),
                )
                .field(
                    "olderThan",
                    number().int().min(1).optional().describe(
                        "A version the artifact holds: every version before it is deleted, and it \
                            stays.",
                    ),
                )
                .field("taskId", task_id())
                .field("project", project_selector()),
        )
        .access(Access::Mutating);
    let delete = Forward::to("artifact_delete", "Failed to delete")
        .pass(["artifactId", "version", "olderThan", "taskId"])
        .by(&caller);
    tools.forward(resolver, definition, delete);

    let definition = Definition::new("kangentic_artifact_open")
        .description(
            "Show an artifact, at a version when you name one, in the task's Artifacts view, for when the \
            owner asks to see it. The task's window switches to it now if the owner has the task open, \
            else when they next open it. It never opens a window or brings Kangentic forward. It is \
            refused for a task in To Do or Done, where the owner opens the view.",
        )
        .arguments(
            object()
                .field(
                    "artifactId",
                    string()
                        .max(40)
                        .describe("The artifact, from kangentic_artifact_list."),
                )
                .field(
                    "version",
                    union([number().int().min(1).into(), literal("original")])
                        .optional()
                        .describe("A version number, or \"original\". Omit for the newest version."),
                )
                .field("taskId", task_id())
                .field("project", project_selector()),
        )
        .access(Access::Mutating);
    let open = Forward::to("artifact_open", "Failed to show the artifact")
        .pass(["artifactId", "version", "taskId"])
        .by(&caller);
    tools.forward(resolver, definition, open);

    let definition = Definition::new("kangentic_artifact_notes")
        .description(notes_description(Some(role)))
        .arguments(
            object()
                .field(
                    "artifactId",
                    string()
                        .max(40)
                        .describe("The artifact, from kangentic_artifact_list."),
                )
                .field(
                    "version",
                    number()
                        .int()
                        .min(1)
                        .optional()
                        .describe("The version the owner spoke about. Omit for the newest version."),
                )
                .field(
                    "notes",
                    string().max(4000).describe(
                        "The owner's words, as they wrote them: the option they picked, or their notes \
                            on the version.",
                    ),
                )
                .field("taskId", task_id())
                .field(
                    "forEvaluation",
                    boolean().optional().describe(NOTES_FOR_EVALUATION_PARAMETER),
                )
                .field("project", project_selector()),
        )
        .access(Access::Mutating);
    let notes = Forward::to("artifact_notes", "Failed to relay the notes")
        .pass(["artifactId", "version", "notes", "taskId", "forEvaluation"])
        .by(&session);
    tools.forward(resolver, definition, notes);

    let definition = Definition::new("kangentic_design_guide")
        .description(design_guide_description(role, artifacts.caller_task_id.is_some()))
        .arguments(
            object()
                .field(
                    "action",
                    one_of(["read", "add", "replace", "drop"]).describe("What to do with the guide."),
                )
                .field(
                    "rule",
                    string().max(8000).optional().describe(
                        "For add and replace, the whole rule as one paragraph, rewritten so an agent \
                            that never saw the owner's words can follow it on any design. Never the note \
                            copied. 1,200 characters at most.",
                    ),
                )
                .field(
                    "target",
                    string().max(2000).optional().describe(
                        "For replace and drop, the opening words of the rule to change, enough to \
                            match only that one.",
                    ),
                )
                .field(
                    "summary",
                    string().max(400).optional().describe(
                        "For every change, what it says in one line of 60 characters at most, like \
                            \"Recommended option first\". The owner reads it in a notification.",
                    ),
                )
                .field(
                    "noteId",
                    string().max(40).optional().describe(
                        "The id of the owner's note the change comes from, as the message that brought \
                            the notes gives it. A Command Terminal passes none.",
                    ),
                )
                .field(
                    "guideVersion",
                    string().max(40).optional().describe(
                        "For every change, the version of the guide you compared it with: the \"Guide \
                            version\" in your copy, or the one the last answer gave. A change made from \
                            an older copy is refused, and the refusal holds the current guide.",
                    ),
                ),
        )
        .access(Access::Mutating);
    // It has no argument `project`, so it is always the guide of the caller's own.
    let guide = Forward::to("design_guide", "Failed to change the design guide")
        .pass([
            "action",
            "rule",
            "target",
            "summary",
            "noteId",
            "guideVersion",
        ])
        .by(&session);
    tools.forward(resolver, drawing(definition), guide);
}
