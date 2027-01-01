//! The list of what a source has, to pick from and to import.

pub mod issues;
pub mod rows_in_view;

use std::cell::Cell;
use std::rc::Rc;

use dioxus::prelude::*;
use indexmap::IndexSet;
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_i18n::{ListForm, join_list, language, t};
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    BacklogImportSourcesAddInput, BoardConnectPrefill, ExternalIssue, ExternalSource,
    ImportCacheQuery, ImportCheckCliResult, ImportExecuteInput, ImportExecuteInputIssue,
    ImportExecuteResult, ImportReconcileInput, ImportReconcileInputMode, ImportSource,
    SelectFolderOptions,
};
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::badges::pill::{Pill, PillSize};
use kangentic_ui_common::controls::button_group::{
    ButtonGroup, ButtonGroupOption, ButtonGroupSize,
};
use kangentic_ui_common::dialogs::base_dialog::BaseDialog;
use kangentic_ui_common::outside::{Outside, use_outside};
use kangentic_ui_common::page;
use kangentic_ui_common::pickers::multi_select_dropdown::MultiSelectDropdown;
use kangentic_ui_hooks::format::datetime::LocalTime;
use kangentic_ui_hooks::ipc_error::{describe_ipc_error, rejection_message};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{
    CHECK, CIRCLE_EXCLAMATION_POINT, EYE, EYE_OFF, LOADER_CIRCLE, PAPERCLIP, REFRESH_CW, SEARCH,
};
use kangentic_ui_kit::link::{Core, use_core};
use kangentic_ui_stores::toasts::NewToast;
use kangentic_ui_stores::window::ToastVariant;
use kangentic_ui_stores_board::Running;
use kangentic_ui_stores_board::screen::{Life, use_effect_on};

use self::issues::{
    FilterChoices, IssueFilters, LoadedIssue, StateFilter, UNKNOWN_STATE, display_id,
    sort_by_created_desc,
};
use self::rows_in_view::use_rows_in_view;
use crate::import::import_providers::{
    ProviderAuth, ProviderSetupDialogProps, SourceTypeOption, get_provider_for_source,
    get_provider_label, get_source_icon, get_source_type_option,
};
use crate::messages::{
    ImportCheckCli, ImportExecute, ImportGetCached, ImportReconcile, ImportSourcesAdd,
    ImportSourcesRemove, SelectFolder,
};
use crate::stores::{BacklogStores, use_backlog_stores};
use kangentic_ui_common::asking::{Host, Show, ask, go_on, use_life};

/// The labels a row has room for.
const SHOWN_LABELS: usize = 4;

/// The label the source puts on all it imports.
fn source_task_label(source: &ImportSource) -> Option<String> {
    let label = js::trim(source.task_label.as_ref()?);
    (!label.is_empty()).then(|| label.to_owned())
}

/// `text && ...`: an empty text is as good as none.
fn shown_error(error: Signal<Option<String>>) -> Option<String> {
    let error = error.read();
    error.as_ref().filter(|text| !text.is_empty()).cloned()
}

fn toggle(set: &mut IndexSet<String>, value: String) {
    if !set.shift_remove(&value) {
        set.insert(value);
    }
}

/// The state of the dialog. Clones are the same one.
#[derive(Clone)]
struct ImportList {
    source: ImportSource,
    issues: Signal<Vec<LoadedIssue>>,
    selected_ids: Signal<IndexSet<String>>,
    loading: Signal<bool>,
    syncing: Signal<bool>,
    importing: Signal<bool>,
    filters: Signal<IssueFilters>,
    error: Signal<Option<String>>,
    cli_error: Signal<Option<String>>,
    setup_dialog_open: Signal<bool>,
    setup_dialog_prefill: Signal<Option<BoardConnectPrefill>>,
    choosing_folder: Signal<bool>,
    /// Goes up with each request that makes the answers to those before it too old, and when the dialog goes.
    fetch_sequence: Rc<Cell<u32>>,
    /// The project that was open when the dialog opened.
    project_id: Rc<Option<String>>,
    core: Core,
    outside: Rc<dyn Outside>,
    stores: BacklogStores,
    life: Life,
    host: Option<Host>,
    onclose: EventHandler<()>,
    onsourcereplaced: Option<EventHandler<ImportSource>>,
}

fn use_import_list(
    source: ImportSource,
    onclose: EventHandler<()>,
    onsourcereplaced: Option<EventHandler<ImportSource>>,
) -> ImportList {
    let outside = use_outside();
    let project_id = use_hook(|| Rc::new(outside.current_project_id()));
    let fetch_sequence = use_hook(|| Rc::new(Cell::new(0)));
    use_drop({
        let fetch_sequence = Rc::clone(&fetch_sequence);
        move || fetch_sequence.set(fetch_sequence.get() + 1)
    });
    // The screen around this one, and not what this one hands to its own dialog.
    let host = use_hook(try_consume_context::<Host>);
    let life = use_life();
    ImportList {
        source,
        issues: use_signal(Vec::new),
        selected_ids: use_signal(IndexSet::new),
        loading: use_signal(|| true),
        syncing: use_signal(|| true),
        importing: use_signal(|| false),
        filters: use_signal(IssueFilters::default),
        error: use_signal(|| None),
        cli_error: use_signal(|| None),
        setup_dialog_open: use_signal(|| false),
        setup_dialog_prefill: use_signal(|| None),
        choosing_folder: use_signal(|| false),
        fetch_sequence,
        project_id,
        core: use_core(),
        outside,
        stores: use_backlog_stores(),
        life,
        host,
        onclose,
        onsourcereplaced,
    }
}

