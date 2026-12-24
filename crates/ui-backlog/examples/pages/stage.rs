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
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::{
    AppConfig, AppConfigBacklogPriority, BacklogTask, BoardConnectPrefill, ImportSource, Task,
};
use kangentic_ui_backlog::asking::{Host, use_life};
use kangentic_ui_backlog::import_dialog::ImportDialog;
use kangentic_ui_backlog::import_popover::ImportPopover;
use kangentic_ui_backlog::import_providers::{
    PROVIDERS, ProviderSetupDialogProps, SignInKind, SourcePicker, SourcePickerProps,
};
use kangentic_ui_backlog::manage_labels::labels_popover::LabelsPopover;
use kangentic_ui_backlog::manage_labels::priorities_popover::PrioritiesPopover;
use kangentic_ui_backlog::stores::BacklogStores;
use kangentic_ui_common::outside::{KeybindingOptions, Outside, use_outside_provider};
use kangentic_ui_common::popover_position::{PopoverOptions, PopoverPlacement};
use kangentic_ui_common::tab_focus::tab_focus;
use kangentic_ui_common::toolbar_search_filter::ToolbarControlCollapse;
use kangentic_ui_helpers_board::dnd_accessibility::{
    DragOver, drag_cancelled_text, drag_dropped_text, drag_instructions, drag_moved_text, drag_started_text,
    sortable_role_description,
};
use kangentic_ui_helpers_board::open::TimedToastInput;
use kangentic_ui_helpers_board::overlay_gate::OverlayGate;
use kangentic_ui_helpers_board::renderer_failure::RendererFailures;
use kangentic_ui_hooks::ipc_error::describe_ipc_error;
use kangentic_ui_kit::drag::{DragHelp, DragNews, Over, provide_drag_help};
use kangentic_ui_kit::link::{Answer, Core, CoreLink, Following, RawUpdate, use_core_provider};
use kangentic_ui_stores::rows;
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

    fn report_renderer_failure(&self, area: &'static str, operation: &'static str, error: &CaughtError) {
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

    fn current_project_id(&self) -> Option<String> {
        Some(held_app::PROJECT.to_owned())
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
}

/// `filterControl` of `TOOLBAR_COLLAPSE` in `board/toolbar-collapse.ts`, which another crate has.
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
    let stores = use_context_provider(|| held_app::held_stores(Core::new(core.clone()), core.clone()));
    let told = use_callback(move |what: Value| core.hear(what));
    let onclose = use_callback(move |()| told.call(json!(["told", "close"])));
    let onsaved = use_callback(move |()| told.call(json!(["told", "saved"])));
    let onpick = use_callback(move |url: String| told.call(json!(["told", "pick", url])));
    let onopenexisting =
        use_callback(move |source: ImportSource| told.call(json!(["told", "open", source.id])));
    let onsourcereplaced =
        use_callback(move |source: ImportSource| told.call(json!(["told", "replaced", source.id])));
    let onback = use_callback(move |()| told.call(json!(["told", "back"])));
    let onauthfailed = use_callback(move |error: String| told.call(json!(["told", "auth-failed", error])));

    let (walk, turn) = SHOWN();
    let drawn = walk.map(|walk| {
        let props = walk.props;
        let kind = match walk.draw.as_str() {
            "asana" => SignInKind::Asana,
            "jira" => SignInKind::Jira,
            "trello" => SignInKind::Trello,
            "gitlab" => SignInKind::GitLab,
            "bitbucket" => SignInKind::Bitbucket,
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
    stores.board.set(|board| board.tasks = rows(props.tasks).into());
    stores
        .backlog
        .set(|backlog| backlog.items = rows(props.backlog).into());
    stores
        .pr_sign_ins
        .set(|sign_ins| sign_ins.missing_by_url = props.missing_sign_ins.into());
    let mut config = AppConfig::default();
    config.backlog.label_colors = props.label_colors;
    if let Some(priorities) = props.priorities {
        config.backlog.priorities = priorities;
    }
    config.skip_delete_confirm = props.skip_delete_confirm;
    kept.set(config.clone());
    stores.configs.set(|state| state.config = config.into());
    stores.failures.reset_renderer_failure_reports();
}

/// An app with nothing around the stage.
struct Nowhere;

impl Outside for Nowhere {}
