//! The bar on top of a task's window: `TaskDetailHeader.tsx`.

pub mod artifacts_header_button;
pub mod command_palette_popover;
pub mod command_search_list;
pub mod use_copy_display_id;
pub mod use_header_pill_overflow;

use dioxus::core::current_scope_id;
use dioxus::prelude::*;
use kangentic_core_link::Request;
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_i18n::t;
use kangentic_shared_domain::git::task_git_base;
use kangentic_shared_domain::js;
use kangentic_shared_domain::sessions::is_live_session_status;
use kangentic_shared_types::{
    AgentCommand, BoardConfigGetShortcutsResultItem, BrowserCrashKind, GitActionStep,
    GitActionTarget, GitResolveRefResultOkKind, OrUnknown, PRLinkStatus, PRMergeReadiness, PRState,
    Swimlane, Task, TaskResolvePrResult, TaskUpdateFromBaseInput, TaskUpdateFromBaseResult,
    TaskUpdateFromBaseResultFixedBaseBaseKind,
};
use kangentic_ui_backlog::issue_links::issue_kebab_items::IssueKebabItems;
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::badges::icon_badge::IconBadge;
use kangentic_ui_common::badges::icon_slot::IconSlot;
use kangentic_ui_common::badges::isolated_badge::IsolatedBadge;
use kangentic_ui_common::controls::header_action_button::{HeaderActionButton, SizedIcon};
use kangentic_ui_common::controls::kebab_menu::{KebabMenu, KebabMenuDivider, KebabMenuItem};
use kangentic_ui_common::dialogs::dialog_maximize::MaximizeToggleButton;
use kangentic_ui_common::issue_links::issue_chip::{IssueChip, IssueChipVariant};
use kangentic_ui_common::issue_links::issue_links_focus::request_issue_links_focus;
use kangentic_ui_common::list_keys::unique_keys;
use kangentic_ui_common::marks::activity_mark::{ActivityMark, ActivityMarkName};
use kangentic_ui_common::marks::swimlane_icons::{ShortcutGlyph, SwimlaneIcon};
use kangentic_ui_common::outside::use_outside;
use kangentic_ui_common::overlays::popover_position::{
    PopoverHorizontal, PopoverMode, PopoverOptions, use_popover_position,
};
use kangentic_ui_common::page::{self, use_element_ref};
use kangentic_ui_hooks::git::pr_state::pr_state_presentation;
use kangentic_ui_hooks::git::use_base_ref_kind::{short_ref_label, use_base_ref_kind};
use kangentic_ui_hooks::ipc_error::{as_sentence, ipc_failure_toast_fields_or};
use kangentic_ui_hooks::reactive::{Live, use_followed, use_live, use_store};
use kangentic_ui_kit::icon::{
    ALIGN_LEFT, ARCHIVE, ARROW_DOWN, ARROW_RIGHT_LEFT, CHECK, CHEVRON_LEFT, CHEVRON_RIGHT,
    CIRCLE_PAUSE, CIRCLE_PLAY, CIRCLE_STOP, CLOCK, COPY, FEATHER, FOLDER_GIT, FOLDER_GIT_2,
    GIT_COMPARE, GIT_PULL_REQUEST, GLOBE, INBOX, LOADER_CIRCLE, MESSAGE_SQUARE, PENCIL,
    PICTURE_IN_PICTURE_2, REFRESH_CW, SEARCH, SQUARE_CHEVRON_RIGHT, TERMINAL, TRASH_2, WALLPAPER,
    WORKFLOW, X,
};
use kangentic_ui_kit::{Icon, IconData};
use kangentic_ui_pop_out::pop_out_window_controls::PopOutWindowControls;
use kangentic_ui_stores::toasts::NewToast;
use kangentic_ui_stores::window::ToastVariant;
use kangentic_ui_stores::{Running, Shared, Subscription};
use kangentic_ui_stores_board::screen::{Life, use_effect_on};
use kangentic_window_api::messages::{tasks, transcripts};

use crate::app::{TaskDetailApp, use_task_detail_app};
use crate::elsewhere::{DesignerState, PromptsFlyout, PromptsPopover};
use crate::git::git_badge::{changes_badge_kind, changes_facts};
use crate::git::git_menu_items::GitMenuItems;
use crate::git::use_git_actions::{GitActions, GitCheckout, use_git_actions};
use crate::opening::open_task_conversation::open_task_conversation;
use crate::task_detail_header::artifacts_header_button::ArtifactsHeaderButton;
use crate::task_detail_header::command_search_list::CommandSearchList;
use crate::task_detail_header::use_copy_display_id::use_copy_display_id;
use crate::task_detail_header::use_header_pill_overflow::{
    HeaderPillSpec, HeaderRefs, use_header_pill_overflow,
};
use crate::task_detail_host::use_task_detail_host;
use crate::use_task_actions::has_worktree;

/// The icon of the button that pauses and resumes. The pause stays the same while the ring around it says what the
/// agent does.
#[component]
pub fn PauseButtonIcon(
    toggling: bool,
    is_queued: bool,
    is_thinking: bool,
    is_idle: bool,
    is_session_active: bool,
    /// Only the task's Designer is busy, so nothing here needs the person.
    #[props(default)]
    is_quiet: bool,
) -> Element {
    let glyph = if toggling {
        rsx! {
            Icon { icon: LOADER_CIRCLE, size: 18.0, class: "animate-spin" }
        }
    } else if is_thinking {
        rsx! {
            ActivityMark { mark: ActivityMarkName::ControlPauseWorking, size: 20.0, class: "text-active" }
        }
    } else if is_idle {
        rsx! {
            ActivityMark {
                mark: ActivityMarkName::ControlPauseIdle,
                size: 20.0,
                class: if is_quiet { "text-fg-muted" } else { "text-attention" },
            }
        }
    } else if is_queued {
        rsx! {
            Icon { icon: CLOCK, size: 18.0 }
        }
    } else if is_session_active {
        // The agent has not started yet.
        rsx! {
            Icon { icon: LOADER_CIRCLE, size: 18.0, class: "animate-spin text-fg-muted" }
        }
    } else {
        rsx! {
            Icon { icon: CIRCLE_PLAY, size: 18.0 }
        }
    };
    // The icon can become another element while the button is pressed, and the slot keeps the click.
    rsx! {
        IconSlot { size: 20.0, {glyph} }
    }
}