impl ImportList {
    fn provider_auth(&self) -> Option<ProviderAuth> {
        get_provider_for_source(&self.source.source)?.auth
    }

    fn source_type(&self) -> Option<&'static SourceTypeOption> {
        get_source_type_option(&self.source.source)
    }

    fn is_latest(&self, token: u32) -> bool {
        self.fetch_sequence.get() == token
    }

    /// The original also tells the screen around the dialog when the dialog is gone.
    fn can_tell(&self) -> bool {
        !self.life.is_over() || self.host.as_ref().is_some_and(|Host(host)| !host.is_over())
    }

    async fn check_cli(&self) -> Result<ImportCheckCliResult, CaughtError> {
        let Some(source) = self.source.source.known() else {
            // The message has no name for a tracker of a later version. The original's core answers this.
            let source = self.source.source.as_str();
            return Ok(ImportCheckCliResult {
                available: false,
                authenticated: false,
                error: Some(t!("Unsupported source: {source}", source = source)),
            });
        };
        let repository = Some(self.source.repository.clone());
        ask(&self.core, ImportCheckCli { source, repository }).await
    }

    fn stop_waiting(&self) {
        self.loading.show(false);
        self.syncing.show(false);
    }

    /// Asks the tracker what is new, or for everything again.
    fn reconcile(&self, mode: ImportReconcileInputMode) {
        let list = self.clone();
        drop(go_on(async move {
            let token = list.fetch_sequence.get() + 1;
            list.fetch_sequence.set(token);
            list.syncing.show(true);
            list.error.show(None);
            let input = ImportReconcileInput {
                source: list.source.source.clone(),
                repository: list.source.repository.clone(),
                project_id: (*list.project_id).clone(),
                mode: Some(mode),
            };
            let result = ask(&list.core, ImportReconcile { input }).await;
            if !list.is_latest(token) {
                return;
            }
            match result {
                Ok(result) => {
                    list.show_issues(result.issues);
                }
                Err(error) => {
                    let message = describe_ipc_error(&error, Some(&t!("Failed to sync issues")));
                    list.error.show(Some(message));
                    if list.provider_auth().is_some() {
                        list.recheck_sign_in(token).await;
                    }
                }
            }
            if list.is_latest(token) {
                list.stop_waiting();
            }
        }));
    }

    /// The sign-in may have stopped working, which says more than that the list could not be read.
    async fn recheck_sign_in(&self, token: u32) {
        match self.check_cli().await {
            Ok(cli) => {
                if self.is_latest(token) && cli.available && !cli.authenticated {
                    self.error.show(None);
                    self.cli_error
                        .show(Some(cli.error.unwrap_or_else(|| t!("CLI not available"))));
                }
            }
            Err(error) => {
                self.outside
                    .report_renderer_failure("backlog", "import-recheck-sign-in", &error);
            }
        }
    }

    fn show_issues(&self, issues: Vec<ExternalIssue>) -> bool {
        let issues: Vec<LoadedIssue> = sort_by_created_desc(issues)
            .into_iter()
            .map(Into::into)
            .collect();
        let has_some = !issues.is_empty();
        self.issues.show(issues);
        has_some
    }

    /// Asks the tracker for the list once its sign-in is known to work, and what was kept of it has shown.
    fn check_then_reconcile(&self, after_cache: Option<Running<()>>) {
        let token = self.fetch_sequence.get();
        let list = self.clone();
        drop(go_on(async move {
            let cli = list.check_cli().await;
            if !list.is_latest(token) {
                return;
            }
            let refusal = match cli {
                Ok(cli) if cli.available && cli.authenticated => None,
                Ok(cli) => Some(cli.error.unwrap_or_else(|| t!("CLI not available"))),
                Err(error) if error.name.is_some() => Some(rejection_message(&error).to_owned()),
                Err(_) => Some(t!("CLI check failed")),
            };
            if refusal.is_some() {
                list.cli_error.show(refusal);
                list.stop_waiting();
                return;
            }
            if let Some(after_cache) = after_cache {
                after_cache.await;
            }
            if list.is_latest(token) {
                list.reconcile(ImportReconcileInputMode::Incremental);
            }
        }));
    }

    fn open(&self) {
        let token = self.fetch_sequence.get();
        let list = self.clone();
        let cached = go_on(async move {
            let input = ImportCacheQuery {
                source: list.source.source.clone(),
                repository: list.source.repository.clone(),
                project_id: (*list.project_id).clone(),
            };
            // The original says nothing of a cache that cannot be read. The tracker is asked next.
            let cached = ask(&list.core, ImportGetCached { input }).await;
            if let Some(cached) = cached.ok().filter(|_| list.is_latest(token))
                && list.show_issues(cached.issues)
            {
                list.loading.show(false);
            }
        });
        self.check_then_reconcile(Some(cached));
    }

    /// Picks another folder for a source whose folder is gone.
    fn choose_folder(&self) {
        let folder_dialog_title = self
            .source_type()
            .and_then(|source_type| source_type.folder_dialog_title);
        let Some(folder_dialog_title) =
            folder_dialog_title.filter(|_| !*self.choosing_folder.peek())
        else {
            return;
        };
        self.choosing_folder.show(true);
        let list = self.clone();
        drop(go_on(async move {
            let options = Some(SelectFolderOptions {
                title: Some(folder_dialog_title.show()),
                ..SelectFolderOptions::default()
            });
            let chosen = async {
                let folder = ask(&list.core, SelectFolder { options }).await?;
                let Some(url) = folder.filter(|folder| !folder.is_empty()) else {
                    return Ok(None);
                };
                let input = BacklogImportSourcesAddInput {
                    source: list.source.source.clone(),
                    url,
                    task_label: source_task_label(&list.source),
                    name: None,
                };
                ask(&list.core, ImportSourcesAdd { input }).await.map(Some)
            };
            let chosen = chosen.await;
            if let Err(error) = &chosen {
                list.outside
                    .report_renderer_failure("backlog", "import-choose-folder", error);
                let message = describe_ipc_error(error, Some(&t!("Failed to add source")));
                list.cli_error.show(Some(message));
            }
            list.choosing_folder.show(false);
            let Ok(Some(replacement)) = chosen else {
                return;
            };
            if replacement.id == list.source.id {
                list.reconnected();
                return;
            }
            let id = list.source.id.clone();
            if let Err(error) = ask(&list.core, ImportSourcesRemove { id }).await {
                list.outside.report_renderer_failure(
                    "backlog",
                    "import-remove-replaced-source",
                    &error,
                );
            }
            if let Some(onsourcereplaced) = list.onsourcereplaced.filter(|_| list.can_tell()) {
                onsourcereplaced.call(replacement);
            }
        }));
    }

    fn open_setup_dialog(&self) {
        let list = self.clone();
        drop(go_on(async move {
            let mut prefill = None;
            if let Some(auth) = list.provider_auth().filter(|auth| auth.checks_pasted_link) {
                match auth
                    .status(&list.core, Some(list.source.repository.clone()))
                    .await
                {
                    Ok(status) => prefill = status.prefill,
                    Err(error) => {
                        list.outside.report_renderer_failure(
                            "backlog",
                            "import-connect-prefill",
                            &error,
                        );
                    }
                }
            }
            list.setup_dialog_prefill.show(prefill);
            list.setup_dialog_open.show(true);
        }));
    }

    fn reconnected(&self) {
        self.stores.after_sign_in_saved(&self.core, &self.outside);
        self.setup_dialog_open.show(false);
        self.cli_error.show(None);
        self.syncing.show(true);
        if self
            .issues
            .try_peek_unchecked()
            .is_ok_and(|issues| issues.is_empty())
        {
            self.loading.show(true);
        }
        self.check_then_reconcile(None);
    }

    fn change_filters(&self, change: impl FnOnce(&mut IssueFilters)) {
        let mut filters = self.filters;
        change(&mut filters.write());
    }

    fn change_state_filter(&self, state: StateFilter) {
        self.change_filters(|filters| filters.state = state);
        self.selected_ids.show(IndexSet::new());
    }

    /// Imports what is picked, and also what the filters hide by now.
    fn import(&self) {
        let selected: Vec<_> = {
            let (issues, selected_ids) = (self.issues.peek(), self.selected_ids.peek());
            let selected = issues
                .iter()
                .filter(|issue| selected_ids.contains(&**issue.id()));
            selected.map(to_import).collect()
        };
        if selected.is_empty() {
            return;
        }
        self.importing.show(true);
        let input = ImportExecuteInput {
            source: self.source.source.clone(),
            repository: self.source.repository.clone(),
            source_id: Some(self.source.id.clone()),
            task_label: source_task_label(&self.source),
            issues: selected,
        };
        let list = self.clone();
        drop(go_on(async move {
            match ask(&list.core, ImportExecute { input }).await {
                // The original also does all of this when the dialog was closed in the meantime.
                Ok(result) => {
                    let title = t!("Issues imported");
                    let message = t!("{summary}.", summary = summary_of(&result));
                    let toast = NewToast::timed(ToastVariant::Success, title, message);
                    list.stores.toasts.add_toast(toast);
                    drop(list.stores.backlog.load_backlog());
                    if list.can_tell() {
                        list.onclose.call(());
                    }
                }
                Err(error) => {
                    list.error.show(Some(if error.name.is_some() {
                        rejection_message(&error).to_owned()
                    } else {
                        t!("Import failed")
                    }));
                    list.importing.show(false);
                }
            }
        }));
    }
}

