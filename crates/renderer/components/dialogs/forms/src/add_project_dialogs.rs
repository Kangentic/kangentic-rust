use std::cell::Cell;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_i18n::t;
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    Project, ProjectCreateInput, ProjectRemote, SshDirectoryEntry, SshDirectoryListing,
    SshHostConnectionState,
};
use kangentic_ui_common::badges::pill::{Pill, PillSize};
use kangentic_ui_common::dialogs::base_dialog::BaseDialog;
use kangentic_ui_common::fields::field::{FIELD_CONTROL_CLASS, Field};
use kangentic_ui_common::outside::{SuggestionMenuOptions, use_outside};
use kangentic_ui_common::page::{self, use_element_ref};
use kangentic_ui_common::pickers::suggestion_menu::{SuggestionMenu, SuggestionOption};
use kangentic_ui_common::tab_focus::PageTimers;
use kangentic_ui_hooks::ipc_error::describe_ipc_error;
use kangentic_ui_hooks::projects::use_add_project::{place_project_in_group, use_add_project};
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_hooks::search_as_typed::use_search_as_typed;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{
    CHEVRON_RIGHT, CIRCLE_EXCLAMATION_POINT, FOLDER, LAPTOP, LOADER_CIRCLE, SERVER,
};
use kangentic_ui_stores::ssh::{AddProjectDialog, SshState};
use kangentic_ui_stores::{Running, Shared, start};

use crate::app::{DialogsApp, use_dialog_pieces, use_dialogs_app};
use crate::remote_directory::{
    HOME_DIRECTORY, MAX_SUGGESTIONS, TypedDirectory, breadcrumb_of, choose_folder,
    matching_folders, split_typed_directory,
};

const SUGGESTIONS_ID: &str = "add-remote-project-suggestions";

/// How long the typing rests at most before the host is asked for folders. 0.74.0 always waits for it.
const SUGGESTIONS_DELAY_MS: f64 = 200.0;

/// The name a project gets from its folder.
fn last_path_segment(folder_path: &str) -> &str {
    let mut segments = js::trim(folder_path).rsplit('/');
    segments
        .find(|segment| !segment.is_empty() && *segment != "~")
        .unwrap_or_default()
}

fn state_label(state: SshHostConnectionState) -> String {
    match state {
        SshHostConnectionState::Connected => t!("Connected"),
        SshHostConnectionState::Connecting => t!("Connecting…"),
        SshHostConnectionState::Reconnecting => t!("Reconnecting…"),
        SshHostConnectionState::Unreachable => t!("Unreachable"),
        SshHostConnectionState::Stopped => t!("Stopped"),
    }
}

fn host_icon(state: SshHostConnectionState) -> Element {
    if state == SshHostConnectionState::Unreachable {
        rsx! {
            Icon { icon: CIRCLE_EXCLAMATION_POINT, size: 16.0, class: "text-danger" }
        }
    } else {
        rsx! {
            Icon { icon: SERVER, size: 16.0 }
        }
    }
}

#[component]
fn ChooserRow(
    icon: Element,
    name: String,
    detail: String,
    test_id: &'static str,
    onclick: EventHandler<()>,
) -> Element {
    rsx! {
        button {
            r#type: "button",
            onclick: move |_| onclick.call(()),
            "data-testid": test_id,
            class: "flex w-full items-center gap-3 rounded-md border border-edge bg-surface-hover/30 px-3 py-2.5 text-left transition-colors hover:bg-surface-hover/60",
            span { class: "flex-shrink-0 text-fg-muted", "aria-hidden": "true", {icon} }
            span { class: "min-w-0 flex-1",
                span { class: "block truncate text-sm text-fg", {name} }
                span { class: "block truncate text-xs text-fg-faint", {detail} }
            }
        }
    }
}

