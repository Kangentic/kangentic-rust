//! What `../original/walk.ts` plays on, made of the port's components: the stage of `../original/main.tsx`.
//! `tests/walks.rs` plays the same walks on it with no browser.

#[path = "held_app.rs"]
mod held_app;

use std::cell::RefCell;
use std::collections::VecDeque;
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};

use dioxus::prelude::*;
use indexmap::IndexMap;
use kangentic_core_link::Failure;
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::{
    AgentDetectionInfo, AppConfig, AppConfigAutomation, AppConfigBacklogPriority, BacklogTask,
    BoardConnectPrefill, ImportSource, LinkClickTarget, Swimlane, Task, TaskIssueLink,
    TaskIssueLinkChanges,
};
use kangentic_ui_backlog::backlog_dialogs::BacklogDialogs;
use kangentic_ui_backlog::import::import_dialog::ImportDialog;
use kangentic_ui_backlog::import::import_popover::ImportPopover;
use kangentic_ui_backlog::import::import_providers::{
    PROVIDERS, ProviderSetupDialogProps, SignInKind, SourcePicker, SourcePickerProps,
};
use kangentic_ui_backlog::issue_links::issue_kebab_items::IssueKebabItems;
use kangentic_ui_backlog::issue_links::issue_link_draft::IssueLinkEdit;
use kangentic_ui_backlog::issue_links::issues_field::IssuesField;
use kangentic_ui_backlog::issue_links::pending_issue_lookups::pending_issue_lookup;
use kangentic_ui_backlog::manage_labels::labels_popover::LabelsPopover;
use kangentic_ui_backlog::manage_labels::priorities_popover::PrioritiesPopover;
use kangentic_ui_backlog::stores::{BacklogStores, use_backlog_stores};
use kangentic_ui_backlog::view::backlog_context_menu::BacklogContextMenu;
use kangentic_ui_backlog::view::backlog_view::BacklogView;
use kangentic_ui_backlog::view::page_text::PageText;
use kangentic_ui_backlog::view::use_backlog_columns::{
    ColumnsInput, backlog_min_table_width, use_backlog_columns,
};
use kangentic_ui_common::asking::{Host, go_on, use_life};
use kangentic_ui_common::controls::kebab_menu::KebabMenu;
use kangentic_ui_common::issue_links::issue_links_focus::request_issue_links_focus;
use kangentic_ui_common::layout::data_table::{SortDirection, SortValue, column_cell_props};
use kangentic_ui_common::messages::open_external;
use kangentic_ui_common::outside::{
    DescriptionMentions, DescriptionMentionsOptions, KeybindingOptions, LinkOpener, Outside,
    use_outside_provider,
};
use kangentic_ui_common::overlays::popover_position::{PopoverOptions, PopoverPlacement};
use kangentic_ui_common::overlays::tooltip::TooltipRow;
use kangentic_ui_common::pickers::toolbar_search_filter::ToolbarControlCollapse;
use kangentic_ui_common::tab_focus::tab_focus;
use kangentic_ui_hooks::ipc_error::{as_sentence, describe_ipc_error, ipc_failure_toast_fields_or};
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_hooks::tasks::use_all_existing_labels::use_all_existing_labels;
use kangentic_ui_kit::drag::{DragHelp, DragNews, Over, provide_drag_help};
use kangentic_ui_kit::link::{
    Answer, Core, CoreLink, Following, RawUpdate, use_core, use_core_provider,
};
use kangentic_ui_stores::backlog::BacklogState;
use kangentic_ui_stores::{Shared, rows};
use kangentic_ui_stores_board::board::{is_move_destination, move_targets_of};
use kangentic_ui_utils_board::input::dnd_accessibility::{
    DragOver, drag_cancelled_text, drag_dropped_text, drag_instructions, drag_moved_text,
    drag_started_text, sortable_role_description,
};
use kangentic_ui_utils_board::input::keybindings::{ClickModifiers, format_combo_segments};
use kangentic_ui_utils_board::input::overlay_gate::OverlayGate;
use kangentic_ui_utils_board::open::{FailureFields, TimedToastInput};
use kangentic_ui_utils_board::renderer_failure::RendererFailures;
use kangentic_ui_utils_text::links::link_open::plan_link_actions;
use kangentic_ui_utils_text::look::text_measure::TextMeasurer;
use serde::Deserialize;
use serde_json::{Value, json};