fn to_import(issue: &LoadedIssue) -> ImportExecuteInputIssue {
    ImportExecuteInputIssue {
        external_id: issue.external_id.clone(),
        external_url: issue.external_url.clone(),
        title: issue.title.clone(),
        body: issue.body.clone(),
        labels: issue.labels.clone(),
        assignee: issue.assignee.clone(),
        file_attachments: issue.file_attachments.clone(),
        priority: issue.priority.clone(),
        item_type: issue.work_item_type.clone(),
        due_date: issue.due_date.clone(),
    }
}

/// `2 imported, 1 already in the backlog`
fn summary_of(result: &ImportExecuteResult) -> String {
    let mut parts = vec![t!(
        "{importedCount} imported",
        importedCount = result.imported.to_string()
    )];
    if result.skipped_duplicates > 0.0 {
        let count = result.skipped_duplicates.to_string();
        parts.push(t!(
            "{duplicateCount} already in the backlog",
            duplicateCount = count
        ));
    }
    if result.skipped_attachments > 0.0 {
        parts.push(t!(
            "{skippedAttachmentCount, plural, one {# attachment skipped} other {# attachments skipped}}",
            skippedAttachmentCount = result.skipped_attachments.get()
        ));
    }
    if let Some(count) = result.detail_unavailable.filter(|count| *count > 0.0) {
        parts.push(t!(
            "comments unavailable for {detailUnavailableCount, plural, one {# item} other {# items}}",
            detailUnavailableCount = count.get()
        ));
    }
    join_list(language(), ListForm::Short, &parts)
}