/// The choice between this computer and the hosts.
#[component]
fn AddProjectChooser(group_id: Option<String>) -> Element {
    let app = use_dialogs_app();
    let add_project = use_add_project();
    let hosts = use_store(app.hosts.store(), |ssh| ssh.hosts.clone());
    let (closing, choosing) = (app.clone(), app.clone());
    let of_this_computer = group_id.clone();
    rsx! {
        BaseDialog {
            onclose: move |()| {
                closing.hosts.set(SshState::close_add_project_dialog);
            },
            title: rsx! {
                {t!("Add project")}
            },
            test_id: "add-project-chooser",
            div { class: "space-y-2",
                ChooserRow {
                    icon: rsx! {
                        Icon { icon: LAPTOP, size: 16.0 }
                    },
                    name: t!("This computer"),
                    detail: t!("Choose a folder on this machine"),
                    test_id: "add-project-this-computer",
                    onclick: move |()| {
                        choosing.hosts.set(SshState::close_add_project_dialog);
                        add_project.start_local_add_project(of_this_computer.clone());
                    },
                }
                for status in hosts.iter() {
                    ChooserRow {
                        key: "{status.host.id}",
                        icon: host_icon(status.state),
                        name: status.host.name.clone(),
                        detail: state_label(status.state),
                        test_id: "add-project-host",
                        onclick: {
                            let (app, host_id) = (app.clone(), status.host.id.clone());
                            let group_id = group_id.clone();
                            move |()| {
                                app.hosts
                                    .set(|ssh| ssh.open_add_remote_project(&host_id, group_id.clone()));
                            }
                        },
                    }
                }
            }
        }
    }
}

/// `git` is a program's name, so it is not translated.
#[component]
fn GitTag() -> Element {
    rsx! {
        Pill { size: PillSize::Sm, class: "shrink-0 font-sans text-fg-faint", {"git"} }
    }
}

/// Why there is no list, or no new project. Its text is made when it is drawn, so it is in the language of then.
#[derive(Debug, Clone, PartialEq)]
pub enum RemoteFailure {
    MissingFolder { path: String, host_name: String },
    Refused(CaughtError),
}

impl RemoteFailure {
    fn show(&self) -> String {
        match self {
            Self::MissingFolder { path, host_name } => {
                t!("{0} does not exist on {1}.", 0 = path, 1 = host_name)
            }
            Self::Refused(error) => describe_ipc_error(error, None),
        }
    }
}

/// What a host said of its folders, last.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RemoteFolders {
    pub listing: Option<Rc<SshDirectoryListing>>,
    /// What was asked for, as it was typed.
    pub listed_for: Option<String>,
    pub error: Option<RemoteFailure>,
    pub is_loading: bool,
    /// The home folder there, once it was listed.
    pub home: Option<String>,
}

impl RemoteFolders {
    fn take_answer(&mut self, directory: String, answer: Result<SshDirectoryListing, CaughtError>) {
        match answer {
            Ok(listing) => {
                if directory == HOME_DIRECTORY && listing.inside_home {
                    self.home = Some(listing.path.clone());
                }
                self.listing = Some(Rc::new(listing));
                self.error = None;
            }
            Err(error) => {
                self.listing = None;
                self.error = Some(RemoteFailure::Refused(error));
            }
        }
        self.listed_for = Some(directory);
        self.is_loading = false;
    }
}