use self::held_app::KeptConfig;

#[derive(Default)]
struct Given {
    answer: Option<Result<Value, Failure>>,
    waker: Option<Waker>,
}

/// An answer somebody gives by hand.
#[derive(Clone, Default)]
struct Later(Rc<RefCell<Given>>);

impl Future for Later {
    type Output = Result<Value, Failure>;

    fn poll(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Self::Output> {
        let mut given = self.0.borrow_mut();
        given.waker = Some(context.waker().clone());
        given.answer.take().map_or(Poll::Pending, Poll::Ready)
    }
}

/// A core that answers nothing by itself, and all that was asked, told and reported.
#[derive(Clone, Default)]
pub struct HeldCore {
    heard: Rc<RefCell<Vec<Value>>>,
    waiting: Rc<RefCell<VecDeque<(&'static str, Later)>>>,
    config: KeptConfig,
}

impl HeldCore {
    fn hear(&self, what: Value) {
        self.heard.borrow_mut().push(what);
    }

    /// Answers the oldest request that waits on this channel.
    pub fn answer(&self, channel: &str, answer: Result<Value, Failure>) {
        let next = {
            let mut waiting = self.waiting.borrow_mut();
            let place = waiting.iter().position(|(asked, _)| *asked == channel);
            place.and_then(|place| waiting.remove(place))
        };
        let Some((_, Later(given))) = next else {
            return;
        };
        let waker = {
            let mut given = given.borrow_mut();
            given.answer = Some(answer);
            given.waker.take()
        };
        if let Some(waker) = waker {
            waker.wake();
        }
    }

    /// What happened since the last call.
    pub fn heard(&self) -> Vec<Value> {
        self.heard.take()
    }
}

impl CoreLink for HeldCore {
    fn request(&self, name: &'static str, mut params: Value) -> Answer {
        // No handler tells a parameter that is missing from one that is null.
        if let Some(params) = params.as_object_mut() {
            params.retain(|_, value| !value.is_null());
        }
        self.hear(json!(["asked", name, params]));
        let later = Later::default();
        self.waiting.borrow_mut().push_back((name, later.clone()));
        Box::pin(later)
    }

    fn follow(&self, _topic: &'static str, _hear: Box<dyn FnMut(RawUpdate)>) -> Following {
        Following::new(|| {})
    }
}

/// What is outside, with its reports heard.
struct Reporting {
    outside: Rc<dyn Outside>,
    core: HeldCore,
    failures: RendererFailures,
}

impl Outside for Reporting {
    fn overlay_gate(&self) -> OverlayGate {
        self.outside.overlay_gate()
    }

    fn use_keybinding(
        &self,
        action_id: &'static str,
        options: KeybindingOptions,
        handle: Callback<web_sys::Event>,
    ) {
        self.outside.use_keybinding(action_id, options, handle);
    }

    fn report_renderer_failure(
        &self,
        area: &'static str,
        operation: &'static str,
        error: &CaughtError,
    ) {
        // Each look at the stage starts anew, so nothing is left out for being told twice.
        self.failures.reset_renderer_failure_reports();
        self.failures
            .report_renderer_failure(area, operation, error, IndexMap::new());
    }

    fn place_popover(
        &self,
        trigger: &web_sys::Element,
        popover: &web_sys::Element,
        options: PopoverOptions,
    ) -> PopoverPlacement {
        self.outside.place_popover(trigger, popover, options)
    }

    fn add_toast(&self, toast: TimedToastInput) {
        self.core.hear(json!(["toast", toast]));
    }

    fn describe_ipc_error(&self, error: &CaughtError) -> String {
        describe_ipc_error(error, None)
    }