/// The dialog that lists what a source has. What it is given has to come from `use_callback`, because it tells
/// the screen around it more after it has closed.
#[component]
pub fn ImportDialog(
    source: ImportSource,
    onclose: EventHandler<()>,
    /// The folder of the source is another one now, so it has another id.
    onsourcereplaced: Option<EventHandler<ImportSource>>,
) -> Element {
    let list = use_import_list(source, onclose, onsourcereplaced);
    // The dialog that connects the tracker can save after it was cancelled.
    use_context_provider(|| Host(list.life.clone()));
    use_effect_on((), {
        let list = list.clone();
        move |()| list.open()
    });
    let (issues, filters, selected_ids) = (list.issues, list.filters, list.selected_ids);
    let choices = use_memo(move || FilterChoices::of(&issues.read()));
    let filtered = use_memo(move || filters.read().leave(&issues.read()));
    let selectable = use_memo(move || {
        let filtered = filtered.read();
        let selectable = filtered.iter().filter(|issue| !issue.already_imported);
        let ids: Vec<Rc<str>> = selectable.map(|issue| Rc::clone(issue.id())).collect();
        ids
    });
    let (saved, setup_dialog_open) = (list.clone(), list.setup_dialog_open);
    let onsaved = use_callback(move |()| saved.reconnected());
    let onsetupclosed = use_callback(move |()| setup_dialog_open.show(false));

    let is_setup_open = setup_dialog_open();
    let setup_dialog = list.provider_auth().filter(|_| is_setup_open).map(|auth| {
        auth.kind.draw_setup_dialog(ProviderSetupDialogProps {
            onclose: onsetupclosed,
            onsaved,
            initial_error: list.cli_error.read().clone(),
            prefill: list.setup_dialog_prefill.read().clone(),
            notice: None,
        })
    });
    let cli_error = shown_error(list.cli_error);
    let error = shown_error(list.error);
    let (loading, syncing) = ((list.loading)(), (list.syncing)());
    let is_listed = cli_error.is_none() && !loading;
    let selectable_count = selectable.read().len();
    let is_empty = !loading
        && !syncing
        && cli_error.is_none()
        && filtered.read().is_empty()
        && error.is_none();
    rsx! {
        BaseDialog {
            onclose,
            header: draw_header(&list),
            footer: draw_footer(&list, filtered.read().len()),
            raw_body: true,
            class: "w-[900px] h-[80vh]",
            prevent_backdrop_close: (list.importing)(),
            suppress_escape: is_setup_open,
            test_id: "import-dialog",
            {draw_filters(&list, &choices.read())}
            if let Some(cli_error) = cli_error {
                {draw_cli_error(&list, cli_error)}
            }
            if let Some(error) = error {
                {draw_error(&list, error)}
            }
            if is_listed && selectable_count > 0 {
                div { class: "flex items-center gap-2 px-4 py-1.5 border-b border-edge/30 bg-surface-hover/20 flex-shrink-0",
                    // The original compares how many there are and not which, so what a filter hides counts too.
                    input {
                        r#type: "checkbox",
                        checked: selected_ids.read().len() == selectable_count,
                        onchange: move |_| {
                            let selectable = selectable.peek();
                            let are_all_selected = selected_ids.peek().len() == selectable.len();
                            let ids = selectable.iter().filter(|_| !are_all_selected);
                            selected_ids.show(ids.map(|id| id.to_string()).collect());
                        },
                        class: "accent-accent-emphasis",
                        "data-testid": "import-select-all",
                    }
                    span { class: "text-xs text-fg-faint", {t!("Select all")} }
                }
            }
            IssueRows {
                issues: filtered,
                selected_ids,
                is_listed,
                source_task_label: source_task_label(&list.source),
                if loading {
                    div {
                        "data-testid": "import-loading",
                        class: "flex items-center justify-center h-full min-h-[400px]",
                        Icon { icon: LOADER_CIRCLE, size: 48.0, class: "animate-spin text-fg-faint" }
                    }
                }
                if is_empty {
                    {draw_empty(&list)}
                }
            }
            if syncing && !loading {
                div {
                    "data-testid": "import-syncing",
                    class: "flex items-center justify-center gap-2 py-2 border-t border-edge/30 text-xs text-fg-faint flex-shrink-0",
                    Icon { icon: LOADER_CIRCLE, size: 12.0, class: "animate-spin" }
                    {t!("Syncing...")}
                }
            }
        }
        {setup_dialog}
    }
}