/// Where the folder of a project on a host is looked for.
#[component]
fn DirectoryBrowser(
    browser: RemoteFolders,
    home: Option<String>,
    onopen: EventHandler<String>,
) -> Element {
    let elsewhere = use_dialog_pieces();
    let RemoteFolders {
        listing,
        error,
        is_loading,
        ..
    } = browser;
    let crumbs = match (&listing, home.filter(|home| !home.is_empty())) {
        (Some(listing), Some(home)) => breadcrumb_of(&listing.path, &home),
        _ => Vec::new(),
    };
    let last = crumbs.len().saturating_sub(1);
    rsx! {
        div { class: "space-y-2", "data-testid": "add-remote-project-browser",
            nav {
                class: "flex flex-wrap items-center gap-0.5 text-xs",
                "aria-label": t!("Path"),
                "data-testid": "add-remote-project-breadcrumb",
                for (index , crumb) in crumbs.into_iter().enumerate() {
                    span {
                        key: "{crumb.path}",
                        class: "inline-flex items-center gap-0.5",
                        if index > 0 {
                            Icon { icon: CHEVRON_RIGHT, size: 12.0, class: "text-fg-faint" }
                        }
                        button {
                            r#type: "button",
                            onclick: move |_| onopen.call(crumb.path.clone()),
                            disabled: index == last,
                            class: "rounded px-1 py-0.5 font-mono text-fg-muted hover:text-fg hover:bg-surface-hover disabled:text-fg-tertiary disabled:hover:bg-transparent",
                            "data-testid": "add-remote-project-crumb",
                            {crumb.label}
                        }
                    }
                }
                if is_loading {
                    Icon { icon: LOADER_CIRCLE, size: 12.0, class: "ml-1 animate-spin text-fg-faint" }
                }
            }
            if let Some(error) = error {
                {elsewhere.reported_error(&error.show(), "add-remote-project-browse-error")}
            }
            if let Some(listing) = listing {
                if listing.exists {
                    ul {
                        class: "max-h-64 overflow-y-auto rounded border border-edge-input bg-surface-control text-sm",
                        "data-testid": "add-remote-project-browse-list",
                        if listing.entries.is_empty() {
                            li { class: "px-3 py-2 text-fg-faint", {t!("No folders here.")} }
                        }
                        for entry in listing.entries.iter() {
                            li { key: "{entry.name}",
                                button {
                                    r#type: "button",
                                    onclick: {
                                        let folder = format!("{}/{}", listing.path, entry.name);
                                        move |_| onopen.call(folder.clone())
                                    },
                                    class: "flex w-full items-center gap-2 px-3 py-1.5 text-left text-fg-tertiary hover:bg-surface-hover",
                                    "data-testid": "add-remote-project-browse-entry",
                                    Icon { icon: FOLDER, size: 14.0, class: "shrink-0 text-fg-faint" }
                                    span { class: "min-w-0 flex-1 truncate font-mono", {entry.name.clone()} }
                                    if entry.is_git_repo {
                                        GitTag {}
                                    }
                                }
                            }
                        }
                    }
                } else {
                    p {
                        class: "text-sm text-fg-faint",
                        "data-testid": "add-remote-project-browse-missing",
                        {t!("This directory is not on the host.")}
                    }
                }
                if listing.truncated {
                    p { class: "text-xs text-fg-faint",
                        {t!("Only the first folders are shown. Type the rest in the Directory field.")}
                    }
                }
            }
        }
    }
}

/// What stands in the form of a project on a host.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RemoteProjectDraft {
    pub folder: String,
    /// `None` until the name is typed over. Then it no longer follows the folder.
    pub name: Option<String>,
    pub is_busy: bool,
    pub error: Option<RemoteFailure>,
    pub suggestions: RemoteFolders,
    pub wants_suggestions: bool,
    pub browser: RemoteFolders,
    pub is_browsing: bool,
}

impl RemoteProjectDraft {
    fn typed(&self) -> TypedDirectory {
        split_typed_directory(&self.folder)
    }

    fn name(&self) -> &str {
        self.name
            .as_deref()
            .unwrap_or_else(|| last_path_segment(&self.folder))
    }

    fn can_add(&self) -> bool {
        !js::trim(&self.folder).is_empty() && !js::trim(self.name()).is_empty() && !self.is_busy
    }

    /// The listing of the folder that is typed, if that is the one the host answered last.
    fn listed(&self) -> Option<&SshDirectoryListing> {
        let listing = self.suggestions.listing.as_deref()?;
        let is_typed = self.suggestions.listed_for.as_ref() == Some(&self.typed().parent);
        (is_typed && listing.exists).then_some(listing)
    }