#[derive(Props, Clone, PartialEq)]
pub struct TaskDetailHeaderProps {
    pub task: Shared<Task>,
    pub onclose: EventHandler<()>,
    /// `setIsEditing(true)`
    pub onedit: EventHandler<()>,
    pub can_toggle: bool,
    pub is_session_active: bool,
    pub is_queued: bool,
    /// The agent works.
    pub is_thinking: bool,
    /// The agent waits for the person.
    pub is_idle: bool,
    /// Its own turn ended, and it asks nothing.
    pub turn_ended: bool,
    pub is_archived: bool,
    pub is_isolated: bool,
    pub toggling: bool,
    pub ontoggle: EventHandler<()>,
    pub oncommand: EventHandler<AgentCommand>,
    pub onarchive: EventHandler<()>,
    pub onsendtobacklog: EventHandler<()>,
    pub ondelete: EventHandler<()>,
    /// Hears the id of the column.
    pub onmoveto: EventHandler<String>,
    pub move_targets: Vec<Shared<Swimlane>>,
    /// Every shortcut that can run. Each is a button and an item of the menu.
    pub shortcuts: Vec<BoardConfigGetShortcutsResultItem>,
    pub onshortcut: EventHandler<BoardConfigGetShortcutsResultItem>,
    pub project_path: Option<String>,
    pub can_show_changes: bool,
    /// Whether the window is on screen. One that is kept but not shown watches no git.
    pub window_showing: bool,
    /// Whether the window is on screen, and the one that hears the keys.
    #[props(default)]
    pub is_in_front: bool,
    pub changes_open: bool,
    pub ontogglechanges: EventHandler<()>,
    /// Whether the task can have a shell: not when it is done.
    pub can_show_shell: bool,
    pub shell_open: bool,
    pub ontoggleshell: EventHandler<()>,
    pub can_show_browser: bool,
    pub browser_open: bool,
    pub ontogglebrowser: EventHandler<()>,
    pub artifacts_open: bool,
    pub ontoggleartifacts: EventHandler<()>,
    /// The project of the artifacts and the Designer, which a kept window keeps. Empty while there is none.
    #[props(into)]
    pub artifacts_project_id: String,
    /// Whether the task has a page, shown or not.
    pub browser_alive: bool,
    /// Why that page stopped.
    pub browser_crash: Option<BrowserCrashKind>,
    /// Whether an agent drives that page.
    pub browser_driving: bool,
    /// Ends that page, where hiding it keeps it.
    pub onclosebrowser: EventHandler<()>,
    #[props(default)]
    pub can_show_description: bool,
    #[props(default)]
    pub description_open: bool,
    pub ontoggledescription: Option<EventHandler<()>>,
    /// Whether the task is in a workflow.
    #[props(default)]
    pub can_show_workflow: bool,
    #[props(default)]
    pub workflow_open: bool,
    pub ontoggleworkflow: Option<EventHandler<()>>,
    pub is_maximized: bool,
    pub ontogglemaximized: EventHandler<()>,
    /// Takes the window out of the tiles. Given only while it is one.
    pub onundock: Option<EventHandler<()>>,
    /// The button that opens the task in a window of the system.
    pub pop_out_button: Option<Element>,
    /// The task has such a window, so the bar ends in that window's own buttons.
    #[props(default)]
    pub owns_os_window: bool,
}

impl TaskDetailHeaderProps {
    /// The task's worktree, or else the folder of its project.
    fn folder(&self) -> Option<&str> {
        self.task
            .worktree_path
            .as_deref()
            .or(self.project_path.as_deref())
    }

    /// Whether there is a folder to open. An empty path is none.
    fn has_folder(&self) -> bool {
        has_worktree(&self.task)
            || self
                .project_path
                .as_ref()
                .is_some_and(|path| !path.is_empty())
    }

    /// The part of the header that opens the workflow.
    fn workflow(&self) -> Option<EventHandler<()>> {
        self.ontoggleworkflow.filter(|_| self.can_show_workflow)
    }
}

fn has_pr_url(task: &Task) -> bool {
    task.pr_url.as_ref().is_some_and(|url| !url.is_empty())
}

fn shortcut_key(shortcut: &BoardConfigGetShortcutsResultItem) -> &str {
    shortcut.id.as_deref().unwrap_or(&shortcut.label)
}

/// Shortcuts without an id can have one name. The original gives them the same key, which only warns there.
fn keyed_shortcuts(
    shortcuts: Vec<BoardConfigGetShortcutsResultItem>,
) -> impl Iterator<Item = (String, BoardConfigGetShortcutsResultItem)> {
    let keys = unique_keys(shortcuts.iter().map(shortcut_key));
    keys.into_iter().zip(shortcuts)
}

fn shortcut_pill_id(shortcut: &BoardConfigGetShortcutsResultItem) -> String {
    format!("shortcut:{}", shortcut_key(shortcut))
}

/// `label.toLowerCase().replace(/\s+/g, '-')`
fn dashed(label: &str) -> String {
    let mut dashed = String::new();
    let mut in_space = false;
    for character in label.to_lowercase().chars() {
        let is_space = js::is_space(character);
        if !is_space {
            dashed.push(character);
        } else if !in_space {
            dashed.push('-');
        }
        in_space = is_space;
    }
    dashed
}

/// Opens a folder of the computer. The original reads no answer.
fn open_folder(app: &TaskDetailApp, folder: Option<&str>) {
    if let Some(folder) = folder {
        let dir_path = folder.to_owned();
        drop(app.ask(kangentic_window_api::messages::shell::OpenPath { dir_path }));
    }
}

/// What is known of a task's sessions here.
#[derive(Clone, PartialEq)]
struct Registered {
    session_id: Option<String>,
    is_live: bool,
}

/// Whether the task has a conversation to show.
///
/// A session that runs has one. For any other the list says so, because after a restart a paused task has a row
/// with nothing behind it.
fn use_conversation_available(
    app: &TaskDetailApp,
    task_id: &str,
    project_id: &str,
    session: &Registered,
) -> bool {
    /// The task and its project. An answer counts only for the ones it was asked for.
    type Key = (String, String);
    let mut known = use_signal(|| None::<(Key, bool)>);
    let key: Key = (task_id.to_owned(), project_id.to_owned());
    let was_available = known().is_some_and(|(of, available)| of == key && available);
    // Stands until the list says otherwise, so that the button does not go off for a moment when a session ends.
    use_effect_on((session.is_live, was_available, key.clone()), {
        move |(is_live, was_available, key)| {
            if *is_live && !was_available {
                known.set(Some((key.clone(), true)));
            }
        }
    });
    use_effect_on((key, session.session_id.clone(), session.is_live), {
        let app = app.clone();
        move |(key, _, is_live)| {
            if *is_live {
                return None;
            }
            let (task_id, project_id) = key.clone();
            let listed = app.ask(transcripts::ListSessions {
                task_id,
                project_id: Some(project_id).filter(|id| !id.is_empty()),
            });
            let (key, life) = (key.clone(), Life::default());
            let ends = life.clone().end_on_drop();
            spawn(async move {
                // A list that cannot be read is none.
                let available = listed.await.is_ok_and(|sessions| !sessions.is_empty());
                if !life.is_over() {
                    known.set(Some((key, available)));
                }
            });
            Some(ends)
        }
    });
    session.is_live || was_available
}