fn draw_header(list: &ImportList) -> Element {
    let source = &list.source;
    let items_have_no_state = list
        .source_type()
        .is_some_and(|source_type| source_type.items_have_no_state);
    let has_states = source.source != ExternalSource::GithubProjects && !items_have_no_state;
    let label = source.label.clone();
    let state = list.filters.read().state;
    let list = list.clone();
    rsx! {
        div { class: "flex items-center gap-3 px-4 py-3 border-b border-edge",
            span { class: "text-fg-muted", {get_source_icon(&source.source, Some(16.0))} }
            div { class: "flex items-center gap-1.5",
                span { class: "font-medium text-sm text-fg", {label} }
                span { class: "text-xs text-fg-faint", {get_provider_label(source.source.as_str())} }
            }
            div { class: "flex-1" }
            if has_states {
                ButtonGroup {
                    size: ButtonGroupSize::Sm,
                    options: vec![
                        ButtonGroupOption {
                            value: StateFilter::Open,
                            label: t!("Open", context: "import state filter"),
                        },
                        ButtonGroupOption {
                            value: StateFilter::Closed,
                            label: t!("Closed", context: "import state filter"),
                        },
                        ButtonGroupOption {
                            value: StateFilter::All,
                            label: t!("All", context: "import state filter"),
                        },
                    ],
                    value: state,
                    onchange: move |state| list.change_state_filter(state),
                }
            }
        }
    }
}

fn draw_footer(list: &ImportList, shown_count: usize) -> Element {
    let selected_count = list.selected_ids.read().len();
    let loaded_count = list.issues.read().len();
    let importing = (list.importing)();
    let is_subset = {
        let filters = list.filters.read();
        filters.are_active() || filters.hide_imported
    };
    let count_label = if selected_count > 0 {
        t!("{selectedCount} selected", selectedCount = selected_count)
    } else if is_subset {
        t!(
            "{shownCount} of {loadedCount, plural, one {# item} other {# items}}",
            shownCount = shown_count,
            loadedCount = loaded_count
        )
    } else {
        t!(
            "{loadedCount, plural, one {# item loaded} other {# items loaded}}",
            loadedCount = loaded_count
        )
    };
    let button_label = if importing {
        t!("Importing...")
    } else if selected_count > 0 {
        t!("Import ({selectedCount})", selectedCount = selected_count)
    } else {
        t!("Import", context: "button")
    };
    let onclose = list.onclose;
    let list = list.clone();
    rsx! {
        div { class: "flex items-center justify-between",
            span { class: "text-xs text-fg-faint", {count_label} }
            div { class: "flex gap-2",
                button {
                    r#type: "button",
                    onclick: move |_| onclose.call(()),
                    class: "px-3 py-1 text-xs text-fg-muted hover:text-fg border border-edge/50 rounded transition-colors",
                    {t!("Cancel", context: "button")}
                }
                button {
                    r#type: "button",
                    onclick: move |_| list.import(),
                    disabled: selected_count == 0 || importing,
                    class: "flex items-center gap-1.5 px-3 py-1 text-xs font-medium bg-accent-emphasis hover:bg-accent text-accent-on rounded transition-colors disabled:opacity-50",
                    "data-testid": "import-execute-btn",
                    if importing {
                        Icon { icon: LOADER_CIRCLE, size: 12.0, class: "animate-spin" }
                    }
                    {button_label}
                }
            }
        }
    }
}

/// One of the menus to filter by.
struct FilterMenu {
    label: String,
    key: &'static str,
    prefix: &'static str,
    options: Vec<String>,
    /// Which of the sets of the filters it changes.
    set: fn(&mut IssueFilters) -> &mut IndexSet<String>,
    selected: IndexSet<String>,
}