    fn as_sentence(&self, reason: &str) -> String {
        as_sentence(reason)
    }

    fn failure_toast_fields(&self, error: &CaughtError, reason_fallback: &str) -> FailureFields {
        let reason = (!reason_fallback.is_empty()).then_some(reason_fallback);
        ipc_failure_toast_fields_or(error, reason, None)
    }

    /// `NAMING_AGENT` of `../original/main.tsx`.
    fn agent_list(&self) -> Vec<AgentDetectionInfo> {
        let agent = serde_json::json!({
            "name": "claude", "displayName": "Claude Code", "found": true, "path": "/usr/bin/claude", "version": "1.0.0",
            "permissions": [], "defaultPermission": "default", "supportsSummarize": true, "supportsAnswerFromContext": true,
            "answerCapabilities": { "streaming": true, "search": true, "model": true, "effort": true, "defaultEffort": "low" },
        });
        serde_json::from_value(agent).into_iter().collect()
    }

    fn automation_config(&self) -> Option<AppConfigAutomation> {
        self.core.config.get().automation
    }

    fn label_colors(&self) -> IndexMap<String, String> {
        self.core.config.get().backlog.label_colors
    }

    fn all_existing_labels(&self) -> Vec<String> {
        let stores = use_backlog_stores();
        use_all_existing_labels(
            stores.backlog.store(),
            stores.board.store(),
            stores.configs.store(),
        )
    }

    fn use_description_mentions(&self, options: DescriptionMentionsOptions) -> DescriptionMentions {
        self.outside.use_description_mentions(options)
    }

    /// Of a task with no Browser pane.
    fn use_link_opener(&self, _task_id: Option<&str>) -> LinkOpener {
        let core = use_core();
        let plan = plan_link_actions(LinkClickTarget::Default, false, false);
        let rows = plan.actions().into_iter().map(|action| TooltipRow {
            id: Some("default-browser".to_owned()),
            label: action.target.label().show(),
            keys: format_combo_segments(action.combo, false),
            ..TooltipRow::default()
        });
        LinkOpener {
            rows: rows.collect(),
            open: use_callback(move |(url, _): (String, ClickModifiers)| open_external(&core, url)),
        }
    }

    fn current_project_id(&self) -> Option<String> {
        Some(held_app::PROJECT.to_owned())
    }