    fn matches(&self) -> Vec<SshDirectoryEntry> {
        let entries = self.listed().map(|listing| listing.entries.as_slice());
        let tail = self.typed().tail;
        let matches = matching_folders(entries.unwrap_or_default(), &tail).into_iter();
        matches.take(MAX_SUGGESTIONS).cloned().collect()
    }

    /// Where Browse starts: at the typed folder, or at home when that is not one to work in.
    fn browse_start(&self) -> String {
        let home = || self.suggestions.home.clone();
        match self.listed().filter(|listing| listing.inside_home) {
            Some(listing) => listing.path.clone(),
            None => home().unwrap_or_else(|| HOME_DIRECTORY.to_owned()),
        }
    }
}

/// Asks the host for the folders in the one that is opened in Browse. Only the answer to the last question counts.
/// `useDirectoryListing` in the original, which the typed folder has too.
fn use_browsed_folders(host_id: &str, mut draft: Signal<RemoteProjectDraft>) -> Callback<String> {
    let app = use_dialogs_app();
    let latest = use_hook(|| Rc::new(Cell::new(0_u32)));
    let host_id = host_id.to_owned();
    use_callback(move |directory: String| {
        let request = latest.get() + 1;
        latest.set(request);
        draft.write().browser.is_loading = true;
        let answer = app.hosts.list_directories(&host_id, &directory);
        let latest = Rc::clone(&latest);
        spawn(async move {
            let answer = answer.await;
            if latest.get() != request {
                return;
            }
            draft.write().browser.take_answer(directory, answer);
        });
    })
}

/// Asks the host for the folders in the typed one, while it is typed.
fn use_suggested_folders(
    host_id: &str,
    draft: Signal<RemoteProjectDraft>,
    host_state: Option<SshHostConnectionState>,
) {
    let app = use_dialogs_app();
    let host_id = host_id.to_owned();
    let parent = draft.read().typed().parent;
    let connection = use_hook(|| Rc::new(Cell::new((host_state, 0_u32))));
    let (last_state, mut changes) = connection.get();
    if last_state != host_state {
        changes += 1;
        connection.set((host_state, changes));
    }
    use_search_as_typed(
        // Also asked again when the connection changes, so a host that came back gets its suggestions. The changes are
        // counted, because an answer from before one says nothing of the connection after it.
        Some((parent, changes)),
        SUGGESTIONS_DELAY_MS,
        || Rc::new(PageTimers::default()),
        move |(parent, _)| {
            let mut draft = draft;
            draft.write().suggestions.is_loading = true;
            Box::pin(app.hosts.list_directories(&host_id, parent))
        },
        move |(parent, _), answer| {
            let mut draft = draft;
            draft.write().suggestions.take_answer(parent, answer);
        },
    );
}

/// Creates a project and puts it in its group. It goes on when the form that asked is gone, so that a project
/// whose form was closed meanwhile still joins the group.
fn create_in_group(
    app: &DialogsApp,
    input: &ProjectCreateInput,
    group_id: Option<String>,
) -> Running<Result<Shared<Project>, CaughtError>> {
    let (created, window) = (app.projects.create_project(input), Rc::clone(&app.window));
    start(|rest| app.window.spawn(rest), async move {
        let project = created.await?;
        if let Some(group_id) = group_id {
            place_project_in_group(&window, &project.id, &group_id);
        }
        Ok(project)
    })
}