fn draw_filters(list: &ImportList, choices: &FilterChoices) -> Element {
    let filters = list.filters.read().clone();
    let menus = [
        FilterMenu {
            label: t!("Type", context: "import filter"),
            key: "type",
            prefix: "",
            options: choices.types.clone(),
            set: |filters| &mut filters.types,
            selected: filters.types,
        },
        FilterMenu {
            label: t!("Status", context: "import filter"),
            key: "status",
            prefix: "",
            options: choices.statuses.clone(),
            set: |filters| &mut filters.statuses,
            selected: filters.statuses,
        },
        FilterMenu {
            label: t!("Assignee", context: "import filter"),
            key: "assignee",
            prefix: "@",
            options: choices.assignees.clone(),
            set: |filters| &mut filters.assignees,
            selected: filters.assignees,
        },
        FilterMenu {
            label: t!("Label", context: "import filter"),
            key: "label",
            prefix: "",
            options: choices.labels.clone(),
            set: |filters| &mut filters.labels,
            selected: filters.labels,
        },
    ];
    let menus = menus.into_iter().filter(|menu| !menu.options.is_empty());
    let menus = menus.map(|menu| {
        let set = menu.set;
        let (toggled, cleared) = (list.clone(), list.clone());
        rsx! {
            MultiSelectDropdown {
                key: "{menu.key}",
                label: menu.label,
                test_id_key: menu.key,
                options: menu.options.into_iter().map(Into::into).collect::<Vec<_>>(),
                selected: menu.selected,
                ontoggle: move |value| toggled.change_filters(|filters| toggle(set(filters), value)),
                onclear: move |()| cleared.change_filters(|filters| set(filters).clear()),
                prefix: menu.prefix,
            }
        }
    });
    let hide_imported = filters.hide_imported;
    let imported_class = if hide_imported {
        "text-accent-fg border-accent/50 bg-accent-bg/10"
    } else {
        "text-fg-muted border-edge/50 hover:text-fg hover:bg-surface-hover/40"
    };
    let (typed, hid) = (list.clone(), list.clone());
    rsx! {
        div { class: "flex items-center gap-2 px-4 py-2 border-b border-edge/50",
            div { class: "relative flex-1",
                Icon {
                    icon: SEARCH,
                    size: 14.0,
                    class: "absolute left-2.5 top-1/2 -translate-y-1/2 text-fg-disabled",
                }
                input {
                    r#type: "text",
                    value: filters.text,
                    oninput: move |event| typed.change_filters(|filters| filters.text = event.value()),
                    placeholder: t!("Filter by ID, title, label, or assignee..."),
                    class: "w-full bg-surface/50 border border-edge/50 rounded text-sm text-fg placeholder-fg-muted pl-8 pr-3 py-1.5 outline-none focus:border-edge-input",
                    "data-testid": "import-search",
                }
            }
            {menus}
            Tooltip {
                label: if hide_imported { t!("Show imported items") } else { t!("Hide imported items") },
                draw: move |tip: Vec<Attribute>| {
                    let list = hid.clone();
                    rsx! {
                        button {
                            r#type: "button",
                            onclick: move |_| {
                                list.change_filters(|filters| filters.hide_imported = !filters.hide_imported);
                            },
                            class: "flex items-center gap-1 px-2 py-1.5 text-xs border rounded transition-colors whitespace-nowrap {imported_class}",
                            ..tip,
                            Icon { icon: if hide_imported { EYE_OFF } else { EYE }, size: 10.0 }
                            {t!("Imported", context: "import filter")}
                        }
                    }
                },
            }
        }
    }
}

/// Why the tracker cannot be asked, with a way out where there is one.
fn draw_cli_error(list: &ImportList, message: String) -> Element {
    let is_folder = list
        .source_type()
        .is_some_and(|source_type| source_type.folder_dialog_title.is_some());
    let has_sign_in = list.provider_auth().is_some();
    let has_button = is_folder || has_sign_in;
    let items_class = if has_button {
        "items-center"
    } else {
        "items-start"
    };
    let icon_class = if has_button { "" } else { "mt-0.5" };
    let source_type_label = get_provider_label(list.source.source.as_str());
    let (chosen, connected) = (list.clone(), list.clone());
    rsx! {
        div {
            class: "px-4 py-3 m-3 rounded bg-danger/10 border border-danger/20",
            "data-testid": "import-cli-error",
            div { class: "flex gap-2 {items_class}",
                Icon {
                    icon: CIRCLE_EXCLAMATION_POINT,
                    size: 14.0,
                    class: "text-danger shrink-0 {icon_class}",
                }
                div { class: "flex-1 min-w-0 text-xs text-danger whitespace-pre-wrap break-words",
                    {message}
                }
                if is_folder {
                    button {
                        r#type: "button",
                        onclick: move |_| chosen.choose_folder(),
                        disabled: (list.choosing_folder)(),
                        class: "shrink-0 px-3 py-1 text-xs font-medium bg-accent-emphasis hover:bg-accent text-accent-on rounded transition-colors whitespace-nowrap disabled:opacity-50",
                        "data-testid": "import-choose-folder-btn",
                        {t!("Choose folder", context: "import error banner")}
                    }
                }
                if has_sign_in {
                    button {
                        r#type: "button",
                        onclick: move |_| connected.open_setup_dialog(),
                        class: "shrink-0 px-3 py-1 text-xs font-medium bg-accent-emphasis hover:bg-accent text-accent-on rounded transition-colors whitespace-nowrap",
                        "data-testid": "import-connect-provider-btn",
                        {
                            t!(
                                "Connect {sourceTypeLabel}", context : "import error banner", sourceTypeLabel =
                                source_type_label
                            )
                        }
                    }
                }
            }
        }
    }
}