    fn priorities(&self) -> Vec<AppConfigBacklogPriority> {
        self.core.config.get().backlog.priorities
    }
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct WalkProps {
    initial_error: Option<String>,
    prefill: Option<BoardConnectPrefill>,
    notice: Option<String>,
    existing_sources: Vec<ImportSource>,
    busy: bool,
    error: Option<String>,
    /// In the toolbar, whose buttons can shrink.
    in_toolbar: bool,
    label_hidden: bool,
    /// What the dialog that imports is opened with.
    source: Option<ImportSource>,
    /// What is on the board.
    tasks: Vec<Task>,
    /// The pull requests asked about, with the service that has no sign-in.
    missing_sign_ins: IndexMap<String, Option<String>>,
    backlog: Vec<BacklogTask>,
    /// The colors in the settings, and the priorities where they are not the app's own.
    label_colors: IndexMap<String, String>,
    priorities: Option<Vec<AppConfigBacklogPriority>>,
    skip_delete_confirm: bool,
    swimlanes: Vec<Swimlane>,
    /// The state of the backlog's store.
    selected: Vec<String>,
    not_hydrated: bool,
    /// With the letters of the page, which are as wide as its font makes them.
    measured: bool,
    query: String,
    priority_filters: Vec<i64>,
    label_filters: Vec<String>,
    scroll_to: Option<String>,
    /// The row whose menu is open.
    menu_item_id: Option<String>,
    /// Where a menu opens, and for how many.
    x: f64,
    y: f64,
    count: usize,
    /// Which dialogs of the backlog are open.
    adds: bool,
    edits: Option<BacklogTask>,
    deletes: Option<String>,
    deletes_selected: bool,
    imports: Option<ImportSource>,
    /// With an agent that names a task.
    named: bool,
    /// The saved issues of a task, whose field is asked to open, or whose menu links none.
    issue_links: Vec<TaskIssueLink>,
    asks_focus: bool,
    read_only: bool,
}

/// `filterControl` of `TOOLBAR_COLLAPSE` in `board/toolbar-collapse.ts`, which is `ui-board`'s to port.
const IN_TOOLBAR: ToolbarControlCollapse = ToolbarControlCollapse {
    button: "shrink-0 justify-center px-3 group-data-[collapse-filters]/toolbar:w-9 group-data-[collapse-filters]/toolbar:h-[34px] group-data-[collapse-filters]/toolbar:px-0",
    label: "group-data-[collapse-filters]/toolbar:hidden",
    button_with_count: None,
};

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Walk {
    pub name: String,
    pub draw: String,
    #[serde(default)]
    pub props: WalkProps,
}

/// The walk that shows, and how many were shown before it.
pub static SHOWN: GlobalSignal<(Option<Walk>, usize)> = Signal::global(|| (None, 0));

/// Shows a walk, which starts with nothing asked, or nothing.
pub fn show(core: &HeldCore, walk: Option<Walk>) {
    if walk.is_some() {
        core.waiting.borrow_mut().clear();
    }
    let mut shown = SHOWN.write();
    *shown = (walk, shown.1 + 1);
}

/// What the app says of every drag.
struct Help;

fn place(over: Option<&Over>) -> Option<DragOver> {
    over.map(|over| match over.place {
        Some(place) => DragOver::ListItem {
            index: place.index,
            total: place.total,
        },
        None => DragOver::Area,
    })
}

impl DragHelp for Help {
    fn instructions(&self) -> String {
        drag_instructions()
    }

    fn role_description(&self) -> String {
        sortable_role_description()
    }

    fn announce(&self, news: &DragNews) -> String {
        match news {
            DragNews::PickedUp => drag_started_text(),
            DragNews::Over(over) => drag_moved_text(place(over.as_ref())),
            DragNews::Dropped(over) => drag_dropped_text(place(over.as_ref())),
            DragNews::Cancelled => drag_cancelled_text(),
        }
    }

    fn reached_by_keyboard(&self, _: &web_sys::Element) -> bool {
        tab_focus().focus_came_from_tab()
    }
}

/// Letters that are as wide everywhere, so that a column is as wide with no browser.
struct FixedText;

impl TextMeasurer for FixedText {
    fn body_font_family(&self) -> Option<String> {
        None
    }