/// The part before the title: the button that pauses, and the task's number.
#[component]
fn LeadingControls(
    task: Shared<Task>,
    can_toggle: bool,
    is_session_active: bool,
    is_queued: bool,
    is_thinking: bool,
    is_idle: bool,
    is_quiet: bool,
    toggling: bool,
    ontoggle: EventHandler<()>,
) -> Element {
    let copying = use_copy_display_id(task.display_id);
    let (label, state) = if toggling {
        (t!("Working..."), "toggling")
    } else if is_queued {
        (t!("Queued (click to pause)"), "queued")
    } else if is_session_active {
        (t!("Pause session"), "active")
    } else {
        (t!("Resume session"), "suspended")
    };
    let look = if toggling {
        "text-fg-muted"
    } else if is_queued {
        "text-fg-muted hover:bg-surface-hover"
    } else if is_session_active {
        "text-active hover:bg-surface-hover"
    } else {
        "text-fg-faint hover:bg-surface-hover hover:text-fg-tertiary"
    };
    let name = if is_session_active || is_queued {
        t!("Pause session")
    } else {
        t!("Resume session")
    };
    let display_id = task.display_id;
    rsx! {
        if can_toggle {
            Tooltip {
                label,
                draw: move |tip: Vec<Attribute>| rsx! {
                    button {
                        onclick: move |_| ontoggle.call(()),
                        disabled: toggling,
                        "data-testid": "header-toggle-session-btn",
                        "data-session-state": state,
                        class: "inline-flex items-center justify-center p-1 rounded-full transition-colors flex-shrink-0 disabled:cursor-not-allowed {look}",
                        "aria-label": name.clone(),
                        ..tip,
                        PauseButtonIcon {
                            toggling,
                            is_queued,
                            is_thinking,
                            is_idle,
                            is_session_active,
                            is_quiet,
                        }
                    }
                },
            }
        }
        Tooltip {
            label: t!("Copy task ID"),
            draw: move |tip: Vec<Attribute>| rsx! {
                button {
                    r#type: "button",
                    class: "group/copyid flex items-center gap-1 text-sm font-mono text-fg-muted hover:text-fg-secondary transition-colors flex-shrink-0",
                    "data-testid": "task-display-id",
                    onclick: move |_| copying.copy.call(()),
                    ..tip,
                    if copying.copied {
                        Icon { icon: CHECK, size: 12.0, class: "text-green-400" }
                    } else {
                        Icon {
                            icon: COPY,
                            size: 12.0,
                            class: "text-fg-disabled group-hover/copyid:text-fg-secondary transition-colors",
                        }
                    }
                    "#"
                    "{display_id}"
                }
            },
        }
    }
}

/// The buttons at the end that every window has.
#[component]
fn WindowControls(
    onclose: EventHandler<()>,
    is_maximized: bool,
    ontogglemaximized: EventHandler<()>,
    onundock: Option<EventHandler<()>>,
    pop_out_button: Option<Element>,
    owns_os_window: bool,
) -> Element {
    const BUTTON: &str = "p-1.5 text-fg-faint hover:text-fg-tertiary hover:bg-surface-hover rounded transition-colors flex-shrink-0";
    let is_mac = use_outside().is_mac();
    rsx! {
        // macOS draws the buttons of a window itself, so nothing stands behind the line there.
        if !(owns_os_window && is_mac) {
            div {
                class: "w-px h-5 bg-surface-hover flex-shrink-0",
                "data-testid": "task-detail-controls-divider",
            }
        }
        if let Some(onundock) = onundock {
            Tooltip {
                label: t!("Pop out of tiling"),
                draw: move |tip: Vec<Attribute>| rsx! {
                    button {
                        onclick: move |_| onundock.call(()),
                        "data-testid": "task-detail-undock",
                        "aria-label": t!("Pop out of tiling"),
                        class: BUTTON,
                        ..tip,
                        Icon { icon: PICTURE_IN_PICTURE_2, size: 16.0 }
                    }
                },
            }
        }
        if owns_os_window {
            PopOutWindowControls { on_close: onclose }
        } else {
            {pop_out_button}
            MaximizeToggleButton { is_maximized, ontoggle: ontogglemaximized, test_id: "task-detail-maximize" }
            Tooltip {
                label: t!("Close", context: "button"),
                keys: "panel.close",
                draw: move |tip: Vec<Attribute>| rsx! {
                    button {
                        onclick: move |_| onclose.call(()),
                        "data-testid": "task-detail-close",
                        "aria-label": t!("Close", context: "button"),
                        class: BUTTON,
                        ..tip,
                        Icon { icon: X, size: 16.0 }
                    }
                },
            }
        }
    }
}

/// The button of the saved prompts, with its menu. The header holds `open`, so a menu that was open is open again
/// when the button comes back.
#[component]
fn PromptsPill(
    project_path: Option<String>,
    open: Signal<bool>,
    onpick: EventHandler<String>,
) -> Element {
    let app = use_task_detail_app();
    let mut open = open;
    let anchor = use_element_ref();
    let kept = anchor.clone();
    let menu_id = use_hook(|| format!("task-prompts-{}", current_scope_id().0));
    let onclose = use_callback({
        let anchor = anchor.clone();
        move |refocus_trigger: bool| {
            open.set(false);
            let button = anchor.get().filter(|_| refocus_trigger);
            let button =
                button.and_then(|anchor| page::all_in(&anchor, "button").into_iter().next());
            if let Some(button) = button {
                page::focus(&button);
            }
        }
    });
    let onpick = use_callback(move |prompt_id: String| {
        open.set(false);
        onpick.call(prompt_id);
    });
    rsx! {
        div {
            onmounted: move |event| kept.keep(&event),
            "data-pill-id": "prompts",
            class: "flex-shrink-0",
            HeaderActionButton {
                icon: FEATHER,
                onclick: move |_| open.toggle(),
                expanded: open(),
                tip_enabled: !open(),
                tip: t!("Send a saved prompt"),
                aria_label: t!("Prompts"),
                test_id: "task-prompts-button",
            }
            {
                app.elsewhere
                    .prompts_popover(PromptsPopover {
                        open: open(),
                        onclose,
                        trigger: anchor,
                        menu_id,
                        project_path,
                        onpick,
                        test_id: "task-prompts-menu",
                        option_test_id_prefix: "task-prompt-option",
                    })
            }
        }
    }
}