/// Why the list could not be read, or not imported.
fn draw_error(list: &ImportList, message: String) -> Element {
    let syncing = (list.syncing)();
    let list = list.clone();
    rsx! {
        div { class: "px-4 py-2 m-3 rounded bg-danger/10 border border-danger/20",
            div { class: "flex items-center gap-2",
                Icon {
                    icon: CIRCLE_EXCLAMATION_POINT,
                    size: 14.0,
                    class: "text-danger shrink-0",
                }
                span { class: "text-xs text-danger", {message} }
                button {
                    r#type: "button",
                    onclick: move |_| list.reconcile(ImportReconcileInputMode::Incremental),
                    disabled: syncing,
                    class: "ml-auto text-xs text-accent-fg hover:underline disabled:opacity-50 disabled:no-underline",
                    {t!("Retry")}
                }
            }
        }
    }
}

/// Why there is nothing in the list.
fn draw_empty(list: &ImportList) -> Element {
    let is_filtered = list.filters.read().are_active();
    let are_all_imported = {
        let issues = list.issues.read();
        !issues.is_empty() && issues.iter().all(|issue| issue.already_imported)
    };
    let syncing = (list.syncing)();
    let (refreshed, cleared) = (list.clone(), list.clone());
    rsx! {
        div {
            "data-testid": "import-empty-state",
            class: "flex flex-col items-center justify-center flex-1 min-h-[200px] text-fg-faint gap-2",
            if are_all_imported && !is_filtered {
                Icon { icon: CHECK, size: 24.0, class: "text-success" }
                span { class: "text-sm", {t!("All items have been imported")} }
                button {
                    r#type: "button",
                    onclick: move |_| refreshed.reconcile(ImportReconcileInputMode::Full),
                    disabled: syncing,
                    class: "flex items-center gap-1.5 mt-1 text-xs text-accent-fg hover:underline disabled:opacity-50 disabled:no-underline",
                    Icon { icon: REFRESH_CW, size: 12.0 }
                    {t!("Refresh to check for new items")}
                }
            } else if is_filtered {
                span {
                    "data-testid": "import-empty-state-message",
                    class: "text-sm",
                    {t!("No items match your filters")}
                }
                button {
                    r#type: "button",
                    onclick: move |_| cleared.change_filters(IssueFilters::clear),
                    "data-testid": "import-clear-filters-btn",
                    class: "text-xs text-accent-fg hover:underline",
                    {t!("Clear filters")}
                }
            } else {
                span { class: "text-sm", {t!("No items found")} }
            }
        }
    }
}

/// What scrolls: the rows in view of a list that can be long, and what shows in place of them. It is a part of its
/// own, so a step of the scroll draws the rows again and not the whole dialog.
#[component]
fn IssueRows(
    issues: ReadSignal<Vec<LoadedIssue>>,
    selected_ids: Signal<IndexSet<String>>,
    is_listed: bool,
    source_task_label: Option<String>,
    children: Element,
) -> Element {
    let view = use_rows_in_view();
    let issues = issues.read();
    let is_listed = is_listed && !issues.is_empty();
    let (placed, total) = {
        let mut rows = view.rows.borrow_mut();
        let placed = rows.draw(issues.iter().map(|issue| Rc::clone(issue.id())).collect());
        (placed, is_listed.then(|| rows.total()))
    };
    view.use_drawn((placed.clone(), total));
    let ontoggle = use_callback(move |id: String| {
        let mut selected_ids = selected_ids;
        toggle(&mut selected_ids.write(), id);
    });
    let rows = placed
        .into_iter()
        .filter_map(|row| Some((row, issues.get(row.index)?.clone())));
    let rows = rows.map(|(row, issue)| {
        let view = view.clone();
        let (index, start) = (row.index, row.start);
        let is_selected = selected_ids.read().contains(&**issue.id());
        rsx! {
            div {
                key: "{issue.id()}",
                "data-index": "{index}",
                onmounted: move |event| view.mounted(index, &event),
                style: "position: absolute; top: 0px; left: 0px; width: 100%; transform: translateY({start}px);",
                ImportIssueRow {
                    issue,
                    selected: is_selected,
                    ontoggle,
                    source_task_label: source_task_label.clone(),
                }
            }
        }
    });
    let attached = view.clone();
    rsx! {
        div {
            onmounted: move |event| attached.attach(&event),
            class: "overflow-y-auto flex-1 min-h-0",
            if let Some(total) = total {
                div { style: "height: {total}px; position: relative;", {rows} }
            }
            {children}
        }
    }
}