    fn text_width(&self, text: &str, font: &str) -> Option<f64> {
        let letters = u32::try_from(text.encode_utf16().count()).ok()?;
        Some(f64::from(letters) * if font.starts_with("500 ") { 6.8 } else { 6.5 })
    }
}

/// The list, with the browser to say how wide a text is.
#[component]
fn Measured() -> Element {
    use_context_provider(PageText::default);
    rsx! {
        BacklogView {}
    }
}

/// What the list asks of the dialogs, which stand elsewhere.
#[component]
fn Kept() -> Element {
    let stores = use_backlog_stores();
    let kept = use_store(stores.backlog.store(), |state| {
        let selected: Vec<_> = state.selected_ids.iter().map(String::as_str).collect();
        let parts = [
            state.show_new_dialog.then(|| "new".to_owned()),
            state.editing_item.as_ref().map(|item| item.id.clone()),
            state.pending_delete_id.clone(),
            state.pending_bulk_delete.then(|| "bulk".to_owned()),
            state.import_source.as_ref().map(|source| source.id.clone()),
            state.scroll_to_backlog_id.clone(),
            Some(state.search_query.clone()),
            Some(selected.join(",")),
        ];
        let parts = parts.map(|part| {
            part.filter(|part| !part.is_empty())
                .unwrap_or_else(|| "-".to_owned())
        });
        parts.join(" | ")
    });
    rsx! {
        output { {kept} }
    }
}

/// The dialogs, with buttons that open them.
#[component]
fn Dialogs() -> Element {
    let stores = use_backlog_stores();
    let items = use_store(stores.backlog.store(), |state| state.items.clone());
    let adds = stores.backlog.clone();
    let edits = items.iter().map(|item| {
        let (edited, backlog) = (item.clone(), stores.backlog.clone());
        rsx! {
            button {
                onclick: move |_| {
                    let edited = edited.clone();
                    backlog.set(|state| state.editing_item = Some(edited));
                },
                "Edit "
                "{item.id}"
            }
        }
    });
    rsx! {
        button {
            onclick: move |_| {
                adds.set(|state| state.show_new_dialog = true);
            },
            "A new one"
        }
        {edits}
        BacklogDialogs {}
        Kept {}
    }
}

/// The cells of the list, with no table around them that waits for a height.
#[component]
fn Cells(menu_item_id: Option<String>, told: Callback<Value>) -> Element {
    let stores = use_backlog_stores();
    let items = use_store(stores.backlog.store(), |state| state.items.clone());
    let selected_ids = use_store(stores.backlog.store(), |state| state.selected_ids.clone());
    let settings = use_store(stores.configs.store(), |state| state.config.backlog.clone());
    let (toggles, selects) = (stores.backlog.clone(), stores.backlog.clone());
    let columns = use_backlog_columns(ColumnsInput {
        selected_ids,
        label_colors: settings.label_colors,
        priority_level_count: settings.priorities.len(),
        menu_item_id,
        toggle_selected: use_callback(move |id: String| {
            toggles.set(|state| state.toggle_selected(&id));
        }),
        select_all: use_callback(move |ids: Vec<String>| {
            selects.set(|state| state.select_all(&ids));
        }),
        open_row_menu: use_callback(move |(id, _): (String, _)| {
            told.call(json!(["told", "menu", id]))
        }),
    });
    let heads = columns.iter().map(|column| {
        let props = column_cell_props(column);
        let first = match column.initial_sort_direction {
            Some(SortDirection::Asc) => "asc",
            Some(SortDirection::Desc) => "desc",
            None => "none",
        };
        let content = column.header_render.as_ref().map(|render| render.call(&items[..]));
        rsx! {
            th { "data-first": first, class: props.class, style: props.style, {content} {column.label.clone()} }
        }
    });
    let rows = items.iter().map(|item| {
        let sorts = columns.iter().map(|column| {
            let value = column
                .sort_value
                .as_ref()
                .and_then(|value| value.call(item));
            match value {
                Some(SortValue::Number(number)) => number.to_string(),
                Some(SortValue::Text(text)) => text,
                None => "-".to_owned(),
            }
        });
        let sorts = sorts.collect::<Vec<_>>().join(" | ");
        let cells = columns.iter().map(|column| {
            let props = column_cell_props(column);
            let content = column.render.call(item);
            rsx! {
                td { class: props.class, style: props.style, {content} }
            }
        });
        rsx! {
            tr { "data-sorts": sorts, {cells} }
        }
    });
    rsx! {
        table {
            style: "min-width: {backlog_min_table_width(&columns, true)}px;",
            "data-without-grip": "{backlog_min_table_width(&columns, false)}",
            thead {
                tr { {heads} }
            }
            tbody { {rows} }
        }
    }
}

/// The form around the issues: what it would save, and the wait of its Save.
#[component]
fn Editor(issue_links: Vec<TaskIssueLink>, told: Callback<Value>) -> Element {
    let mut changes = use_signal(TaskIssueLinkChanges::default);
    let shown = changes();
    let urls =
        |urls: Option<Vec<String>>| urls.map_or_else(|| "-".to_owned(), |urls| urls.join(","));
    let added = shown.add.clone();
    let added = urls(added.map(|added| added.into_iter().map(|link| link.url).collect()));
    let removed = urls(shown.remove.clone());
    let save = move |_| {
        let lookup = pending_issue_lookup("t");
        told.call(json!(["told", "waits", lookup.is_some()]));
        if let Some(lookup) = lookup {
            drop(go_on(async move {
                let link = lookup.await;
                told.call(json!(["told", "found", link]));
            }));
        }
    };
    rsx! {
        div { style: "width: 480px;",
            IssuesField {
                task_id: "t",
                project_id: held_app::PROJECT.to_owned(),
                issue_links,
                changes: shown,
                onchange: move |edit: IssueLinkEdit| {
                    let changed = edit.apply(&changes.peek());
                    changes.set(changed);
                },
            }
            output { "{added} | {removed}" }
            button { onclick: save, "Save" }
        }
    }
}

/// Draws the walk that shows, and hears what it tells.
#[component]
pub fn Stage() -> Element {
    let core = use_context::<HeldCore>();
    provide_drag_help(Rc::new(Help));
    let config = core.config.clone();
    let life = use_life();
    use_context_provider(|| Host(life));
    let outside = use_hook(try_consume_context::<Rc<dyn Outside>>);
    use_outside_provider(|| {
        Rc::new(Reporting {
            outside: outside.unwrap_or_else(|| Rc::new(Nowhere)),
            core: core.clone(),
            failures: held_app::heard_failures(core.clone()),
        })
    });
    use_core_provider(|| Core::new(core.clone()));
    use_context_provider(|| PageText(Rc::new(FixedText)));
    let stores =
        use_context_provider(|| held_app::held_stores(Core::new(core.clone()), core.clone()));
    let told = use_callback(move |what: Value| core.hear(what));
    let onclose = use_callback(move |()| told.call(json!(["told", "close"])));
    let onsaved = use_callback(move |()| told.call(json!(["told", "saved"])));
    let onpick = use_callback(move |url: String| told.call(json!(["told", "pick", url])));
    let onopenexisting =
        use_callback(move |source: ImportSource| told.call(json!(["told", "open", source.id])));
    let onsourcereplaced =
        use_callback(move |source: ImportSource| told.call(json!(["told", "replaced", source.id])));
    let onback = use_callback(move |()| told.call(json!(["told", "back"])));
    let onauthfailed =
        use_callback(move |error: String| told.call(json!(["told", "auth-failed", error])));

    let (walk, turn) = SHOWN();
    let drawn = walk.map(|walk| {
        let props = walk.props;
        let kind = match walk.draw.as_str() {
            "asana" => SignInKind::Asana,
            "jira" => SignInKind::Jira,
            "trello" => SignInKind::Trello,
            "gitlab" => SignInKind::GitLab,
            "bitbucket" => SignInKind::Bitbucket,
            "backlog" => {
                let measured = props.measured;
                fill(&stores, &config, props);
                return rsx! {
                    div { style: "height: 500px;",
                        if measured {
                            Measured {}
                        } else {
                            BacklogView {}
                        }
                    }
                    Kept {}
                };
            }
            "dialogs" => {
                fill(&stores, &config, props);
                return rsx! {
                    Dialogs {}
                };
            }
            "backlog-cells" => {
                let menu_item_id = props.menu_item_id.clone();
                fill(&stores, &config, props);
                return rsx! {
                    Cells { menu_item_id, told }
                };
            }
            "issues" => {
                if props.asks_focus {
                    request_issue_links_focus("t");
                }
                return rsx! {
                    Editor { issue_links: props.issue_links, told }
                };
            }
            "issue-menu" => {
                let onlinkissue = (!props.read_only)
                    .then(|| EventHandler::new(move |()| told.call(json!(["told", "link"]))));
                return rsx! {
                    KebabMenu {
                        trigger_test_id: "menu",
                        draw: move |close: Callback<()>| rsx! {
                            IssueKebabItems {
                                task_id: "t",
                                issue_links: props.issue_links.clone(),
                                close,
                                onlinkissue,
                            }
                        },
                    }
                };
            }
            "row-menu" => {
                return rsx! {
                    BacklogContextMenu {
                        position: (props.x, props.y),
                        targets: move_targets_of(&rows(props.swimlanes), &[], None, is_move_destination),
                        selected_count: props.count,
                        onmovetoboard: move |id: String| told.call(json!(["told", "move", id])),
                        onedit: move |()| told.call(json!(["told", "edit"])),
                        ondelete: move |()| told.call(json!(["told", "delete"])),
                        onclose,
                    }
                };
            }
            "labels" | "priorities" => {
                let collapse = props.in_toolbar.then_some(IN_TOOLBAR);
                let label_hidden = props.label_hidden;
                fill(&stores, &config, props);
                return if walk.draw == "labels" {
                    rsx! {
                        LabelsPopover { collapse, label_hidden }
                    }
                } else {
                    rsx! {
                        PrioritiesPopover { collapse, label_hidden }
                    }
                };
            }
            "import-popover" => {
                fill(&stores, &config, props.clone());
                return rsx! {
                    ImportPopover {
                        open_import_dialog: move |source| onopenexisting.call(source),
                        collapse: props.in_toolbar.then_some(IN_TOOLBAR),
                        label_hidden: props.label_hidden,
                    }
                };
            }
            "import-dialog" => {
                fill(&stores, &config, props.clone());
                return rsx! {
                    if let Some(source) = props.source {
                        ImportDialog { source, onclose, onsourcereplaced }
                    }
                };
            }
            _ => {
                let provider = PROVIDERS.iter().find(|provider| provider.id == "trello");
                let picker = provider.map(|provider| {
                    SourcePicker::TrelloBoard.draw(SourcePickerProps {
                        provider,
                        existing_sources: props.existing_sources,
                        onpick,
                        onopenexisting,
                        onback,
                        onauthfailed,
                        busy: props.busy,
                        error: props.error,
                    })
                });
                return rsx! {
                    div { style: "width: 300px;", {picker} }
                };
            }
        };
        kind.draw_setup_dialog(ProviderSetupDialogProps {
            onclose,
            onsaved,
            initial_error: props.initial_error,
            prefill: props.prefill,
            notice: props.notice,
        })
    });
    rsx! {
        main { "data-walk": "true",
            for drawn in drawn {
                Fragment { key: "{turn}", {drawn} }
            }
        }
    }
}

fn fill(stores: &BacklogStores, kept: &KeptConfig, props: WalkProps) {
    stores.board.set(|board| {
        board.tasks = rows(props.tasks).into();
        board.swimlanes = rows(props.swimlanes).into();
    });
    stores.backlog.set(|backlog| {
        *backlog = BacklogState {
            items: rows(props.backlog).into(),
            hydrated: !props.not_hydrated,
            selected_ids: Shared::new(props.selected.into_iter().collect()),
            search_query: props.query,
            priority_filters: Shared::new(props.priority_filters.into_iter().collect()),
            label_filters: Shared::new(props.label_filters.into_iter().collect()),
            scroll_to_backlog_id: props.scroll_to,
            show_new_dialog: props.adds,
            editing_item: props.edits.map(Shared::new),
            pending_delete_id: props.deletes,
            pending_bulk_delete: props.deletes_selected,
            import_source: props.imports.map(Shared::new),
            ..BacklogState::default()
        };
    });
    stores
        .pr_sign_ins
        .set(|sign_ins| sign_ins.missing_by_url = props.missing_sign_ins.into());
    let mut config = AppConfig::default();
    config.backlog.label_colors = props.label_colors;
    if let Some(priorities) = props.priorities {
        config.backlog.priorities = priorities;
    }
    config.skip_delete_confirm = props.skip_delete_confirm;
    config.automation = props.named.then(|| AppConfigAutomation {
        agent: Some(Some("claude".to_owned())),
        model: Some(Some("sonnet".to_owned())),
        ..AppConfigAutomation::default()
    });
    stores
        .sessions
        .set(|state| state.maximized_tasks = Shared::default());
    kept.set(config.clone());
    stores.configs.set(|state| state.config = config.into());
    stores.failures.reset_renderer_failure_reports();
}

/// An app with nothing around the stage.
struct Nowhere;

impl Outside for Nowhere {}