/// The form of a project on a host. `start` is what stands in it at first.
#[component]
pub fn AddRemoteProjectForm(
    host_id: String,
    /// The group the project joins.
    #[props(default)]
    group_id: Option<String>,
    #[props(default)] start: RemoteProjectDraft,
) -> Element {
    let app = use_dialogs_app();
    let outside = use_outside();
    let elsewhere = use_dialog_pieces();
    let host = use_store(app.hosts.store(), {
        let host_id = host_id.clone();
        move |ssh| {
            ssh.hosts
                .iter()
                .find(|status| status.host.id == host_id)
                .cloned()
        }
    });
    let host_state = host.as_ref().map(|status| status.state);
    let host_name = host.map(|status| status.host.name).unwrap_or_default();
    let mut draft = use_signal(|| start);
    use_suggested_folders(&host_id, draft, host_state);
    let load_browser = use_browsed_folders(&host_id, draft);
    let now = draft();
    let parent = now.typed().parent;

    let matches = Rc::new(now.matches());
    let shows_suggestions = now.wants_suggestions && !matches.is_empty();
    let choose_suggestion = use_callback({
        let parent = parent.clone();
        move |entry: SshDirectoryEntry| {
            let mut draft = draft.write();
            draft.folder = choose_folder(&parent, &entry);
            draft.wants_suggestions = true;
        }
    });
    let anchor = use_element_ref();
    let menu = outside.use_suggestion_menu(SuggestionMenuOptions {
        anchor: anchor.clone(),
        item_count: matches.len(),
        open: shows_suggestions,
        onchoose: use_callback({
            let matches = Rc::clone(&matches);
            move |index: usize| {
                if let Some(entry) = matches.get(index) {
                    choose_suggestion.call(entry.clone());
                }
            }
        }),
        ondismiss: use_callback(move |()| draft.write().wants_suggestions = false),
        onreopen: use_callback(move |()| draft.write().wants_suggestions = true),
    });
    let (highlight, set_highlight, handle_menu_key) =
        (menu.highlight, menu.set_highlight, menu.handle_menu_key);

    let close = use_callback({
        let app = app.clone();
        move |()| {
            app.hosts.set(SshState::close_add_project_dialog);
        }
    });
    let add = use_callback({
        let (app, host_id, host_name) = (app, host_id, host_name.clone());
        move |()| {
            let given = draft.peek().clone();
            if !given.can_add() {
                return;
            }
            let (app, host_id, host_name) = (app.clone(), host_id.clone(), host_name.clone());
            let group_id = group_id.clone();
            {
                let mut draft = draft.write();
                draft.is_busy = true;
                draft.error = None;
            }
            // It ends with the form, so a form that was closed adds and opens nothing after its next answer.
            spawn(async move {
                let added = async {
                    let probe = app
                        .hosts
                        .probe_remote_folder(&host_id, &given.folder)
                        .await?;
                    if !probe.exists {
                        return Ok(Err(RemoteFailure::MissingFolder {
                            path: probe.path,
                            host_name,
                        }));
                    }
                    let input = ProjectCreateInput {
                        name: js::trim(given.name()).to_owned(),
                        path: String::new(),
                        remote: Some(Some(ProjectRemote {
                            host_id,
                            path: probe.path,
                        })),
                        github_url: None,
                        default_agent: None,
                        default_model: None,
                        default_effort: None,
                    };
                    create_in_group(&app, &input, group_id).await.map(Ok)
                };
                let error = match added.await {
                    Ok(Ok(project)) => {
                        close.call(());
                        // It goes on by itself when this form is gone.
                        drop(app.projects.open_project(&project.id));
                        return;
                    }
                    Ok(Err(missing)) => missing,
                    Err(error) => RemoteFailure::Refused(error),
                };
                let mut draft = draft.write();
                draft.error = Some(error);
                draft.is_busy = false;
            });
        }
    });

    let browsed = now.browser.listing.clone();
    let can_choose = browsed
        .as_ref()
        .is_some_and(|listing| listing.exists && listing.inside_home);
    let footer = if now.is_browsing {
        rsx! {
            div { class: "flex justify-end gap-3",
                button {
                    r#type: "button",
                    onclick: move |_| draft.write().is_browsing = false,
                    class: "px-4 py-1.5 text-xs text-fg-muted hover:text-fg-secondary border border-edge-input hover:border-fg-faint rounded transition-colors",
                    "data-testid": "add-remote-project-browse-cancel",
                    {t!("Cancel")}
                }
                button {
                    r#type: "button",
                    disabled: !can_choose,
                    onclick: move |_| {
                        if let Some(listing) = &browsed {
                            let mut draft = draft.write();
                            draft.folder.clone_from(&listing.path);
                            draft.is_browsing = false;
                        }
                    },
                    class: "px-4 py-1.5 text-xs rounded transition-colors bg-accent-emphasis hover:bg-accent text-accent-on disabled:opacity-50",
                    "data-testid": "add-remote-project-browse-choose",
                    {t!("Choose")}
                }
            }
        }
    } else {
        rsx! {
            div { class: "flex justify-end gap-3",
                button {
                    r#type: "button",
                    onclick: move |_| close.call(()),
                    class: "px-4 py-1.5 text-xs text-fg-muted hover:text-fg-secondary border border-edge-input hover:border-fg-faint rounded transition-colors",
                    "data-testid": "add-remote-project-cancel",
                    {t!("Cancel")}
                }
                button {
                    r#type: "button",
                    disabled: !now.can_add(),
                    onclick: move |_| add.call(()),
                    class: "inline-flex items-center gap-1.5 px-4 py-1.5 text-xs rounded transition-colors bg-accent-emphasis hover:bg-accent text-accent-on disabled:opacity-50",
                    "data-testid": "add-remote-project-submit",
                    if now.is_busy {
                        Icon { icon: LOADER_CIRCLE, size: 12.0, class: "animate-spin" }
                    }
                    {t!("Add project")}
                }
            }
        }
    };
    let name = now.name().to_owned();
    let (suggestions_error, error) = (now.suggestions.error, now.error);
    let home = now.suggestions.home;
    rsx! {
        BaseDialog {
            onclose: close,
            title: rsx! {
                {t!("Add project on {0}", 0 = &host_name)}
            },
            test_id: "add-remote-project",
            footer,
            if now.is_browsing {
                DirectoryBrowser { browser: now.browser, home, onopen: load_browser }
            } else {
                div { class: "space-y-3",
                    if let Some(state) = host_state {
                        p { class: "text-xs text-fg-faint", "data-testid": "add-remote-project-state",
                            {state_label(state)}
                        }
                    }
                    Field {
                        label: rsx! {
                            span { class: "inline-flex items-center gap-1",
                                {t!("Directory")}
                                {
                                    let text = t!("A folder inside your home on the host, such as ~/code/api");
                                    outside.info_tip(&t!("Directory"), &text)
                                }
                            }
                        },
                        div { class: "flex gap-2",
                            div {
                                onmounted: move |event| anchor.keep(&event),
                                class: "min-w-0 flex-1",
                                input {
                                    onmounted: move |event| {
                                        if let Some(input) = page::mounted(&event) {
                                            page::focus(&input);
                                        }
                                    },
                                    r#type: "text",
                                    class: "{FIELD_CONTROL_CLASS} font-mono",
                                    value: now.folder,
                                    spellcheck: "false",
                                    autocapitalize: "off",
                                    role: "combobox",
                                    "aria-expanded": "{shows_suggestions}",
                                    "aria-controls": shows_suggestions.then_some(SUGGESTIONS_ID),
                                    "aria-autocomplete": "list",
                                    "data-testid": "add-remote-project-folder",
                                    onfocusin: move |_| draft.write().wants_suggestions = true,
                                    onfocusout: move |_| draft.write().wants_suggestions = false,
                                    oninput: move |event| {
                                        {
                                            let mut draft = draft.write();
                                            draft.folder = event.value();
                                            draft.wants_suggestions = true;
                                        }
                                        set_highlight.call(None);
                                    },
                                    onkeydown: move |event: KeyboardEvent| {
                                        if !handle_menu_key.call(event.clone()) && event.key() == Key::Enter {
                                            add.call(());
                                        }
                                    },
                                }
                            }
                            button {
                                r#type: "button",
                                onclick: move |_| {
                                    let start = draft.peek().browse_start();
                                    draft.write().is_browsing = true;
                                    load_browser.call(start);
                                },
                                disabled: home.is_none(),
                                class: "shrink-0 rounded border border-edge-input bg-surface-control px-3 py-1.5 text-sm text-fg-tertiary hover:text-fg transition-colors disabled:opacity-50",
                                "data-testid": "add-remote-project-browse",
                                {t!("Browse")}
                            }
                        }
                        SuggestionMenu {
                            menu,
                            open: shows_suggestions,
                            id: SUGGESTIONS_ID,
                            test_id: "add-remote-project-suggestions",
                            for (index , entry) in matches.iter().enumerate() {
                                SuggestionOption {
                                    key: "{entry.name}",
                                    selected: highlight == Some(index),
                                    onchoose: {
                                        let entry = entry.clone();
                                        move |()| {
                                            choose_suggestion.call(entry.clone());
                                            set_highlight.call(None);
                                        }
                                    },
                                    test_id: "add-remote-project-suggestion",
                                    span { class: "min-w-0 truncate", {entry.name.clone()} }
                                    if entry.is_git_repo {
                                        GitTag {}
                                    }
                                }
                            }
                        }
                        if let Some(error) = suggestions_error {
                            div { class: "mt-1",
                                {elsewhere.reported_error(&error.show(), "add-remote-project-suggestions-error")}
                            }
                        }
                    }
                    Field {
                        label: rsx! {
                            {t!("Name")}
                        },
                        input {
                            r#type: "text",
                            class: FIELD_CONTROL_CLASS,
                            value: name,
                            "data-testid": "add-remote-project-name",
                            oninput: move |event| draft.write().name = Some(event.value()),
                            onkeydown: move |event: KeyboardEvent| {
                                if event.key() == Key::Enter {
                                    add.call(());
                                }
                            },
                        }
                    }
                    p { class: "text-xs text-fg-faint", "data-testid": "add-remote-project-note",
                        {
                            t!("In a git repository, each task gets its own worktree on the host. Otherwise tasks share the folder.")
                        }
                    }
                    if let Some(error) = error {
                        {elsewhere.reported_error(&error.show(), "add-remote-project-error")}
                    }
                }
            }
        }
    }
}