#[component]
pub fn TaskDetailHeader(props: TaskDetailHeaderProps) -> Element {
    let (app, host) = (use_task_detail_app(), use_task_detail_host());
    let task = props.task.clone();
    let project_id = Some(host.project_id.clone()).filter(|id| !id.is_empty());
    let refs = HeaderRefs {
        header: use_element_ref(),
        leading: use_element_ref(),
        trailing: use_element_ref(),
        title: use_element_ref(),
        pills: use_element_ref(),
        title_suffix: None,
    };
    let pr_fixes = app.elsewhere.use_pr_fix_count(&task, project_id.as_deref());
    let session = use_store(app.replica.store(), {
        let task_id = task.id.clone();
        move |state| {
            let session = state.session_by_task_id.get(&task_id);
            Registered {
                session_id: session.map(|session| session.id.clone()),
                is_live: session.is_some_and(|session| is_live_session_status(session.status)),
            }
        }
    });
    let conversation_available =
        use_conversation_available(&app, &task.id, &host.project_id, &session);
    let find = use_followed(
        {
            let finds = app.finds.clone();
            move |changed| {
                let registered = finds.subscribe(move || changed());
                vec![Subscription::new(move || drop(registered))]
            }
        },
        {
            let (finds, session_id) = (app.finds.clone(), session.session_id.clone());
            move || finds.state(session_id.as_deref())
        },
    );
    let togglefind = use_callback({
        let (app, session_id) = (app.clone(), session.session_id.clone());
        move |()| app.finds.toggle(session_id.as_deref())
    });

    let default_base = Some(host.config.default_base_branch.clone())
        .filter(|branch| !branch.is_empty())
        .unwrap_or_else(|| "main".to_owned());
    let project_path = props.project_path.clone().filter(|path| !path.is_empty());
    let checkout = project_path
        .filter(|_| props.can_show_changes)
        .map(|project_path| GitCheckout {
            target: GitActionTarget::Task {
                task_id: task.id.clone(),
            },
            project_id: project_id.clone(),
            project_path,
            worktree_path: task.worktree_path.clone(),
            base_branch: task_git_base(&task, &default_base).to_owned(),
            task: Some(task.clone()),
            session_id: session.session_id.clone(),
        });
    let git = use_git_actions(checkout, props.window_showing);
    let pr_ready = task.pr_state == Some(OrUnknown::Known(PRState::Open))
        && task.pr_merge_readiness == Some(OrUnknown::Known(PRMergeReadiness::Ready));
    let changes_badge = changes_badge_kind(pr_fixes, pr_ready, git.state.as_ref());

    let designer_state = app
        .elsewhere
        .use_designer_state(&props.artifacts_project_id, &task.id);
    let designer_is_busy = matches!(
        designer_state,
        Some(DesignerState::Working | DesignerState::Asking)
    );
    let is_quiet = props.turn_ended && designer_is_busy;
    let artifacts_button = rsx! {
        ArtifactsHeaderButton { open: props.artifacts_open, ontoggle: props.ontoggleartifacts, designer_state }
    };
    // The core refuses a prompt for a task that is done, and such a task has no shell either.
    let can_send_prompt = props.can_show_shell && props.project_path.is_some();
    let send_prompt = use_callback({
        let (app, task_id, project_id) = (app.clone(), task.id.clone(), project_id.clone());
        move |prompt_id: String| {
            app.elsewhere
                .send_prompt_to_task(&task_id, &prompt_id, project_id.as_deref());
        }
    });
    let prompts_open = use_signal(|| false);
    let has_page = props.browser_open || props.browser_alive;
    let could_open_browser = props.is_in_front && props.can_show_browser && !has_page;
    use_effect_on((could_open_browser, task.id.clone(), project_id.clone()), {
        let app = app.clone();
        move |(could_open, task_id, project_id)| {
            let project_id = project_id.as_deref().filter(|_| *could_open);
            project_id.map(|project_id| app.elsewhere.expect_browser(task_id, project_id))
        }
    });
    let edit_issues = use_callback({
        let (task_id, onedit) = (task.id.clone(), props.onedit);
        move |()| {
            request_issue_links_focus(&task_id);
            onedit.call(());
        }
    });

    // The one with the highest number goes into the menu last.
    let mut pills: Vec<HeaderPillSpec> = Vec::new();
    let mut offer = |shown: bool, id: &str, priority: i32| {
        if shown {
            pills.push(HeaderPillSpec {
                id: id.to_owned(),
                priority,
            });
        }
    };
    // While the view is closed, its badge is the window's only sign of what a Designer does. The number stays when the
    // view opens, so that the header does not move.
    let artifacts_priority = if designer_state.is_some() { 45 } else { 19 };
    offer(true, "artifacts-view", artifacts_priority);
    offer(find.available, "find", 22);
    offer(props.has_folder(), "folder", 40);
    offer(props.workflow().is_some(), "workflow", 35);
    offer(props.can_show_changes, "changes", 30);
    offer(props.can_show_shell, "shell", 25);
    offer(props.can_show_browser, "browser", 20);
    offer(!task.issue_links.is_empty(), "issues", 19);
    offer(host.can_open_conversation, "conversation", 18);
    offer(can_send_prompt, "prompts", 17);
    for shortcut in &props.shortcuts {
        offer(true, &shortcut_pill_id(shortcut), 10);
    }
    let labels = props
        .shortcuts
        .iter()
        .map(|shortcut| shortcut.label.clone());
    let hidden = use_header_pill_overflow(&refs, &pills, labels.collect(), false);
    let shows = |id: &str| !hidden.contains(id) && pills.iter().any(|pill| pill.id == id);

    let in_worktree = has_worktree(&task);
    let folder = props.folder().map(str::to_owned);
    let open_conversation = {
        let (app, task_id) = (app.clone(), task.id.clone());
        move |_: MouseEvent| {
            drop(open_task_conversation(
                &app,
                &task_id,
                project_id.as_deref(),
            ))
        }
    };
    let title = task.title.clone();
    let (is_archived, is_isolated) = (props.is_archived, props.is_isolated);
    let title_ref = refs.title.clone();
    let kebab = {
        let (header, git) = (props.clone(), git.clone());
        let pull_base = task
            .base_branch
            .clone()
            .filter(|branch| !branch.is_empty())
            .unwrap_or(default_base);
        move |close: Callback<()>| {
            rsx! {
                TaskDetailKebabItems {
                    header: header.clone(),
                    close,
                    onsendprompt: can_send_prompt.then_some(send_prompt),
                    git: git.clone(),
                    pull_base: pull_base.clone(),
                    conversation_available,
                    find_available: find.available,
                    find_open: find.open,
                    ontogglefind: togglefind,
                    oneditissues: edit_issues,
                }
            }
        }
    };
    rsx! {
        div {
            onmounted: move |event| refs.header.keep(&event),
            class: "flex items-center gap-3 px-4 h-[54px] min-w-0",
            div {
                onmounted: move |event| refs.leading.keep(&event),
                class: "flex items-center gap-3 flex-shrink-0",
                LeadingControls {
                    task: task.clone(),
                    can_toggle: props.can_toggle,
                    is_session_active: props.is_session_active,
                    is_queued: props.is_queued,
                    is_thinking: props.is_thinking,
                    is_idle: props.is_idle,
                    is_quiet,
                    toggling: props.toggling,
                    ontoggle: props.ontoggle,
                }
            }
            Tooltip {
                label: title.clone(),
                describe: false,
                draw: move |tip: Vec<Attribute>| {
                    let title_ref = title_ref.clone();
                    rsx! {
                        h2 {
                            class: "text-base font-semibold text-fg truncate flex-1 min-w-[64px] flex items-center gap-2",
                            ..tip,
                            span {
                                onmounted: move |event| title_ref.keep(&event),
                                class: "truncate",
                                "data-testid": "task-title-text",
                                {title.clone()}
                            }
                            if is_archived {
                                Tooltip {
                                    label: t!("This task is archived. It does not appear on the board."),
                                    draw: move |tip: Vec<Attribute>| rsx! {
                                        span {
                                            "data-no-drag": "true",
                                            class: "flex-shrink-0 inline-flex items-center gap-1 text-[11px] text-fg-disabled bg-surface-hover/60 border border-edge/40 rounded px-1.5 py-0.5",
                                            ..tip,
                                            {t!("Archived", context: "task status")}
                                        }
                                    },
                                }
                            }
                            if is_isolated {
                                IsolatedBadge { "data-no-drag": "true", "data-testid": "task-detail-isolated-badge" }
                            }
                        }
                    }
                },
            }
            // The way back from the view that covers a finished task.
            if is_archived && props.artifacts_open {
                {artifacts_button.clone()}
            }
            if !is_archived {
                div {
                    onmounted: move |event| refs.pills.keep(&event),
                    class: "flex items-center gap-3 flex-shrink-0",
                    if shows("artifacts-view") {
                        div { "data-pill-id": "artifacts-view", class: "flex-shrink-0", {artifacts_button} }
                    }
                    if shows("find") {
                        div { "data-pill-id": "find", class: "flex-shrink-0",
                            HeaderActionButton {
                                icon: SEARCH,
                                onclick: move |_| togglefind.call(()),
                                active: find.open,
                                tip: t!("Find in terminal"),
                                keys: "terminal.find",
                                test_id: "terminal-find-toggle",
                            }
                        }
                    }
                    if shows("folder") {
                        div { "data-pill-id": "folder", class: "flex-shrink-0",
                            HeaderActionButton {
                                icon: if in_worktree { FOLDER_GIT_2 } else { FOLDER_GIT },
                                onclick: {
                                    let app = app.clone();
                                    move |_| open_folder(&app, folder.as_deref())
                                },
                                tip: if in_worktree { t!("Open Worktree") } else { t!("Open Folder") },
                                aria_label: if in_worktree { t!("Open worktree folder") } else { t!("Open project folder") },
                                test_id: "branch-pill",
                            }
                        }
                    }
                    if shows("changes") {
                        div { "data-pill-id": "changes", class: "relative flex-shrink-0",
                            HeaderActionButton {
                                icon: GIT_COMPARE,
                                onclick: move |_| props.ontogglechanges.call(()),
                                active: props.changes_open,
                                tip: if props.changes_open { t!("Hide changes") } else { t!("Show changes") },
                                keys: "taskDetail.toggleChanges",
                                // The badge says nothing to a screen reader, so the tip does.
                                facts: changes_facts(pr_fixes, pr_ready, git.state.as_ref()),
                                aria_label: t!("Toggle changes"),
                                test_id: "changes-toggle",
                            }
                            if let Some(kind) = changes_badge {
                                IconBadge { kind, test_id: "changes-toggle-badge" }
                            }
                        }
                    }
                    if shows("shell") {
                        div { "data-pill-id": "shell", class: "relative flex-shrink-0",
                            HeaderActionButton {
                                icon: TERMINAL,
                                onclick: move |_| props.ontoggleshell.call(()),
                                active: props.shell_open,
                                tip: if props.shell_open { t!("Hide shell") } else { t!("Show shell") },
                                keys: "taskDetail.toggleShell",
                                aria_label: t!("Toggle shell"),
                                test_id: "shell-toggle",
                            }
                        }
                    }
                    if shows("browser") {
                        div { "data-pill-id": "browser", class: "relative flex-shrink-0",
                            HeaderActionButton {
                                icon: GLOBE,
                                onclick: move |_| props.ontogglebrowser.call(()),
                                active: props.browser_open,
                                tip: if props.browser_open { t!("Hide browser") } else { t!("Show browser") },
                                keys: "taskDetail.toggleBrowser",
                                detail: browser_detail(props.browser_crash, props.browser_driving, props.browser_alive),
                                aria_label: t!("Toggle browser"),
                                test_id: "browser-toggle",
                            }
                            if props.browser_alive {
                                IconBadge {
                                    kind: app.elsewhere.browser_badge_kind(props.browser_crash, props.browser_driving),
                                    test_id: "browser-toggle-alive",
                                }
                            }
                        }
                    }
                    if shows("issues") {
                        div { "data-pill-id": "issues", class: "flex-shrink-0",
                            IssueChip {
                                task_id: task.id.clone(),
                                issue_links: task.issue_links.clone(),
                                variant: IssueChipVariant::Header,
                                onedit: edit_issues,
                                test_id: "issues-button",
                            }
                        }
                    }
                    if shows("conversation") {
                        div { "data-pill-id": "conversation", class: "flex-shrink-0",
                            HeaderActionButton {
                                icon: MESSAGE_SQUARE,
                                onclick: open_conversation,
                                disabled: !conversation_available,
                                tip: t!("View conversation"),
                                disabled_reason: t!("No conversation history for this task yet"),
                                test_id: "conversation-pill",
                            }
                        }
                    }
                    if shows("prompts") {
                        PromptsPill { project_path: props.project_path.clone(), open: prompts_open, onpick: send_prompt }
                    }
                    if let Some(ontoggleworkflow) = props.workflow().filter(|_| shows("workflow")) {
                        div { "data-pill-id": "workflow", class: "flex-shrink-0",
                            HeaderActionButton {
                                icon: WORKFLOW,
                                onclick: move |_| ontoggleworkflow.call(()),
                                active: props.workflow_open,
                                tip: if props.workflow_open { t!("Hide workflow") } else { t!("Show workflow") },
                                aria_label: t!("Toggle workflow"),
                                test_id: "workflow-toggle",
                            }
                        }
                    }
                    for (key, shortcut) in keyed_shortcuts(props.shortcuts.clone()).filter(|(_, shortcut)| shows(&shortcut_pill_id(shortcut))) {
                        div {
                            key: "{key}",
                            "data-pill-id": shortcut_pill_id(&shortcut),
                            class: "flex-shrink-0",
                            ShortcutPill { shortcut: shortcut.clone(), onshortcut: props.onshortcut }
                        }
                    }
                }
            }
            div {
                onmounted: move |event| refs.trailing.keep(&event),
                class: "flex items-center gap-3 flex-shrink-0",
                KebabMenu { draw: kebab }
                WindowControls {
                    onclose: props.onclose,
                    is_maximized: props.is_maximized,
                    ontogglemaximized: props.ontogglemaximized,
                    onundock: props.onundock,
                    pop_out_button: props.pop_out_button,
                    owns_os_window: props.owns_os_window,
                }
            }
            {git.dialogs}
        }
    }
}