#[component]
pub fn ImportIssueRow(
    issue: LoadedIssue,
    selected: bool,
    ontoggle: EventHandler<String>,
    source_task_label: Option<String>,
) -> Element {
    let is_imported = issue.already_imported;
    let is_project = issue.external_source == ExternalSource::GithubProjects;
    let shown_id = Some(display_id(&issue)).filter(|id| !id.is_empty() && *id != issue.title);
    // The label of the source comes first, unless the issue has it already.
    let has_label = |label: &String| {
        let label = label.to_lowercase();
        issue
            .labels
            .iter()
            .any(|other| other.to_lowercase() == label)
    };
    let source_label = source_task_label.filter(|label| !has_label(label));
    let labels: Vec<String> = source_label
        .into_iter()
        .chain(issue.labels.iter().cloned())
        .collect();
    let more_labels = labels.len().saturating_sub(SHOWN_LABELS);
    let row_class = if is_imported {
        "opacity-50 bg-surface-hover/10"
    } else {
        "hover:bg-surface-hover/30 cursor-pointer"
    };
    let title_class = if is_imported {
        "text-fg-muted"
    } else {
        "text-fg"
    };
    let work_item_type = issue.work_item_type.clone().filter(|kind| !kind.is_empty());
    let has_state = !issue.state.is_empty() && issue.state != UNKNOWN_STATE;
    let assignee = issue
        .assignee
        .clone()
        .filter(|assignee| !assignee.is_empty());
    let has_date = !is_project && !issue.created_at.is_empty();
    let (clicked, checked) = (issue.clone(), issue.clone());
    rsx! {
        div {
            class: "flex items-start gap-2.5 px-4 py-2.5 border-b border-edge/20 transition-colors select-none {row_class}",
            onclick: move |_| {
                if !is_imported {
                    ontoggle.call(clicked.external_id.clone());
                }
            },
            "data-testid": "import-issue-{issue.external_id}",
            div { class: "pt-0.5",
                if is_imported {
                    div { class: "w-4 h-4 flex items-center justify-center",
                        Icon { icon: CHECK, size: 14.0, class: "text-success" }
                    }
                } else {
                    input {
                        r#type: "checkbox",
                        checked: selected,
                        onchange: move |_| ontoggle.call(checked.external_id.clone()),
                        onclick: move |event| page::stop(&event),
                        class: "accent-accent-emphasis",
                    }
                }
            }
            div { class: "flex-1 min-w-0",
                div { class: "flex items-center gap-2",
                    if let Some(shown_id) = shown_id {
                        span { class: "text-xs text-fg-faint font-mono shrink-0", {shown_id} }
                    }
                    span { class: "text-sm {title_class} truncate", {issue.title.clone()} }
                    if is_imported {
                        span { class: "text-[11px] text-fg-faint bg-surface-hover/50 px-1.5 py-0.5 rounded shrink-0",
                            {t!("imported", context: "import row badge")}
                        }
                    }
                }
                div { class: "flex items-center gap-2 mt-1",
                    if let Some(work_item_type) = work_item_type {
                        Pill {
                            size: PillSize::Sm,
                            class: "bg-accent-bg/20 text-accent-fg border border-accent/20",
                            {work_item_type}
                        }
                    }
                    if has_state {
                        span { class: "text-[11px] text-fg-muted bg-surface-hover/40 px-1.5 py-0.5 rounded shrink-0",
                            {issue.state.clone()}
                        }
                    }
                    for label in labels.into_iter().take(SHOWN_LABELS) {
                        Pill {
                            size: PillSize::Sm,
                            class: "border border-edge/40 text-fg-muted",
                            {label}
                        }
                    }
                    if more_labels > 0 {
                        span { class: "text-[11px] text-fg-faint",
                            "+"
                            "{more_labels}"
                        }
                    }
                    if let Some(assignee) = assignee {
                        span { class: "text-[11px] text-fg-faint shrink-0",
                            "@"
                            {assignee}
                        }
                    }
                    if issue.attachment_count > 0.0 {
                        span { class: "flex items-center gap-0.5 text-[11px] text-fg-faint shrink-0",
                            Icon { icon: PAPERCLIP, size: 10.0 }
                            "{issue.attachment_count}"
                        }
                    }
                    if has_date {
                        span { class: "text-[11px] text-fg-faint ml-auto shrink-0",
                            {LocalTime::now().format_relative_time(issue.created_at.as_str())}
                        }
                    }
                }
            }
        }
    }
}
