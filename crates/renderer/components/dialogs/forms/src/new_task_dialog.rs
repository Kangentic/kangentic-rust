//! The form of a new task. A workflow uses it too, for a task it plans.

use std::cell::{Cell, RefCell};
use std::cmp::Ordering;
use std::collections::HashMap;
use std::rc::Rc;

use dioxus::prelude::*;
use futures_util::future::LocalBoxFuture;
use js_sys::Uint8Array;
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_i18n::t;
use kangentic_shared_content::board::task_description_limit::task_description_overage;
use kangentic_shared_domain::js;
use kangentic_shared_domain::project_boards::board_name_or_first;
use kangentic_shared_domain::workflows::{default_run_settings, permission_modes, refusals};
use kangentic_shared_types::{
    AgentProjectExecutionMode, DEFAULT_AGENT, Number, OrUnknown, PermissionMode, Project,
    ProjectGroup, Task, TaskCreateInput, TaskCreateInputPendingAttachment, TaskRunMode,
    WorkflowTaskInput, WorkflowTaskRunSettings,
};
use kangentic_ui_common::dialogs::attachment_chip_strip::{
    AttachmentChipItem, AttachmentChipStrip,
};
use kangentic_ui_common::dialogs::attachment_utils::{
    MAX_ATTACHMENT_BYTES, is_image_media_type, media_type_extension, pasted_attachment_prefix,
    reserve_next_pasted_index, resolve_media_type,
};
use kangentic_ui_common::dialogs::base_dialog::{BaseDialog, DialogSaveAction, use_close_ref};
use kangentic_ui_common::dialogs::confirm_dialog::{ConfirmDialog, ConfirmVariant};
use kangentic_ui_common::dialogs::dialog_footer_actions::DialogFooterActions;
use kangentic_ui_common::dialogs::dialog_maximize::{
    MaximizeToggleButton, maximized_dialog_layout,
};
use kangentic_ui_common::dialogs::image_compress::compress_clipboard_image;
use kangentic_ui_common::dialogs::priority_labels_row::PriorityLabelsRow;
use kangentic_ui_common::outside::{KeybindingOptions, Outside, use_outside};
use kangentic_ui_common::overlays::image_preview_overlay::ImagePreviewOverlay;
use kangentic_ui_common::page::{self, WebEvent, use_element_ref};
use kangentic_ui_common::text::description_editor::DescriptionEditor;
use kangentic_ui_common::text::name_from_prompt_button::NameFromPromptButton;
use kangentic_ui_hooks::format::read_as_data_url::read_as_data_url;
use kangentic_ui_hooks::git::use_branch_settings::{
    BranchChoice, BranchSettings, BranchSettingsOptions, use_branch_settings,
};
use kangentic_ui_hooks::ipc_error::ipc_failure_toast_fields;
use kangentic_ui_hooks::reactive::{Live, Whole, use_live, use_store};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{FOLDER_OPEN, PENCIL, PLUS, SQUARE_KANBAN};
use kangentic_ui_stores::toasts::{self, NewToast};
use kangentic_ui_stores::window::ToastVariant;
use kangentic_ui_stores::{Running, Shared};
use kangentic_ui_stores_board::screen::{Life, use_effect_on};
use kangentic_ui_utils_text::tasks::worktree_placement::HintPart;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;

use crate::advanced_overrides_section::{AdvancedOverridesBoard, AdvancedOverridesSection};
use crate::app::{DialogsApp, use_dialogs_app};
use crate::combobox::{Combobox, ComboboxOption};
use crate::description_limit_note::DescriptionLimitNote;
use crate::task_branch_row::TaskBranchRow;
use crate::workflow_task_form::{
    TaskBoard, WorkflowTaskInitial, run_settings_from, shows_planned_task_rows,
};

/// The name under which the sessions store keeps that this dialog is maximized.
const NEW_TASK_ENTITY_ID: &str = "new-task-dialog";

/// The size of a file is a `f64` in the browser.
#[expect(clippy::cast_precision_loss, reason = "10 MB is exact")]
const MAX_BYTES: f64 = MAX_ATTACHMENT_BYTES as f64;

/// What the form does differently for a task a workflow plans.
#[derive(Clone, PartialEq)]
pub struct NewTaskWorkflow {
    pub title: Option<String>,
    pub submit_label: Option<String>,
    /// The planned task to change. A new one without it.
    pub initial: Option<WorkflowTaskInitial>,
    pub home_project_id: Option<String>,
    /// Answers whether it was saved. The dialog closes only then.
    pub onsubmit: Callback<WorkflowTaskInput, LocalBoxFuture<'static, bool>>,
}

/// A file that goes with the task once it is created.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingAttachment {
    pub id: String,
    pub filename: String,
    /// In base64. Shared, because the form is copied and compared each time something in it changes.
    pub data: Rc<String>,
    pub media_type: String,
    pub preview_url: String,
}

/// What stands in the form, but for the Branch field, which keeps its own.
#[derive(Debug, Clone, PartialEq)]
pub struct NewTaskDraft {
    pub title: String,
    pub description: String,
    pub priority: i64,
    pub labels: Vec<String>,
    pub attachments: Vec<PendingAttachment>,
    /// The picture that covers the window.
    pub preview: Option<PendingAttachment>,
    pub is_drag_over: bool,
    pub is_submitting: bool,
    pub confirms_discard: bool,
    pub agent_override: String,
    pub model_override: String,
    pub effort_override: String,
    pub permission_override: String,
    pub profile_id: Option<String>,
    pub run_mode: TaskRunMode,
    pub project_id: Option<String>,
    /// The board somebody picked. A change of the project takes it back.
    pub picked_board_id: Option<String>,
}

impl Default for NewTaskDraft {
    fn default() -> Self {
        Self::new(None, &default_run_settings(), None)
    }
}