/// What the Browser button's tooltip adds. A hidden page is still there, which its name does not say.
fn browser_detail(crash: Option<BrowserCrashKind>, driving: bool, alive: bool) -> Option<String> {
    match crash {
        Some(BrowserCrashKind::OutOfMemory) => Some(t!("Page ran out of memory")),
        Some(BrowserCrashKind::Crashed) => Some(t!("Page crashed")),
        None if driving => Some(t!("Agent is driving")),
        None => alive.then(|| t!("Page kept")),
    }
}

#[component]
fn ShortcutPill(
    shortcut: BoardConfigGetShortcutsResultItem,
    onshortcut: EventHandler<BoardConfigGetShortcutsResultItem>,
) -> Element {
    let icon = shortcut.icon.clone();
    rsx! {
        HeaderActionButton {
            icon: SizedIcon::drawn(move |size| rsx! {
                ShortcutGlyph { name: icon.clone(), size }
            }),
            tip: shortcut.command.clone(),
            label: shortcut.label.clone(),
            test_id: format!("shortcut-pill-{}", dashed(&shortcut.label)),
            onclick: move |_| onshortcut.call(shortcut.clone()),
        }
    }
}

/// An icon of the menu.
fn item_icon(icon: IconData) -> Element {
    rsx! {
        Icon { icon, size: 14.0 }
    }
}