/// The dialog that adds a project: which computer it is on, and then its folder there. A folder of this computer
/// is picked in a dialog of the system.
#[component]
pub fn AddProjectDialogs() -> Element {
    let app = use_dialogs_app();
    let dialog = use_store(app.hosts.store(), |ssh| ssh.add_project_dialog.clone());
    match dialog {
        AddProjectDialog::Closed => VNode::empty(),
        AddProjectDialog::Chooser { group_id } => rsx! {
            AddProjectChooser { group_id }
        },
        AddProjectDialog::Remote { host_id, group_id } => rsx! {
            // A list of one, so that another host gets a new form.
            for host_id in [host_id] {
                AddRemoteProjectForm { key: "{host_id}", host_id: host_id.clone(), group_id: group_id.clone() }
            }
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// By the condition of `openBrowser` in the original.
    #[test]
    fn browse_starts_at_the_typed_folder_only_when_it_is_there_and_in_home() {
        let start = |listed_for: &str, exists: bool, inside_home: bool, home: Option<&str>| {
            let listing = SshDirectoryListing {
                path: "/srv/www".to_owned(),
                inside_home,
                exists,
                truncated: false,
                entries: Vec::new(),
            };
            let draft = RemoteProjectDraft {
                folder: "/srv/www/a".to_owned(),
                suggestions: RemoteFolders {
                    listing: Some(Rc::new(listing)),
                    listed_for: Some(listed_for.to_owned()),
                    home: home.map(str::to_owned),
                    ..RemoteFolders::default()
                },
                ..RemoteProjectDraft::default()
            };
            draft.browse_start()
        };
        let home = Some("/home/dev");
        assert_eq!(start("/srv/www/", true, true, home), "/srv/www");
        assert_eq!(start("/srv/www/", true, false, home), "/home/dev");
        assert_eq!(start("/srv/www/", false, true, home), "/home/dev");
        assert_eq!(start("/srv/", true, true, home), "/home/dev");
        assert_eq!(start("/srv/www/", true, false, None), "~/");
    }
}