impl NewTaskDraft {
    /// The form as it opens.
    #[must_use]
    pub fn new(
        initial: Option<&WorkflowTaskInitial>,
        run: &WorkflowTaskRunSettings,
        project_id: Option<String>,
    ) -> Self {
        let text = |text: &Option<String>| text.clone().unwrap_or_default();
        let permission = run.permission_mode.as_ref();
        Self {
            title: initial
                .map(|initial| initial.title.clone())
                .unwrap_or_default(),
            description: initial
                .map(|initial| initial.description.clone())
                .unwrap_or_default(),
            priority: initial
                .and_then(|initial| initial.priority.as_i64())
                .unwrap_or_default(),
            labels: initial
                .map(|initial| initial.labels.clone())
                .unwrap_or_default(),
            attachments: Vec::new(),
            preview: None,
            is_drag_over: false,
            is_submitting: false,
            confirms_discard: false,
            agent_override: text(&run.agent_override),
            model_override: text(&run.model_override),
            effort_override: text(&run.effort_override),
            permission_override: permission
                .map(|mode| mode.as_str().to_owned())
                .unwrap_or_default(),
            profile_id: run.profile_id.clone(),
            run_mode: run.run_mode.known().unwrap_or(TaskRunMode::ColumnSettings),
            project_id,
            picked_board_id: None,
        }
    }
}

/// What sending the form does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sending {
    /// It is on its way already, or something keeps it back.
    Nothing,
    /// The title gets the keyboard, because there is none yet.
    AsksForTitle,
    Goes,
}

impl NewTaskDraft {
    /// `is_held` says that something else keeps it back: a bad branch name, a workflow whose agent works, or a
    /// description that is too long.
    #[must_use]
    pub fn sending(&self, is_held: bool) -> Sending {
        if self.is_submitting {
            Sending::Nothing
        } else if js::trim(&self.title).is_empty() {
            Sending::AsksForTitle
        } else if is_held {
            Sending::Nothing
        } else {
            Sending::Goes
        }
    }
}

/// The Branch field as it opens.
#[must_use]
pub fn branch_from(run: &WorkflowTaskRunSettings) -> BranchChoice {
    BranchChoice {
        base_branch: run.base_branch.clone().unwrap_or_default(),
        custom_branch_name: String::new(),
        use_worktree: run.use_worktree.map(|uses| uses == 1.0),
    }
}

/// A form somebody has already typed in. The app opens none.
#[derive(Debug, Clone, PartialEq)]
pub struct NewTaskStart {
    pub draft: NewTaskDraft,
    pub branch: BranchChoice,
}

fn by_position(left: Number, right: Number) -> Ordering {
    left.partial_cmp(&right).unwrap_or(Ordering::Equal)
}

/// The projects as the sidebar lists them: the ones in no group, then each group's in its order. One whose group is
/// gone comes last, because the sidebar shows it nowhere.
#[must_use]
pub fn projects_in_sidebar_order(
    projects: &[Shared<Project>],
    groups: &[Shared<ProjectGroup>],
) -> Vec<Shared<Project>> {
    if groups.is_empty() {
        return projects.to_vec();
    }
    let mut groups = groups.to_vec();
    groups.sort_by(|left, right| by_position(left.position, right.position));
    let is_ungrouped =
        |project: &&Shared<Project>| project.group_id.as_deref().is_none_or(str::is_empty);
    let mut ordered: Vec<_> = projects.iter().filter(is_ungrouped).cloned().collect();
    for group in &groups {
        let is_in_it = |project: &&Shared<Project>| project.group_id.as_ref() == Some(&group.id);
        let mut in_it: Vec<_> = projects.iter().filter(is_in_it).cloned().collect();
        in_it.sort_by(|left, right| by_position(left.position, right.position));
        ordered.extend(in_it);
    }
    let others: Vec<_> = projects
        .iter()
        .filter(|project| !ordered.contains(project))
        .cloned()
        .collect();
    ordered.extend(others);
    ordered
}

/// Whether closing would lose something. A plain new task does not count its base branch and where it runs, as in
/// the original.
#[must_use]
pub fn is_dirty(
    draft: &NewTaskDraft,
    branch: &BranchChoice,
    before: &NewTaskDraft,
    branch_before: &BranchChoice,
    board: &TaskBoard,
    is_workflow: bool,
) -> bool {
    board.is_changed()
        || js::trim(&draft.title) != js::trim(&before.title)
        || js::trim(&draft.description) != js::trim(&before.description)
        || draft.labels.join("\n") != before.labels.join("\n")
        || draft.priority != before.priority
        || !js::trim(&branch.custom_branch_name).is_empty()
        || !draft.attachments.is_empty()
        || draft.agent_override != before.agent_override
        || draft.model_override != before.model_override
        || draft.effort_override != before.effort_override
        || draft.permission_override != before.permission_override
        || draft.profile_id != before.profile_id
        || draft.run_mode != before.run_mode
        || (is_workflow
            && (draft.project_id != before.project_id
                || js::trim(&branch.base_branch) != branch_before.base_branch
                || branch.use_worktree != branch_before.use_worktree))
}

fn non_empty(text: &str) -> Option<String> {
    (!text.is_empty()).then(|| text.to_owned())
}

fn priority_number(priority: i64) -> Number {
    #[expect(
        clippy::cast_precision_loss,
        reason = "a priority is the place in a short list"
    )]
    let priority = priority as f64;
    Number::new(priority)
}

/// What a workflow saves. The settings of the run are left out for a card that is on a board. `board_id` is `None` for a
/// project with one board.
#[must_use]
pub fn planned_task(
    draft: &NewTaskDraft,
    board_id: Option<String>,
    branch: &BranchChoice,
    has_run_settings: bool,
) -> WorkflowTaskInput {
    let is_mode = |mode: &PermissionMode| mode.as_str() == draft.permission_override;
    let permission_mode = permission_modes()
        .into_iter()
        .find(is_mode)
        .map(OrUnknown::from);
    let when_shown = |value: Option<String>| has_run_settings.then_some(value);
    WorkflowTaskInput {
        title: js::trim(&draft.title).to_owned(),
        description: Some(js::trim(&draft.description).to_owned()),
        labels: Some(draft.labels.clone()),
        priority: Some(priority_number(draft.priority)),
        project_id: when_shown(draft.project_id.clone()),
        board_id: when_shown(board_id).flatten().map(Some),
        base_branch: when_shown(non_empty(js::trim(&branch.base_branch))),
        use_worktree: has_run_settings.then(|| {
            branch
                .use_worktree
                .map(|uses| Number::new(f64::from(u8::from(uses))))
        }),
        run_mode: has_run_settings.then(|| draft.run_mode.into()),
        profile_id: when_shown(draft.profile_id.clone()),
        agent_override: when_shown(non_empty(&draft.agent_override)),
        model_override: when_shown(non_empty(&draft.model_override)),
        effort_override: when_shown(non_empty(&draft.effort_override)),
        permission_mode: has_run_settings.then_some(permission_mode),
    }
}