fn spinner() -> Element {
    rsx! {
        Icon { icon: LOADER_CIRCLE, size: 14.0, class: "animate-spin" }
    }
}

/// An item that opens a list beside the menu while the pointer is on it.
#[component]
fn FlyoutItem(
    icon: IconData,
    label: String,
    open: Signal<bool>,
    /// The class of the list, and what is in it.
    list_class: &'static str,
    test_id: Option<&'static str>,
    children: Element,
) -> Element {
    let mut open = open;
    let (trigger, flyout) = (use_element_ref(), use_element_ref());
    let options = PopoverOptions {
        mode: PopoverMode::Flyout,
        ..PopoverOptions::default()
    };
    let placement = use_popover_position(&trigger, &flyout, open(), options);
    let is_left = placement.horizontal == PopoverHorizontal::Left;
    rsx! {
        div {
            onmounted: move |event| trigger.keep(&event),
            class: "relative",
            onmouseenter: move |_| open.set(true),
            onmouseleave: move |_| open.set(false),
            button {
                onclick: move |_| open.toggle(),
                class: "w-full text-left px-3 py-1.5 [@media(max-height:720px)]:py-1 text-xs text-fg-tertiary hover:bg-surface-hover hover:text-fg transition-colors flex items-center gap-2",
                class: if open() { "bg-surface-hover text-fg" },
                "data-testid": test_id,
                {item_icon(icon)}
                span { class: "flex-1", {label} }
                {item_icon(if is_left { CHEVRON_LEFT } else { CHEVRON_RIGHT })}
            }
            if open() {
                div {
                    onmounted: move |event| flyout.keep(&event),
                    transform_origin: if is_left { "right center" } else { "left center" },
                    class: list_class,
                    {children}
                }
            }
        }
    }
}

/// Asks something for the menu and tells how it ended. It goes on when the menu is gone.
///
/// `running` is shown by the item, and keeps a second click from asking again.
fn ask_and_tell<Message: Request>(
    app: &TaskDetailApp,
    running: &Live<bool>,
    message: Message,
    tell: impl FnOnce(Result<Message::Answer, CaughtError>) -> NewToast + 'static,
) -> Running<()>
where
    Message::Answer: 'static,
{
    let (this, running) = (app.clone(), running.clone());
    if running.get().0 {
        return app.start(async {});
    }
    running.set(|running| running.0 = true);
    let asked = app.ask(message);
    app.start(async move {
        let toast = tell(asked.await);
        this.window.add_toast(toast);
        running.set(|running| running.0 = false);
    })
}

/// How a pull from the base ended.
fn updated_toast(answer: Result<TaskUpdateFromBaseResult, CaughtError>) -> NewToast {
    let (variant, title, message) = match answer {
        // The item is off for such a base, so it became one after the menu opened.
        Ok(TaskUpdateFromBaseResult::FixedBase {
            base_branch,
            base_kind,
        }) => {
            let message = match base_kind {
                TaskUpdateFromBaseResultFixedBaseBaseKind::Tag => t!(
                    "The base is the tag {baseLabel}, which does not move.",
                    baseLabel = short_ref_label(&base_branch, Some(GitResolveRefResultOkKind::Tag))
                ),
                TaskUpdateFromBaseResultFixedBaseBaseKind::Commit => t!(
                    "The base is the commit {baseLabel}, which does not move.",
                    baseLabel =
                        short_ref_label(&base_branch, Some(GitResolveRefResultOkKind::Commit))
                ),
            };
            (ToastVariant::Info, t!("Nothing to pull"), message)
        }
        Ok(TaskUpdateFromBaseResult::Updated {
            base_branch,
            commit_count,
        }) => (
            ToastVariant::Success,
            t!("Pulled from {baseBranch}", baseBranch = base_branch),
            t!(
                "Fast-forwarded {commitCount, plural, one {# commit} other {# commits}}.",
                commitCount = commit_count.get()
            ),
        ),
        Ok(TaskUpdateFromBaseResult::AlreadyUpToDate { base_branch }) => (
            ToastVariant::Info,
            t!("Already up to date"),
            t!("Nothing new on {baseBranch}.", baseBranch = base_branch),
        ),
        Ok(TaskUpdateFromBaseResult::CannotFf { .. }) => (
            ToastVariant::Warning,
            t!("Can't fast-forward"),
            t!("Rebase or merge it in the session instead."),
        ),
        Ok(TaskUpdateFromBaseResult::DirtyTree { base_branch }) => (
            ToastVariant::Warning,
            t!("Can't pull from {baseBranch}", baseBranch = base_branch),
            t!("The worktree has uncommitted changes."),
        ),
        Ok(TaskUpdateFromBaseResult::FetchFailed {
            base_branch,
            reason,
        }) => {
            // A line of git's own.
            let reason = js::trim(reason.split('\n').next().unwrap_or_default());
            let message = if reason.is_empty() {
                t!("Git could not reach origin.")
            } else {
                as_sentence(reason)
            };
            let title = t!("Couldn't fetch {baseBranch}", baseBranch = base_branch);
            (ToastVariant::Warning, title, message)
        }
        Ok(TaskUpdateFromBaseResult::NoRemote { base_branch }) => (
            ToastVariant::Info,
            t!("No origin remote"),
            t!(
                "There is no remote to fetch {baseBranch} from.",
                baseBranch = base_branch
            ),
        ),
        Err(error) => {
            return failed_toast(ToastVariant::Warning, t!("Couldn't pull"), &error, None);
        }
    };
    NewToast::timed(variant, title, message)
}

fn failed_toast(
    variant: ToastVariant,
    title: String,
    error: &CaughtError,
    sentence_fallback: Option<&str>,
) -> NewToast {
    let fields = ipc_failure_toast_fields_or(error, sentence_fallback, None);
    NewToast {
        reported: fields.reported,
        ..NewToast::timed(variant, title, fields.message)
    }
}

/// How looking for the task's pull request ended.
fn resolved_toast(
    answer: Result<TaskResolvePrResult, CaughtError>,
    branch: Option<&str>,
) -> NewToast {
    let result = match answer {
        Ok(result) => result,
        Err(error) => {
            let fallback = t!("The PR host returned an error.");
            let title = t!("Couldn't resolve PR");
            return failed_toast(ToastVariant::Error, title, &error, Some(&fallback));
        }
    };
    // What the core says names the reason, and is shown as it is.
    let given = result
        .message
        .as_deref()
        .filter(|message| !message.is_empty());
    let given = given.map(as_sentence);
    match result.reason {
        PRLinkStatus::ResolverUnavailable => {
            return NewToast::timed(
                ToastVariant::Error,
                t!("Couldn't refresh pull request"),
                given.unwrap_or_else(|| t!("None is available for this repository.")),
            );
        }
        PRLinkStatus::TransientError => {
            return NewToast::timed(
                ToastVariant::Error,
                t!("PR host unreachable"),
                given.unwrap_or_else(|| t!("Try again in a moment.")),
            );
        }
        _ => {}
    }
    let task = result.task.filter(|_| result.linked);
    if let Some((task, number)) = task.as_ref().and_then(|task| Some((task, task.pr_number?))) {
        let state = task.pr_state.as_ref().and_then(OrUnknown::known);
        let readiness = task.pr_merge_readiness.as_ref().and_then(OrUnknown::known);
        // The word on the task's card.
        let word = pr_state_presentation(state, readiness)
            .label
            .map(|label| label.show())
            .filter(|label| !label.is_empty())
            .unwrap_or_else(|| t!("open", context: "pull request state"));
        let message = format!("#{number} ({})", js::capitalize(&word));
        return NewToast::timed(ToastVariant::Success, t!("PR linked"), message);
    }
    let message = match branch.filter(|branch| !branch.is_empty()) {
        Some(branch) => t!(
            "Nothing matches branch \"{searchedBranch}\".",
            searchedBranch = branch
        ),
        None => t!("Nothing matches this task."),
    };
    NewToast::timed(ToastVariant::Info, t!("No PR found"), message)
}