/// What the board creates. What nobody set is left out.
fn new_task(draft: &NewTaskDraft, branch: &BranchChoice, swimlane_id: &str) -> TaskCreateInput {
    let set = |text: &str| non_empty(text).map(Some);
    let attachments = draft
        .attachments
        .iter()
        .map(|attachment| TaskCreateInputPendingAttachment {
            filename: attachment.filename.clone(),
            data: attachment.data.to_string(),
            media_type: attachment.media_type.clone(),
        });
    let attachments: Vec<_> = attachments.collect();
    TaskCreateInput {
        title: js::trim(&draft.title).to_owned(),
        description: js::trim(&draft.description).to_owned(),
        swimlane_id: swimlane_id.to_owned(),
        labels: (!draft.labels.is_empty()).then(|| draft.labels.clone()),
        priority: (draft.priority > 0).then(|| priority_number(draft.priority)),
        base_branch: non_empty(js::trim(&branch.base_branch)),
        use_worktree: branch.use_worktree.map(Some),
        custom_branch_name: non_empty(js::trim(&branch.custom_branch_name)),
        agent_override: set(&draft.agent_override),
        model_override: set(&draft.model_override),
        effort_override: set(&draft.effort_override),
        permission_mode: non_empty(&draft.permission_override)
            .map(|mode| Some(OrUnknown::from_text(&mode))),
        profile_id: draft.profile_id.as_deref().and_then(set),
        run_mode: Some(draft.run_mode.into()),
        pending_attachments: (!attachments.is_empty()).then_some(attachments),
        external_id: None,
        external_source: None,
        external_repository: None,
        external_url: None,
        issue_links: None,
        auto_command: None,
        automations_disabled: None,
        artifacts: None,
        artifact_source: None,
        dismissed_artifacts: None,
        created_at: None,
        workflow: None,
    }
}

/// A file the person pasted or dropped.
pub struct LocalFile {
    pub name: String,
    /// What the browser calls its type. Often empty.
    pub browser_type: String,
    pub size: f64,
    /// Reads it. The failure is only for the log.
    pub bytes: Box<dyn FnOnce() -> LocalBoxFuture<'static, Result<Vec<u8>, String>>>,
    /// Makes the address its picture is shown from.
    pub preview_url: Box<dyn FnOnce() -> String>,
}

impl From<web_sys::File> for LocalFile {
    fn from(file: web_sys::File) -> Self {
        let read = file.clone();
        Self {
            name: file.name(),
            browser_type: file.type_(),
            size: file.size(),
            bytes: Box::new(move || {
                Box::pin(async move {
                    let bytes = JsFuture::from(read.array_buffer()).await;
                    let bytes = bytes.map_err(|error| format!("{error:?}"))?;
                    Ok(Uint8Array::new(&bytes).to_vec())
                })
            }),
            preview_url: Box::new(move || {
                web_sys::Url::create_object_url_with_blob(&file).unwrap_or_default()
            }),
        }
    }
}

/// A file from the clipboard.
pub struct PastedFile {
    pub name: String,
    pub browser_type: String,
    /// The file to attach: a big picture comes out smaller.
    pub made_smaller: LocalBoxFuture<'static, LocalFile>,
}

/// Lets go of the pictures. One that is gone already does nothing.
fn revoke(attachments: &[PendingAttachment]) {
    if page::window().is_none() {
        return;
    }
    for attachment in attachments {
        if web_sys::Url::revoke_object_url(&attachment.preview_url).is_err() {
            tracing::warn!("a picture's address could not be let go of");
        }
    }
}

/// The form while it is open, and what can be done with it. A clone is the same one.
#[derive(Clone)]
pub struct NewTaskForm {
    app: DialogsApp,
    outside: Rc<dyn Outside>,
    draft: Live<NewTaskDraft>,
    next_id: Rc<Cell<u32>>,
    /// The highest number given to a pasted file, by the start of its name. Its file may not be read yet.
    issued: Rc<RefCell<HashMap<&'static str, u64>>>,
}

impl NewTaskForm {
    #[must_use]
    pub fn new(app: DialogsApp, outside: Rc<dyn Outside>, draft: NewTaskDraft) -> Self {
        Self {
            app,
            outside,
            draft: Live::new(Whole(draft)),
            next_id: Rc::default(),
            issued: Rc::default(),
        }
    }

    #[must_use]
    pub fn draft(&self) -> NewTaskDraft {
        self.draft.get().0.clone()
    }

    fn change(&self, change: impl FnOnce(&mut NewTaskDraft)) {
        self.draft.set(|draft| change(&mut draft.0));
    }

    /// A handler that puts what it hears in the draft.
    fn setter<T: 'static>(
        &self,
        put: impl Fn(&mut NewTaskDraft, T) + 'static,
    ) -> impl Fn(T) + 'static {
        let form = self.clone();
        move |value| form.change(|draft| put(draft, value))
    }

    fn warn(&self, title: String, message: String) {
        let toast = NewToast::timed(ToastVariant::Warning, title, message);
        self.app.window.add_toast(toast);
    }

    /// Attaches a file under its own name.
    pub fn add_file(&self, file: LocalFile) -> Running<()> {
        let form = self.clone();
        self.app.start(async move { form.add(file, None).await })
    }

    /// Attaches a file, under `filename` when there is one.
    async fn add(&self, file: LocalFile, filename: Option<String>) {
        if file.size > MAX_BYTES {
            self.warn(
                t!("File too large"),
                t!(
                    "\"{oversizedFileName}\" is over the 10 MB limit.",
                    oversizedFileName = file.name
                ),
            );
            return;
        }
        let media_type = resolve_media_type(&file.name, &file.browser_type);
        let bytes = match (file.bytes)().await {
            Ok(bytes) => bytes,
            Err(error) => {
                tracing::error!("Failed to read attachment: {error}");
                self.warn(
                    t!("Couldn't attach file"),
                    t!("\"{fileName}\" could not be read.", fileName = file.name),
                );
                return;
            }
        };
        // As in the original, nobody lets go of the picture of a file that is read after the form is gone.
        let data_url = read_as_data_url(&bytes, &file.browser_type);
        let number = self.next_id.replace(self.next_id.get() + 1);
        let attachment = PendingAttachment {
            id: format!("pending-{number}"),
            filename: filename
                .filter(|name| !name.is_empty())
                .unwrap_or(file.name),
            // What stands between the first two commas, as in the original.
            data: Rc::new(data_url.split(',').nth(1).unwrap_or_default().to_owned()),
            media_type,
            preview_url: (file.preview_url)(),
        };
        self.change(|draft| draft.attachments.push(attachment));
    }

    fn remove(&self, id: &str) {
        let (removed, kept): (Vec<_>, Vec<_>) = self
            .draft()
            .attachments
            .into_iter()
            .partition(|attachment| attachment.id == id);
        revoke(&removed);
        self.change(|draft| draft.attachments = kept);
    }

    /// Attaches files from the clipboard. Each gets the next number for its kind at once, before any is read.
    pub fn add_pasted(&self, files: impl IntoIterator<Item = PastedFile>) {
        for file in files {
            let media_type = resolve_media_type(&file.name, &file.browser_type);
            let prefix = pasted_attachment_prefix(&media_type);
            let own_extension = file
                .name
                .rfind('.')
                .map(|start| file.name[start..].to_owned());
            let fallback_extension = media_type_extension(&media_type)
                .map(str::to_owned)
                .or(own_extension)
                .unwrap_or_else(|| ".bin".to_owned());
            let attachments = self.draft().attachments;
            let names: Vec<&str> = attachments
                .iter()
                .map(|attachment| attachment.filename.as_str())
                .collect();
            let highest = self.issued.borrow().get(prefix).copied().unwrap_or(0);
            let index = reserve_next_pasted_index(prefix, &names, highest);
            self.issued.borrow_mut().insert(prefix, index);
            let form = self.clone();
            drop(self.app.start(async move {
                let file = file.made_smaller.await;
                let media_type = resolve_media_type(&file.name, &file.browser_type);
                let extension = media_type_extension(&media_type).unwrap_or(&fallback_extension);
                let filename = format!("{prefix}{index}{extension}");
                form.add(file, Some(filename)).await;
            }));
        }
    }

    /// Text goes where it always goes.
    fn paste(&self, event: &ClipboardEvent) {
        let web = event
            .web()
            .and_then(|event| event.dyn_into::<web_sys::ClipboardEvent>().ok());
        let Some(items) = web
            .and_then(|event| event.clipboard_data())
            .map(|data| data.items())
        else {
            return;
        };
        let items = (0..items.length()).filter_map(|index| items.get(index));
        let files = items
            .filter(|item| item.kind() == "file")
            .filter_map(|item| item.get_as_file().ok().flatten());
        let files: Vec<PastedFile> = files
            .map(|file| {
                let outside = Rc::clone(&self.outside);
                PastedFile {
                    name: file.name(),
                    browser_type: file.type_(),
                    made_smaller: Box::pin(async move {
                        compress_clipboard_image(&*outside, file).await.file.into()
                    }),
                }
            })
            .collect();
        if !files.is_empty() {
            event.prevent_default();
        }
        self.add_pasted(files);
    }

    fn set_drag_over(&self, event: &DragEvent, is_over: bool) {
        event.prevent_default();
        page::stop(event);
        self.change(|draft| draft.is_drag_over = is_over);
    }

    fn drop_files(&self, event: &DragEvent, takes_files: bool) {
        self.set_drag_over(event, false);
        let web = event
            .web()
            .and_then(|event| event.dyn_into::<web_sys::DragEvent>().ok());
        let files = web.and_then(|event| event.data_transfer()?.files());
        let Some(files) = files.filter(|_| takes_files) else {
            return;
        };
        for file in (0..files.length()).filter_map(|index| files.get(index)) {
            drop(self.add_file(file.into()));
        }
    }

    /// Puts a planned task on the board of another project, which has branches and profiles of its own.
    pub fn change_project(&self, next: String, settings: &BranchSettings) {
        if next.is_empty() || Some(&next) == self.draft.get().0.project_id.as_ref() {
            return;
        }
        self.change(|draft| {
            draft.project_id = Some(next);
            draft.picked_board_id = None;
            draft.profile_id = None;
        });
        settings.set_base_branch("");
    }

    /// Whether a dialog may close now. One with something in it asks first.
    #[must_use]
    pub fn may_close(&self, is_dirty: bool) -> bool {
        if self.draft.get().0.confirms_discard {
            return false;
        }
        if is_dirty {
            self.change(|draft| draft.confirms_discard = true);
        }
        !is_dirty
    }

    fn tell_created(
        &self,
        title: &str,
        project_id: Option<String>,
        task: &Task,
        lane_name: Option<&str>,
    ) {
        let message = match lane_name {
            Some(lane) => t!(
                "\"{taskTitle}\" is in {openBoardLaneName}.",
                taskTitle = title,
                openBoardLaneName = lane
            ),
            None => t!("\"{taskTitle}\" is on the board.", taskTitle = title),
        };
        let on_open = project_id.filter(|id| !id.is_empty()).map(|project_id| {
            let (app, task_id) = (self.app.clone(), task.id.clone());
            toasts::Callback::new(move || app.window.open_task(&project_id, &task_id))
        });
        self.app.window.add_toast(NewToast {
            on_open,
            ..NewToast::timed(ToastVariant::Info, t!("Task created"), message)
        });
    }

    fn tell_not_created(&self, error: &CaughtError) {
        self.outside
            .report_renderer_failure("new_task", "create", error);
        tracing::error!("[NewTaskDialog] Failed to create task: {}", error.message);
        let fields = ipc_failure_toast_fields(error);
        self.app.window.add_toast(NewToast {
            reported: fields.reported,
            ..NewToast::timed(
                ToastVariant::Error,
                t!("Couldn't create task"),
                fields.message,
            )
        });
    }

    /// Creates the task on the open board, whether or not the dialog stays open meanwhile.
    pub fn create(
        &self,
        branch: &BranchChoice,
        swimlane_id: &str,
        onclose: impl FnOnce() + 'static,
    ) -> Running<()> {
        let form = self.clone();
        let draft = self.draft();
        let input = new_task(&draft, branch, swimlane_id);
        let board = self.app.board.get();
        let lane = board.swimlanes.iter().find(|lane| lane.id == swimlane_id);
        let lane_name = lane.map(|lane| lane.name.clone());
        self.app.start(async move {
            form.change(|draft| draft.is_submitting = true);
            // Read before the wait, because another project can be opened during it.
            let project_id = form.app.projects.get().current_id().map(str::to_owned);
            let title = input.title.clone();
            match form.app.board.create_task(input).await {
                Ok(task) => {
                    revoke(&draft.attachments);
                    form.tell_created(&title, project_id, &task, lane_name.as_deref());
                    onclose();
                }
                Err(error) => form.tell_not_created(&error),
            }
            form.change(|draft| draft.is_submitting = false);
        })
    }

    /// Hands the task to the workflow.
    pub fn plan(
        &self,
        saving: LocalBoxFuture<'static, bool>,
        onclose: impl FnOnce() + 'static,
    ) -> Running<()> {
        let form = self.clone();
        self.app.start(async move {
            form.change(|draft| draft.is_submitting = true);
            if saving.await {
                onclose();
            }
            form.change(|draft| draft.is_submitting = false);
        })
    }
}