/// The items of the menu: the task, what the window shows, its git, the shortcuts, and what takes it away.
#[component]
fn TaskDetailKebabItems(
    header: TaskDetailHeaderProps,
    close: Callback<()>,
    /// `None` where the task's agent gets no prompt.
    onsendprompt: Option<Callback<String>>,
    git: GitActions,
    /// What "Pull from" pulls.
    pull_base: String,
    conversation_available: bool,
    find_available: bool,
    find_open: bool,
    ontogglefind: Callback<()>,
    oneditissues: Callback<()>,
) -> Element {
    let (app, host) = (use_task_detail_app(), use_task_detail_host());
    let task = header.task.clone();
    let project_id = Some(host.project_id.clone()).filter(|id| !id.is_empty());
    let mut shows_moves = use_signal(|| false);
    let mut shows_commands = use_signal(|| false);
    let opener = use_outside().use_link_opener(Some(&task.id));
    let (linking, updating) = (
        use_hook(Live::<bool>::default),
        use_hook(Live::<bool>::default),
    );
    let (is_linking, is_updating) = (use_live(&linking), use_live(&updating));

    let in_worktree = has_worktree(&task);
    let base = task.base_branch.clone().unwrap_or_default();
    let base_is_known = in_worktree && !js::trim(&base).is_empty();
    let base_kind =
        use_base_ref_kind(&base, project_id.as_deref(), base_is_known).map(|base| base.kind);
    let short_base = short_ref_label(&base, base_kind);
    // A tag and a commit stay where they are, so there is nothing to pull.
    let fixed_base_reason = match base_kind {
        Some(GitResolveRefResultOkKind::Tag) => Some(t!(
            "The base is the tag {shortBase}, which does not move",
            shortBase = short_base
        )),
        Some(GitResolveRefResultOkKind::Commit) => Some(t!(
            "The base is the commit {shortBase}, which does not move",
            shortBase = short_base
        )),
        _ => None,
    };
    let can_pull = in_worktree && !header.is_archived;
    let has_pr = has_pr_url(&task) || task.pr_number.is_some();
    let has_git_group = can_pull
        || has_pr
        || git.available.commit
        || git.available.push.is_some()
        || git.available.pull_pull_request
        || git.available.create_pull_request;

    let close_all = use_callback(move |()| {
        shows_moves.set(false);
        shows_commands.set(false);
        close.call(());
    });
    // Closes the menu, and then does it.
    let then = move |action: EventHandler<()>| {
        move |_: MouseEvent| {
            close_all.call(());
            action.call(());
        }
    };
    let git_is_pulling = git.busy == Some(GitActionStep::Pull);
    let is_active = header.is_session_active;
    let folder = header.folder().map(str::to_owned);
    let branch = task
        .branch_name
        .clone()
        .or_else(|| task.pushed_branch.clone());
    rsx! {
        KebabMenuItem {
            icon: item_icon(PENCIL),
            label: t!("Edit", context: "task action"),
            onclick: then(header.onedit),
        }
        if header.can_toggle {
            KebabMenuItem {
                icon: item_icon(if is_active { CIRCLE_PAUSE } else { CIRCLE_PLAY }),
                label: if is_active { t!("Pause session") } else { t!("Resume session") },
                onclick: then(header.ontoggle),
                disabled: header.toggling,
                test_id: "toggle-session-btn",
            }
        }
        if is_active {
            FlyoutItem {
                icon: SQUARE_CHEVRON_RIGHT,
                label: t!("Commands"),
                open: shows_commands,
                list_class: "absolute w-[280px] max-h-[300px] flex flex-col bg-surface-raised border border-edge-input rounded-md shadow-xl z-50 overflow-hidden overlay-popover-in",
                test_id: "kebab-commands-button",
                CommandSearchList {
                    cwd: folder.clone(),
                    onselect: move |command| {
                        close_all.call(());
                        header.oncommand.call(command);
                    },
                    onclose: move |()| shows_commands.set(false),
                }
            }
        }
        if let Some(onsendprompt) = onsendprompt {
            PromptsItem {
                project_path: header.project_path.clone(),
                onpick: move |prompt_id| {
                    close_all.call(());
                    onsendprompt.call(prompt_id);
                },
                onclose: close_all,
            }
        }
        if !header.move_targets.is_empty() {
            FlyoutItem {
                icon: ARROW_RIGHT_LEFT,
                label: t!("Move to"),
                open: shows_moves,
                list_class: "absolute min-w-[150px] bg-surface-raised border border-edge-input rounded-md shadow-xl z-50 py-1 overlay-popover-in",
                for swimlane in header.move_targets.clone() {
                    button {
                        key: "{swimlane.id}",
                        onclick: {
                            let id = swimlane.id.clone();
                            move |_| {
                                close_all.call(());
                                header.onmoveto.call(id.clone());
                            }
                        },
                        class: "w-full text-left px-3 py-1.5 text-xs text-fg-tertiary hover:bg-surface-hover hover:text-fg transition-colors flex items-center gap-2",
                        span { class: "flex-shrink-0", color: swimlane.color.clone(),
                            SwimlaneIcon {
                                swimlane: (*swimlane).clone(),
                                size: 14.0,
                                dot_class: "w-2 h-2 rounded-full",
                            }
                        }
                        {swimlane.name.clone()}
                    }
                }
            }
        }

        KebabMenuDivider {}
        if find_available {
            KebabMenuItem {
                icon: item_icon(SEARCH),
                label: if find_open { t!("Close find") } else { t!("Find in terminal") },
                onclick: then(ontogglefind),
                test_id: "terminal-find-menu-item",
            }
        }
        if host.can_open_conversation {
            KebabMenuItem {
                icon: item_icon(MESSAGE_SQUARE),
                label: t!("View conversation"),
                onclick: {
                    let (app, task_id, project_id) = (app.clone(), task.id.clone(), project_id.clone());
                    move |_| {
                        close_all.call(());
                        drop(open_task_conversation(&app, &task_id, project_id.as_deref()));
                    }
                },
                disabled: !conversation_available,
                test_id: "view-conversation-btn",
            }
        }
        if header.has_folder() {
            KebabMenuItem {
                icon: item_icon(if in_worktree { FOLDER_GIT_2 } else { FOLDER_GIT }),
                label: if in_worktree { t!("Open worktree") } else { t!("Open project folder") },
                onclick: {
                    let app = app.clone();
                    move |_| {
                        close_all.call(());
                        open_folder(&app, folder.as_deref());
                    }
                },
            }
        }
        KebabMenuItem {
            icon: item_icon(WALLPAPER),
            label: if header.artifacts_open { t!("Hide artifacts") } else { t!("Show artifacts") },
            onclick: then(header.ontoggleartifacts),
            test_id: "kebab-toggle-artifacts",
        }
        if header.can_show_changes {
            KebabMenuItem {
                icon: item_icon(GIT_COMPARE),
                label: if header.changes_open { t!("Hide changes") } else { t!("Show changes") },
                onclick: then(header.ontogglechanges),
            }
        }
        if let Some(ontoggleworkflow) = header.workflow() {
            KebabMenuItem {
                icon: item_icon(WORKFLOW),
                label: if header.workflow_open { t!("Hide workflow") } else { t!("Show workflow") },
                onclick: then(ontoggleworkflow),
                test_id: "kebab-toggle-workflow",
            }
        }
        if let Some(ontoggledescription) = header.ontoggledescription.filter(|_| header.can_show_description) {
            KebabMenuItem {
                icon: item_icon(ALIGN_LEFT),
                label: if header.description_open { t!("Hide description") } else { t!("Show description") },
                onclick: then(ontoggledescription),
            }
        }
        if header.can_show_browser {
            KebabMenuItem {
                icon: item_icon(GLOBE),
                label: if header.browser_open { t!("Hide browser") } else { t!("Show browser") },
                onclick: then(header.ontogglebrowser),
            }
        }
        // Also while the page is hidden, where its own button cannot be reached.
        if header.browser_alive {
            KebabMenuItem {
                icon: item_icon(CIRCLE_STOP),
                label: t!("Close browser"),
                onclick: then(header.onclosebrowser),
                test_id: "kebab-close-browser",
            }
        }
        if header.can_show_shell {
            KebabMenuItem {
                icon: item_icon(TERMINAL),
                label: if header.shell_open { t!("Hide shell") } else { t!("Show shell") },
                onclick: then(header.ontoggleshell),
                test_id: "kebab-toggle-shell",
            }
        }
        IssueKebabItems {
            task_id: task.id.clone(),
            issue_links: task.issue_links.clone(),
            close: close_all,
            onlinkissue: oneditissues,
        }

        if has_git_group {
            KebabMenuDivider {}
        }
        if can_pull {
            KebabMenuItem {
                icon: if is_updating { spinner() } else { item_icon(ARROW_DOWN) },
                label: t!("Pull from {pullBaseLabel}", pullBaseLabel = short_ref_label(&pull_base, base_kind)),
                onclick: {
                    let (app, task_id, project_id) = (app.clone(), task.id.clone(), project_id.clone());
                    move |_| {
                        close_all.call(());
                        let input = TaskUpdateFromBaseInput { task_id: task_id.clone() };
                        let project_id = project_id.clone();
                        let message = tasks::UpdateFromBase { input, project_id };
                        drop(ask_and_tell(&app, &updating, message, updated_toast));
                    }
                },
                disabled: is_updating || is_active || fixed_base_reason.is_some(),
                disabled_reason: fixed_base_reason,
                test_id: "update-from-base-btn",
            }
        }
        if git.available.pull_pull_request {
            KebabMenuItem {
                icon: if git_is_pulling { spinner() } else { item_icon(ARROW_DOWN) },
                label: t!("Pull from pull request"),
                onclick: then(git.pull_pull_request),
                disabled: git.pull_disabled_reason.is_some(),
                disabled_reason: git.pull_disabled_reason.clone(),
                tip: git.pull_tip.clone(),
                test_id: "kebab-git-pull-pull-request",
            }
        }
        GitMenuItems { git: git.clone(), onclose: close_all }
        if let Some(url) = task.pr_url.clone().filter(|url| !url.is_empty()) {
            KebabMenuItem {
                icon: item_icon(GIT_PULL_REQUEST),
                label: t!("Open pull request"),
                onclick: move |event: MouseEvent| {
                    close_all.call(());
                    opener.open.call((url.clone(), page::click_modifiers(&event)));
                },
            }
        }
        if has_pr {
            KebabMenuItem {
                icon: if is_linking { spinner() } else { item_icon(REFRESH_CW) },
                label: t!("Refresh pull request"),
                onclick: {
                    let (app, task_id, project_id) = (app.clone(), task.id.clone(), project_id.clone());
                    move |_| {
                        close_all.call(());
                        let (task_id, project_id) = (task_id.clone(), project_id.clone());
                        let (message, branch) = (tasks::ResolvePr { task_id, project_id }, branch.clone());
                        let tell = move |answer| resolved_toast(answer, branch.as_deref());
                        drop(ask_and_tell(&app, &linking, message, tell));
                    }
                },
                disabled: is_linking,
            }
        }

        if !header.shortcuts.is_empty() {
            KebabMenuDivider {}
            for (key, shortcut) in keyed_shortcuts(header.shortcuts.clone()) {
                KebabMenuItem {
                    key: "{key}",
                    icon: rsx! {
                        ShortcutGlyph { name: shortcut.icon.clone(), size: 14.0 }
                    },
                    label: shortcut.label.clone(),
                    test_id: format!("shortcut-kebab-{}", dashed(&shortcut.label)),
                    onclick: move |_| {
                        close_all.call(());
                        header.onshortcut.call(shortcut.clone());
                    },
                }
            }
        }

        KebabMenuDivider {}
        if !header.is_archived {
            KebabMenuItem {
                icon: item_icon(INBOX),
                label: t!("Send to Backlog"),
                onclick: then(header.onsendtobacklog),
                test_id: "send-to-backlog-btn",
            }
            KebabMenuItem {
                icon: item_icon(ARCHIVE),
                label: t!("Archive", context: "task action"),
                onclick: then(header.onarchive),
            }
        }
        KebabMenuItem {
            icon: item_icon(TRASH_2),
            label: t!("Delete", context: "task action"),
            onclick: then(header.ondelete),
            destructive: true,
        }
    }
}

/// The saved prompts, as an item with a list beside it.
#[component]
fn PromptsItem(
    project_path: Option<String>,
    onpick: Callback<String>,
    onclose: Callback<()>,
) -> Element {
    use_task_detail_app()
        .elsewhere
        .prompts_flyout(PromptsFlyout {
            project_path,
            onpick,
            onclose,
            test_id_prefix: "kebab",
        })
}