/// The parts of the Branch field's hint.
pub fn drawn_hint(parts: Vec<HintPart>) -> Element {
    rsx! {
        for part in parts {
            match part {
                HintPart::Text(text) => rsx! { {text} },
                HintPart::Branch(name) => rsx! {
                    span { class: "whitespace-nowrap font-mono text-fg-faint", {name} }
                },
            }
        }
    }
}

fn title_icon(is_edit: bool) -> Element {
    if is_edit {
        rsx! {
            Icon {
                icon: PENCIL,
                size: 14.0,
                class: "text-fg-muted",
                "data-testid": "new-task-dialog-edit-icon",
            }
        }
    } else {
        rsx! {
            Icon {
                icon: PLUS,
                size: 14.0,
                class: "text-fg-muted",
                "data-testid": "new-task-dialog-add-icon",
            }
        }
    }
}

/// Closes the form for whoever opened it.
///
/// An `EventHandler` is gone with the form itself. A task that is saved after its form was closed still calls this, as
/// in the original: that closes a second form opened meanwhile.
///
/// - [`use_close_form`] is for a component that keeps in a signal whether the form is open, as `Swimlane` and
///   `WorkflowsView` do. Once that component is gone it does nothing, as setting the state of one does in React.
/// - [`CloseForm::of_store`] is for one that only changes a store, as `dismissNewTask` of `KanbanBoard` does. It
///   works for good, so the board does not show the form again when it comes back.
#[derive(Clone)]
pub struct CloseForm {
    /// The component whose signals it changes.
    owner: Option<Life>,
    close: Rc<RefCell<Box<dyn FnMut()>>>,
}

impl PartialEq for CloseForm {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.close, &other.close)
    }
}

impl CloseForm {
    /// One that outlives the component that makes it, so it may change no signal of that component. Make it once, in
    /// `use_hook`: another one is another property, and the form is drawn again for it.
    pub fn of_store(close: impl FnMut() + 'static) -> Self {
        Self {
            owner: None,
            close: Rc::new(RefCell::new(Box::new(close))),
        }
    }

    pub fn call(&self) {
        if !self.owner.as_ref().is_some_and(Life::is_over) {
            (self.close.borrow_mut())();
        }
    }
}

/// What closes a [`NewTaskDialog`] of the component that calls this, for as long as that component is there.
pub fn use_close_form(close: impl FnMut() + 'static) -> CloseForm {
    let (form, _end) = use_hook(|| {
        let owner = Life::default();
        let end = Rc::new(owner.clone().end_on_drop());
        let form = CloseForm {
            owner: Some(owner),
            ..CloseForm::of_store(|| {})
        };
        (form, end)
    });
    *form.close.borrow_mut() = Box::new(close);
    form
}

/// Makes a task in a column of the open board, or with `workflow` one that a workflow plans.
#[component]
pub fn NewTaskDialog(
    /// The column a new task goes to.
    swimlane_id: String,
    onclose: CloseForm,
    workflow: Option<NewTaskWorkflow>,
    /// Only for a page that shows a form in use.
    start: Option<NewTaskStart>,
) -> Element {
    let app = use_dialogs_app();
    let outside = use_outside();
    let is_workflow = workflow.is_some();
    let initial = workflow
        .as_ref()
        .and_then(|workflow| workflow.initial.clone());
    let current_project = use_store(app.projects.store(), |projects| {
        projects.current_project.clone()
    });
    let projects = use_store(app.projects.store(), |projects| projects.projects.clone());
    let groups = use_store(app.projects.store(), |projects| projects.groups.clone());
    let is_maximized = use_store(&app.sessions, |sessions| {
        sessions.maximized_tasks.contains(NEW_TASK_ENTITY_ID)
    });
    let workflow_id = use_store(&app.workflows, |workflows| {
        workflows.selected_workflow_id.clone()
    });
    let is_board_manager_open = use_store(app.board.store(), |board| board.board_manager_open);
    let is_settings_open = use_store(app.configs.store(), |configs| configs.settings_open);

    let home_project_id = workflow
        .as_ref()
        .and_then(|workflow| workflow.home_project_id.clone())
        .or_else(|| current_project.as_ref().map(|project| project.id.clone()));
    let initial_project_id = initial
        .as_ref()
        .and_then(|initial| initial.project_id.clone())
        .or(home_project_id);
    let initial_run =
        use_hook(|| run_settings_from(initial.as_ref().map(|initial| &initial.run_settings)));
    let before = NewTaskDraft::new(initial.as_ref(), &initial_run, initial_project_id);
    let branch_before = branch_from(&initial_run);
    let form = use_hook(|| {
        let draft = start
            .as_ref()
            .map_or_else(|| before.clone(), |start| start.draft.clone());
        NewTaskForm::new(app.clone(), outside.clone(), draft)
    });
    let draft = use_live(&form.draft);
    let shows_rows = shows_planned_task_rows(is_workflow, initial.as_ref());

    let task_project = projects
        .iter()
        .find(|project| Some(&project.id) == draft.project_id.as_ref())
        .cloned()
        .or_else(|| current_project.clone());
    // A Workflows window of its own hears of no change of the boards, so the form reads them as it opens.
    use_effect_on((), {
        let projects = app.projects.clone();
        move |()| {
            if is_workflow {
                drop(projects.load_boards());
            }
        }
    });
    let task_project_id = draft.project_id.clone().filter(|_| is_workflow);
    let boards = use_store(app.projects.store(), {
        let id = task_project_id.clone();
        move |projects| {
            let boards = projects.boards_of(id.as_deref()?);
            boards.map(<[_]>::to_vec)
        }
    });
    let boards = boards.unwrap_or_default();
    let planned_board_id = initial
        .as_ref()
        .and_then(|initial| initial.board_id.as_deref())
        .filter(|_| draft.project_id == before.project_id);
    let board = TaskBoard::of(&boards, planned_board_id, draft.picked_board_id.as_deref());
    let facts = app
        .elsewhere
        .use_task_board_facts(task_project_id.as_deref(), board.id.as_deref());
    let is_agent_working = app
        .elsewhere
        .use_workflow_agent_working(workflow_id.as_deref().filter(|_| is_workflow));
    let held_reason = (is_workflow && is_agent_working).then(|| refusals::agent_working().show());
    let open_lane = use_store(app.board.store(), {
        let swimlane_id = swimlane_id.clone();
        move |board| {
            let mut lanes = board.swimlanes.iter();
            lanes.find(|lane| lane.id == swimlane_id).cloned()
        }
    });
    let (lane, project) = if is_workflow {
        (&facts.todo_lane, &facts.project)
    } else {
        (&open_lane, &current_project)
    };
    let resolved_agent = [
        Some(draft.agent_override.as_str()),
        lane.as_ref()
            .and_then(|lane| lane.agent_override.as_deref()),
        project
            .as_ref()
            .map(|project| project.default_agent.as_str()),
    ]
    .into_iter()
    .flatten()
    .find(|agent| !agent.is_empty())
    .unwrap_or(DEFAULT_AGENT);
    let execution = facts.agent_execution.get(resolved_agent);
    let remote_agent = execution
        .is_some_and(|execution| execution.mode.known() == Some(AgentProjectExecutionMode::Remote));
    let project_path = if is_workflow {
        &task_project
    } else {
        &current_project
    };
    let project_path = project_path.as_ref().map(|project| project.path.clone());
    let first_branch = start.map_or_else(|| branch_before.clone(), |start| start.branch);
    let branch = use_branch_settings(
        first_branch,
        &BranchSettingsOptions {
            title: draft.title.clone(),
            worktrees_enabled: facts.worktrees_enabled,
            default_base_branch: facts.default_base_branch.clone(),
            active: true,
            probes_folder: None,
            project_path: project_path.clone(),
            project_id: draft.project_id.clone().filter(|_| is_workflow),
            remote_agent,
        },
    );
    let choice = BranchChoice {
        base_branch: branch.base_branch.clone(),
        custom_branch_name: branch.custom_branch_name.clone(),
        use_worktree: branch.use_worktree,
    };

    let overage = task_description_overage(
        js::trim(&draft.description),
        initial.as_ref().map(|initial| initial.description.as_str()),
    );
    let has_branch_error = branch.branch_name_error.is_some();
    let is_held = has_branch_error || held_reason.is_some() || overage > 0;
    let is_dirty = is_dirty(
        &draft,
        &choice,
        &before,
        &branch_before,
        &board,
        is_workflow,
    );

    let title_field = use_element_ref();
    let form_element = use_element_ref();
    let close_ref = use_close_ref();
    let toggle_maximized = use_callback({
        let sessions = app.sessions.clone();
        move |()| {
            sessions.set(|sessions| sessions.toggle_maximized(NEW_TASK_ENTITY_ID));
        }
    });
    let ask_to_close = use_callback({
        let form = form.clone();
        move |()| form.may_close(is_dirty)
    });
    let close_animated = use_callback({
        let close_ref = close_ref.clone();
        move |()| close_ref.close()
    });
    let save = use_callback({
        let form_element = form_element.clone();
        move |()| {
            let element = form_element.get();
            let element =
                element.and_then(|element| element.dyn_into::<web_sys::HtmlFormElement>().ok());
            if element.is_some_and(|element| element.request_submit().is_err()) {
                tracing::error!("the form of a new task could not be sent");
            }
        }
    });
    let focus_title = {
        let title_field = title_field.clone();
        move || {
            if let Some(field) = title_field.get() {
                page::focus(&field);
            }
        }
    };
    use_effect_on((), {
        let focus_title = focus_title.clone();
        move |()| focus_title()
    });
    outside.use_keybinding(
        "panel.maximize",
        KeybindingOptions {
            enabled: true,
            capture: true,
            on_document: false,
        },
        use_callback(move |_: web_sys::Event| toggle_maximized.call(())),
    );
    outside.use_keybinding(
        "panel.close",
        KeybindingOptions {
            enabled: !is_board_manager_open && !is_settings_open,
            capture: true,
            on_document: false,
        },
        use_callback(move |_: web_sys::Event| close_animated.call(())),
    );
    use_drop({
        let form = form.clone();
        move || revoke(&form.draft().attachments)
    });
    page::use_document_capture(draft.preview.is_some(), "keydown", {
        let form = form.clone();
        move |event| {
            if page::is_key(&event, "Escape") {
                event.stop_propagation();
                form.change(|draft| draft.preview = None);
            }
        }
    });

    let submit = {
        let (form, workflow, choice) = (form.clone(), workflow.clone(), choice.clone());
        let board_id = board.id.clone();
        let (swimlane_id, onclose) = (swimlane_id.clone(), onclose.clone());
        move |event: FormEvent| {
            event.prevent_default();
            let draft = form.draft();
            match draft.sending(is_held) {
                Sending::Nothing => return,
                Sending::AsksForTitle => {
                    focus_title();
                    return;
                }
                Sending::Goes => {}
            }
            let onclose = onclose.clone();
            let close = move || onclose.call();
            drop(match &workflow {
                Some(workflow) => {
                    let planned = planned_task(&draft, board_id.clone(), &choice, shows_rows);
                    let saving = workflow.onsubmit.call(planned);
                    form.plan(saving, close)
                }
                None => form.create(&choice, &swimlane_id, close),
            });
        }
    };

    let layout = maximized_dialog_layout(is_maximized, "w-[840px] max-w-[90vw]");
    let workflow_title = workflow
        .as_ref()
        .and_then(|workflow| workflow.title.clone());
    let title = workflow_title.unwrap_or_else(|| t!("New Task"));
    let submit_label = workflow
        .as_ref()
        .and_then(|workflow| workflow.submit_label.clone());
    let submit_label = submit_label.unwrap_or_else(|| t!("Create"));
    let too_long = (overage > 0).then(|| t!("The description is too long to start an agent with."));
    let project_options: Vec<_> = if shows_rows {
        let ordered = projects_in_sidebar_order(&projects, &groups);
        let ordered = ordered.iter();
        ordered
            .map(|project| ComboboxOption::new(&project.id, &project.name))
            .collect()
    } else {
        Vec::new()
    };
    let board_options: Vec<_> = boards
        .iter()
        .map(|board| ComboboxOption::new(&board.id, board_name_or_first(board.name.as_deref())))
        .collect();
    let chips: Vec<_> = draft
        .attachments
        .iter()
        .map(|attachment| AttachmentChipItem {
            id: attachment.id.clone(),
            filename: attachment.filename.clone(),
            media_type: attachment.media_type.clone(),
            preview_url: Some(attachment.preview_url.clone()),
        })
        .collect();
    let preview = draft
        .preview
        .clone()
        .filter(|attachment| is_image_media_type(&attachment.media_type));

    let change_project = {
        let (form, settings) = (form.clone(), branch.settings.clone());
        move |next: String| form.change_project(next, &settings)
    };
    let open_attachment = {
        let form = form.clone();
        move |id: String| {
            let opened = form.draft().attachments.into_iter().find(|attachment| {
                attachment.id == id && is_image_media_type(&attachment.media_type)
            });
            if opened.is_some() {
                form.change(|draft| draft.preview = opened);
            }
        }
    };
    let (dragged, left, dropped, pasted) = (form.clone(), form.clone(), form.clone(), form.clone());
    let (removes, discards, keeps, uncovers) =
        (form.clone(), form.clone(), form.clone(), form.clone());
    let settings = branch.settings.clone();
    let set_base_branch = use_callback({
        let settings = settings.clone();
        move |name: String| settings.set_base_branch(&name)
    });
    let set_use_worktree = use_callback({
        let settings = settings.clone();
        move |uses: bool| settings.set_use_worktree(Some(uses))
    });
    let set_custom_branch_name =
        use_callback(move |name: String| settings.set_custom_branch_name(&name));
    let runs = rsx! {
        AdvancedOverridesSection {
            swimlane_id: swimlane_id.clone(),
            run_mode: draft.run_mode,
            set_run_mode: form.setter(|draft, mode| draft.run_mode = mode),
            agent_override: draft.agent_override.clone(),
            set_agent_override: form.setter(|draft, agent| draft.agent_override = agent),
            model_override: draft.model_override.clone(),
            set_model_override: form.setter(|draft, model| draft.model_override = model),
            effort_override: draft.effort_override.clone(),
            set_effort_override: form.setter(|draft, effort| draft.effort_override = effort),
            permission_override: draft.permission_override.clone(),
            set_permission_override: form.setter(|draft, mode| draft.permission_override = mode),
            profile_id: draft.profile_id.clone(),
            set_profile_id: form.setter(|draft, profile| draft.profile_id = profile),
            board: is_workflow.then(|| AdvancedOverridesBoard {
                project: facts.project.clone(),
                lane: facts.todo_lane.clone(),
                board_profiles: facts.board_profiles.clone(),
                permission_mode: facts.permission_mode.clone(),
                is_open_board: facts.is_open_board,
                is_loading: facts.is_loading,
            }),
        }
    };

    rsx! {
        form {
            onmounted: move |event| form_element.keep(&event),
            onsubmit: submit,
            BaseDialog {
                onclose: {
                    let onclose = onclose.clone();
                    move |()| onclose.call()
                },
                close_ref,
                save: DialogSaveAction {
                    onsave: save,
                    disabled: draft.is_submitting || is_held || draft.preview.is_some(),
                },
                onheaderdoubleclick: toggle_maximized,
                oncloserequest: ask_to_close,
                test_id: "new-task-dialog",
                suppress_escape: is_board_manager_open || is_settings_open,
                title: rsx! {
                    {title}
                },
                icon: title_icon(initial.is_some()),
                header_right: rsx! {
                    MaximizeToggleButton { is_maximized, ontoggle: toggle_maximized }
                },
                class: layout.dialog_class,
                backdrop_position_class: layout.backdrop_position_class,
                backdrop_class: layout.backdrop_class,
                content_radius_class: layout.content_radius_class,
                body_class: "flex-1 flex flex-col",
                close_hotkey_action_id: "panel.close",
                footer: rsx! {
                    DialogFooterActions {
                        oncancel: close_animated,
                        submit_label,
                        busy: draft.is_submitting,
                        disabled: is_held,
                        disabled_reason: held_reason.or(too_long),
                    }
                },
                div {
                    class: "space-y-3 relative flex flex-col flex-1",
                    ondragover: move |event| dragged.set_drag_over(&event, !is_workflow),
                    ondragleave: move |event| left.set_drag_over(&event, false),
                    ondrop: move |event| dropped.drop_files(&event, !is_workflow),
                    if shows_rows {
                        div { class: "flex items-center gap-2",
                            Combobox {
                                value: draft.project_id.clone().unwrap_or_default(),
                                onchange: change_project,
                                options: project_options,
                                allow_clear: false,
                                leading_icon: rsx! {
                                    Icon { icon: FOLDER_OPEN, size: 14.0 }
                                },
                                class: "flex-1 min-w-0",
                                test_id: "workflow-task-project",
                            }
                            if let Some(board_id) = board.id.clone() {
                                Combobox {
                                    value: board_id,
                                    onchange: form.setter(|draft, id| draft.picked_board_id = Some(id)),
                                    options: board_options,
                                    allow_clear: false,
                                    leading_icon: rsx! {
                                        Icon { icon: SQUARE_KANBAN, size: 14.0 }
                                    },
                                    class: "flex-1 min-w-0",
                                    test_id: "workflow-task-board",
                                }
                            }
                        }
                        div {
                            class: "-mx-4 border-t border-edge",
                            role: "separator",
                            "data-testid": "workflow-task-project-divider",
                        }
                    }
                    div { class: "flex items-center gap-2",
                        input {
                            onmounted: move |event| title_field.keep(&event),
                            r#type: "text",
                            placeholder: t!("Task title"),
                            value: draft.title.clone(),
                            oninput: {
                                let set_title = form.setter(|draft, title| draft.title = title);
                                move |event: FormEvent| set_title(event.value())
                            },
                            class: "flex-1 min-w-0 bg-surface-control border border-edge-input rounded px-3 py-2 text-sm text-fg placeholder-fg-faint focus:outline-none focus:border-accent",
                        }
                        NameFromPromptButton {
                            description: draft.description.clone(),
                            ontitle: form.setter(|draft, title| draft.title = title),
                        }
                    }
                    DescriptionEditor {
                        value: draft.description.clone(),
                        onchange: form.setter(|draft, description| draft.description = description),
                        onpaste: move |event| {
                            if !is_workflow {
                                pasted.paste(&event);
                            }
                        },
                        test_id: "task-description",
                        mention_search_cwd: project_path,
                        class: "flex-1",
                    }
                    DescriptionLimitNote { overage: i64::try_from(overage).unwrap_or(i64::MAX) }
                    if !is_workflow {
                        AttachmentChipStrip {
                            attachments: chips,
                            onopen: open_attachment,
                            onremove: move |id: String| removes.remove(&id),
                        }
                    }
                    PriorityLabelsRow {
                        priority: draft.priority,
                        onprioritychange: form.setter(|draft, priority| draft.priority = priority),
                        labels: draft.labels.clone(),
                        onlabelschange: form.setter(|draft, labels| draft.labels = labels),
                        test_id_prefix: "task-",
                    }
                    if !is_workflow {
                        TaskBranchRow {
                            custom_branch_name: branch.custom_branch_name,
                            set_custom_branch_name,
                            branch_placeholder: branch.branch_placeholder,
                            branch_name_error: branch.branch_name_error.map(|error| error.show()),
                            branch_hint: drawn_hint(branch.branch_hint),
                            base_branch: branch.base_branch.clone(),
                            set_base_branch,
                            default_base_branch: facts.default_base_branch.clone(),
                            effective_worktree: branch.effective_worktree,
                            set_use_worktree,
                            show_worktree: facts.worktrees_enabled,
                            worktree_blocker: branch.blocker,
                        }
                        {runs.clone()}
                    }
                    if shows_rows {
                        TaskBranchRow {
                            base_branch: branch.base_branch,
                            set_base_branch,
                            default_base_branch: facts.default_base_branch,
                            effective_worktree: branch.effective_worktree,
                            set_use_worktree,
                            show_worktree: facts.worktrees_enabled,
                            worktree_blocker: branch.blocker,
                            project_id: draft.project_id,
                        }
                        {runs}
                    }
                    if draft.is_drag_over {
                        div { class: "absolute inset-0 bg-accent/10 border-2 border-dashed border-accent rounded-lg flex items-center justify-center z-10 pointer-events-none",
                            span { class: "text-sm text-accent-fg font-medium", {t!("Drop files here")} }
                        }
                    }
                }
            }
        }
        if draft.confirms_discard {
            ConfirmDialog {
                title: t!("Discard unsaved changes?"),
                variant: ConfirmVariant::Warning,
                confirm_label: t!("Discard"),
                cancel_label: t!("Keep editing"),
                message: if initial.is_some() {
                    t!("Closing now will discard your changes to this task.")
                } else {
                    t!("Closing now will discard this new task and its unsaved changes.")
                },
                onconfirm: move |_| {
                    discards.change(|draft| draft.confirms_discard = false);
                    onclose.call();
                },
                oncancel: move |()| keeps.change(|draft| draft.confirms_discard = false),
            }
        }
        if let Some(attachment) = preview {
            ImagePreviewOverlay {
                url: attachment.preview_url,
                filename: attachment.filename,
                onclose: move |()| uncovers.change(|draft| draft.preview = None),
            }
        }
    }
}
