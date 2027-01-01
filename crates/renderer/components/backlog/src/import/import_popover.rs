//! The menu with the saved import sources, and the way to a new one.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_error_reporting::refusal::SignInRefusedError;
use kangentic_i18n::t;
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    BacklogImportSourcesAddInput, BacklogImportSourcesUpdateInput, BoardConnectPrefill,
    ImportSource, SelectFolderOptions,
};
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::controls::kebab_menu::{KebabMenu, KebabMenuItem};
use kangentic_ui_common::outside::{Outside, use_outside};
use kangentic_ui_common::overlays::overlay_popover::OverlayPopover;
use kangentic_ui_common::overlays::popover_position::{PopoverOptions, use_popover_position};
use kangentic_ui_common::overlays::portal::Draw;
use kangentic_ui_common::page::{self, ElementRef, use_element_ref};
use kangentic_ui_common::pickers::toolbar_search_filter::ToolbarControlCollapse;
use kangentic_ui_hooks::ipc_error::{describe_ipc_error, ipc_error_class_name};
use kangentic_ui_hooks::reactive::use_memo_with;
use kangentic_ui_kit::icon::{CHEVRON_RIGHT, DOWNLOAD, ELLIPSIS, KEY_ROUND, PENCIL, PLUS, TRASH_2};
use kangentic_ui_kit::link::{Core, use_core};
use kangentic_ui_kit::{INERT, Icon};
use kangentic_ui_stores_board::screen::{use_effect_after_children, use_effect_on};
use wasm_bindgen::JsCast;

use crate::import::import_providers::{
    PROVIDERS, Provider, ProviderSetupDialogProps, SourcePickerProps, SourceTypeOption,
    get_provider_for_source, get_saved_source_label, get_source_icon, get_source_type_option,
};
use crate::import::import_source_form::{ImportSourceForm, SourceFormMode};
use crate::import::import_source_label::label_from_source_text;
use crate::import::import_submenu::{ImportSubmenuBack, ImportSubmenuHeader};
use crate::messages::{
    ImportCheckCli, ImportSourcesAdd, ImportSourcesList, ImportSourcesRemove, ImportSourcesUpdate,
    SelectFolder,
};
use crate::stores::{BacklogStores, use_backlog_stores};
use kangentic_ui_common::asking::{Host, Show, ask, go_on, use_life};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AddPhase {
    Provider,
    SourceType,
    Url,
    Edit,
}

const SOURCE_MENU_TEST_ID: &str = "import-source-menu";
const OPEN_SOURCE_MENU: &str = r#"[data-testid^="import-source-menu-btn-"][aria-expanded="true"]"#;

fn source_menu_is_open() -> bool {
    let found = page::document().map(|document| document.query_selector(OPEN_SOURCE_MENU));
    matches!(found, Some(Ok(Some(_))))
}

/// What the original keeps in refs.
#[derive(Default)]
struct Remembered {
    connect_after_sign_in: Cell<bool>,
    /// The link that waits for an answer about a sign-in that can only read.
    read_only_add_url: RefCell<Option<String>>,
    reconnecting_source: Cell<bool>,
    latest_pick: Cell<Option<&'static str>>,
}

/// The state of the menu. Clones are the same one.
#[derive(Clone)]
struct ImportMenu {
    open: Signal<bool>,
    sources: Signal<Vec<ImportSource>>,
    add_phase: Signal<Option<AddPhase>>,
    selected_provider: Signal<Option<&'static Provider>>,
    selected_source_type: Signal<Option<&'static SourceTypeOption>>,
    new_source_url: Signal<String>,
    task_label: Signal<String>,
    task_label_edited: Signal<bool>,
    source_name: Signal<String>,
    editing_source: Signal<Option<ImportSource>>,
    loading: Signal<bool>,
    error: Signal<Option<String>>,
    setup_provider_id: Signal<Option<&'static str>>,
    setup_error: Signal<Option<String>>,
    setup_prefill: Signal<Option<BoardConnectPrefill>>,
    setup_notice: Signal<Option<String>>,
    picker_generation: Signal<u32>,
    remembered: Rc<Remembered>,
    core: Core,
    outside: Rc<dyn Outside>,
    stores: BacklogStores,
    open_import_dialog: Draw<ImportSource, ()>,
}

fn use_import_menu(open_import_dialog: Draw<ImportSource, ()>) -> ImportMenu {
    ImportMenu {
        open: use_signal(|| false),
        sources: use_signal(Vec::new),
        add_phase: use_signal(|| None),
        selected_provider: use_signal(|| None),
        selected_source_type: use_signal(|| None),
        new_source_url: use_signal(String::new),
        task_label: use_signal(String::new),
        task_label_edited: use_signal(|| false),
        source_name: use_signal(String::new),
        editing_source: use_signal(|| None),
        loading: use_signal(|| false),
        error: use_signal(|| None),
        setup_provider_id: use_signal(|| None),
        setup_error: use_signal(|| None),
        setup_prefill: use_signal(|| None),
        setup_notice: use_signal(|| None),
        picker_generation: use_signal(|| 0),
        remembered: use_hook(Rc::default),
        core: use_core(),
        outside: use_outside(),
        stores: use_backlog_stores(),
        open_import_dialog,
    }
}

fn read_only_notice() -> String {
    t!("This sign-in can only read. Connect again to create merge requests.")
}

/// A name that was typed, without the spaces around it.
fn trimmed(text: &str) -> String {
    js::trim(text).to_owned()
}

impl ImportMenu {
    fn report(&self, operation: &'static str, error: &CaughtError) {
        self.outside
            .report_renderer_failure("backlog", operation, error);
    }

    fn setup_dialog_is_showing(&self) -> bool {
        let provider = *self.selected_provider.read();
        provider.is_some_and(|provider| {
            provider.auth.is_some() && *self.setup_provider_id.read() == Some(provider.id)
        })
    }

    fn clear_source_form(&self) {
        self.new_source_url.show(String::new());
        self.source_name.show(String::new());
        self.task_label.show(String::new());
        self.task_label_edited.show(false);
        self.error.show(None);
    }

    fn clear_setup_dialog(&self) {
        self.setup_provider_id.show(None);
        self.setup_error.show(None);
        self.setup_prefill.show(None);
        self.setup_notice.show(None);
        self.remembered.connect_after_sign_in.set(false);
        self.remembered.read_only_add_url.take();
        self.remembered.reconnecting_source.set(false);
    }

    fn return_to_provider_list(&self) {
        self.clear_setup_dialog();
        self.selected_provider.show(None);
        self.selected_source_type.show(None);
        self.remembered.latest_pick.set(None);
        self.error.show(None);
        self.add_phase.show(Some(AddPhase::Provider));
    }

    fn reset_add_flow(&self) {
        self.add_phase.show(None);
        self.selected_provider.show(None);
        self.selected_source_type.show(None);
        self.editing_source.show(None);
        self.clear_source_form();
        self.clear_setup_dialog();
        self.remembered.latest_pick.set(None);
    }

    fn back_from_url(&self) {
        self.clear_source_form();
        let provider = *self.selected_provider.peek();
        if provider.is_some_and(|provider| provider.source_types.len() == 1) {
            self.return_to_provider_list();
            return;
        }
        self.clear_setup_dialog();
        self.selected_source_type.show(None);
        self.add_phase.show(Some(AddPhase::SourceType));
    }

    /// Escape goes one step back.
    fn step_back(&self) {
        let phase = *self.add_phase.peek();
        match phase {
            Some(AddPhase::Url) => self.back_from_url(),
            Some(AddPhase::Edit | AddPhase::Provider) => self.reset_add_flow(),
            Some(AddPhase::SourceType) => self.return_to_provider_list(),
            None => self.open.show(false),
        }
    }

    fn open_source_form(&self, source_type: &'static SourceTypeOption, value: String) {
        let label = if source_type.named {
            String::new()
        } else {
            label_from_source_text(&value)
        };
        self.selected_source_type.show(Some(source_type));
        self.new_source_url.show(value);
        self.source_name.show(String::new());
        self.task_label.show(label);
        self.task_label_edited.show(false);
        self.error.show(None);
        self.add_phase.show(Some(AddPhase::Url));
    }

    fn advance_after_provider(&self, provider: &'static Provider) {
        match provider.source_types {
            [only] if only.folder_dialog_title.is_none() => {
                self.open_source_form(only, String::new())
            }
            _ => self.add_phase.show(Some(AddPhase::SourceType)),
        }
    }

    fn select_provider(&self, provider: &'static Provider) {
        if !provider.available {
            return;
        }
        self.clear_setup_dialog();
        self.remembered.latest_pick.set(Some(provider.id));
        self.selected_provider.show(Some(provider));
        self.error.show(None);
        let Some(auth) = provider.auth else {
            self.advance_after_provider(provider);
            return;
        };
        let menu = self.clone();
        drop(go_on(async move {
            let connected = match auth.status(&menu.core, None).await {
                Ok(status) => status.connected,
                Err(error) => {
                    menu.report("import-auth-status", &error);
                    false
                }
            };
            if menu.remembered.latest_pick.get() != Some(provider.id) {
                return;
            }
            if connected {
                menu.advance_after_provider(provider);
            } else {
                menu.setup_provider_id.show(Some(provider.id));
            }
        }));
    }

    /// `phase` and `provider` are those the dialog was drawn with. As in the original, Asana's dialog also saves
    /// after it was cancelled, and the menu then goes on with Asana although nothing is picked.
    fn setup_dialog_saved(&self, phase: Option<AddPhase>, provider: Option<&'static Provider>) {
        self.stores.after_sign_in_saved(&self.core, &self.outside);
        self.setup_provider_id.show(None);
        self.setup_error.show(None);
        self.setup_notice.show(None);
        if self.remembered.reconnecting_source.get() {
            self.reset_add_flow();
            return;
        }
        if self.remembered.connect_after_sign_in.take() {
            let pending_url = self.remembered.read_only_add_url.take();
            self.connect(pending_url, false);
            return;
        }
        if phase == Some(AddPhase::Url) {
            let generation = *self.picker_generation.peek();
            self.picker_generation.show(generation + 1);
            return;
        }
        if let Some(provider) = provider {
            self.advance_after_provider(provider);
        }
    }

    fn setup_dialog_closed(&self) {
        self.setup_provider_id.show(None);
        self.setup_error.show(None);
        self.setup_notice.show(None);
        if self.remembered.reconnecting_source.get() {
            self.reset_add_flow();
            return;
        }
        let read_only_add_url = self.remembered.read_only_add_url.take();
        if read_only_add_url.is_some() {
            self.remembered.connect_after_sign_in.set(false);
            self.connect(read_only_add_url, true);
            return;
        }
        if self.remembered.connect_after_sign_in.take() {
            return;
        }
        self.return_to_provider_list();
    }

    fn picker_auth_failed(&self, message: String) {
        let provider = *self.selected_provider.peek();
        let Some(provider) = provider else {
            return;
        };
        self.remembered.connect_after_sign_in.set(false);
        self.setup_error.show(Some(message));
        self.setup_prefill.show(None);
        self.setup_provider_id.show(Some(provider.id));
    }

    fn select_source_type(&self, source_type: &'static SourceTypeOption) {
        let Some(dialog_title) = source_type.folder_dialog_title else {
            self.open_source_form(source_type, String::new());
            return;
        };
        if *self.loading.peek() {
            return;
        }
        self.error.show(None);
        let menu = self.clone();
        drop(go_on(async move {
            let options = SelectFolderOptions {
                title: Some(dialog_title.show()),
                ..SelectFolderOptions::default()
            };
            let options = Some(options);
            match ask(&menu.core, SelectFolder { options }).await {
                Ok(folder) => {
                    if let Some(folder) = folder.filter(|folder| !folder.is_empty()) {
                        menu.open_source_form(source_type, folder);
                    }
                }
                Err(error) => menu.report("import-select-folder", &error),
            }
        }));
    }

    fn change_source_value(&self, value: String) {
        let source_type = *self.selected_source_type.peek();
        let is_named = source_type.is_some_and(|source_type| source_type.named);
        if !*self.task_label_edited.peek() && !is_named {
            self.task_label.show(label_from_source_text(&value));
        }
        self.new_source_url.show(value);
    }

    fn change_task_label(&self, value: String) {
        self.task_label.show(value);
        self.task_label_edited.show(true);
    }

    /// Saves the source, once the sign-in it needs is there, and opens its list.
    fn connect(&self, picked_url: Option<String>, read_only_accepted: bool) {
        let source_url = trimmed(&picked_url.unwrap_or_else(|| self.new_source_url.peek().clone()));
        let source_type = *self.selected_source_type.peek();
        let source_name = trimmed(&self.source_name.peek());
        let Some(source_type) =
            source_type.filter(|_| !source_url.is_empty() && !*self.loading.peek())
        else {
            return;
        };
        if source_type.named && source_name.is_empty() {
            return;
        }
        self.loading.show(true);
        self.error.show(None);
        let task_label = trimmed(&self.task_label.peek());
        let adding = Adding {
            provider: *self.selected_provider.peek(),
            source_type,
            source_url,
            read_only_accepted,
            task_label: Some(task_label)
                .filter(|task_label| source_type.picker.is_none() && !task_label.is_empty()),
            name: source_type.named.then_some(source_name),
        };
        let menu = self.clone();
        drop(go_on(async move {
            menu.add(adding).await;
            menu.loading.show(false);
        }));
    }

    async fn add(&self, adding: Adding) {
        let checked = adding
            .provider
            .and_then(|provider| Some((provider, provider.auth?)))
            .filter(|(_, auth)| auth.checks_pasted_link);
        let mut saved_sign_in = None;
        let added = async {
            if let Some((provider, auth)) = checked {
                let status = auth
                    .status(&self.core, Some(adding.source_url.clone()))
                    .await?;
                if status.is_ambiguous_site {
                    let message = t!("Paste a search link so the site is known.");
                    self.error.show(Some(message));
                    return Ok(None);
                }
                saved_sign_in.clone_from(&status.prefill);
                let needs_more_than_read = status.read_only && !adding.read_only_accepted;
                if !status.connected || needs_more_than_read {
                    self.remembered.connect_after_sign_in.set(true);
                    self.setup_error.show(None);
                    if status.connected {
                        let url = adding.source_url.clone();
                        self.remembered.read_only_add_url.replace(Some(url));
                        self.setup_notice.show(Some(read_only_notice()));
                    }
                    self.setup_prefill.show(status.prefill);
                    self.setup_provider_id.show(Some(provider.id));
                    return Ok(None);
                }
            }
            let source = adding.source_type.value;
            let check = ImportCheckCli {
                source,
                repository: None,
            };
            let cli = ask(&self.core, check).await?;
            if !cli.available || !cli.authenticated {
                let message = cli
                    .error
                    .unwrap_or_else(|| t!("CLI not available or not authenticated"));
                self.error.show(Some(message));
                return Ok(None);
            }
            let input = BacklogImportSourcesAddInput {
                source: source.into(),
                url: adding.source_url,
                task_label: adding.task_label,
                name: adding.name,
            };
            ask(&self.core, ImportSourcesAdd { input }).await.map(Some)
        };
        let added: Result<_, CaughtError> = added.await;
        match added {
            Ok(None) => {}
            Ok(Some(source)) => {
                self.change_sources(|sources| {
                    if !sources.iter().any(|known| known.id == source.id) {
                        sources.push(source.clone());
                    }
                });
                self.reset_add_flow();
                self.open.show(false);
                self.open_import_dialog.with(source);
            }
            Err(error) => {
                let reason = describe_ipc_error(&error, Some(&t!("Failed to add source")));
                self.error.show(Some(reason.clone()));
                let was_refused =
                    ipc_error_class_name(&error).as_deref() == Some(SignInRefusedError::NAME);
                if let Some((provider, _)) = checked.filter(|_| was_refused) {
                    self.remembered.connect_after_sign_in.set(true);
                    self.setup_error.show(Some(reason));
                    self.setup_prefill.show(saved_sign_in);
                    self.setup_provider_id.show(Some(provider.id));
                }
            }
        }
    }

    /// Changes the list as it is now, unless the menu is gone.
    fn change_sources(&self, change: impl FnOnce(&mut Vec<ImportSource>)) {
        if let Ok(mut sources) = self.sources.try_write_unchecked() {
            change(&mut sources);
        }
    }

    fn reconnect_source(&self, source: &ImportSource) {
        let provider = get_provider_for_source(&source.source);
        let auth = provider.and_then(|provider| provider.auth);
        let Some((provider, auth)) = provider.zip(auth).filter(|(_, auth)| auth.reconnect) else {
            return;
        };
        let menu = self.clone();
        let url = source.url.clone();
        drop(go_on(async move {
            let status = match auth.status(&menu.core, Some(url)).await {
                Ok(status) => status,
                Err(error) => {
                    menu.report("import-reconnect-status", &error);
                    Default::default()
                }
            };
            menu.reset_add_flow();
            menu.selected_provider.show(Some(provider));
            menu.remembered.latest_pick.set(Some(provider.id));
            menu.remembered.reconnecting_source.set(true);
            menu.setup_notice
                .show(status.read_only.then(read_only_notice));
            menu.setup_prefill.show(status.prefill);
            menu.setup_provider_id.show(Some(provider.id));
        }));
    }

    fn remove_source(&self, id: String) {
        let menu = self.clone();
        drop(go_on(async move {
            match ask(&menu.core, ImportSourcesRemove { id: id.clone() }).await {
                Ok(()) => menu.change_sources(|sources| sources.retain(|source| source.id != id)),
                Err(error) => menu.report("import-remove-source", &error),
            }
        }));
    }

    fn edit_source(&self, source: &ImportSource) {
        let provider = get_provider_for_source(&source.source);
        let source_type = get_source_type_option(&source.source);
        if provider.is_none() || source_type.is_none() {
            return;
        }
        self.selected_provider.show(provider);
        self.selected_source_type.show(source_type);
        self.editing_source.show(Some(source.clone()));
        self.new_source_url.show(source.url.clone());
        self.source_name.show(source.label.clone());
        self.task_label
            .show(source.task_label.clone().unwrap_or_default());
        self.task_label_edited.show(true);
        self.error.show(None);
        self.add_phase.show(Some(AddPhase::Edit));
    }

    fn save_edit(&self) {
        let editing = self.editing_source.peek().clone();
        let Some(editing) = editing.filter(|_| !*self.loading.peek()) else {
            return;
        };
        self.error.show(None);
        let source_type = *self.selected_source_type.peek();
        let is_named = source_type.is_some_and(|source_type| source_type.named);
        let name = trimmed(&self.source_name.peek());
        if is_named && name.is_empty() {
            return;
        }
        self.loading.show(true);
        let input = BacklogImportSourcesUpdateInput {
            id: editing.id,
            task_label: trimmed(&self.task_label.peek()),
            name: is_named.then_some(name),
        };
        let menu = self.clone();
        drop(go_on(async move {
            match ask(&menu.core, ImportSourcesUpdate { input }).await {
                Ok(updated) => {
                    menu.change_sources(|sources| {
                        for source in sources.iter_mut().filter(|source| source.id == updated.id) {
                            *source = updated.clone();
                        }
                    });
                    menu.reset_add_flow();
                }
                Err(error) => {
                    menu.report("import-update-source", &error);
                    let message = describe_ipc_error(&error, Some(&t!("Couldn't save the source")));
                    menu.error.show(Some(message));
                }
            }
            menu.loading.show(false);
        }));
    }

    fn open_source(&self, source: ImportSource) {
        self.open.show(false);
        self.open_import_dialog.with(source);
    }
}

/// What a source is added with, as it was when somebody asked for it.
struct Adding {
    provider: Option<&'static Provider>,
    source_type: &'static SourceTypeOption,
    source_url: String,
    read_only_accepted: bool,
    task_label: Option<String>,
    name: Option<String>,
}

/// Closes the menu for a press outside of it, and goes a step back for Escape.
fn use_ways_out(menu: &ImportMenu, button: &ElementRef, popover: &ElementRef) {
    let is_open = *menu.open.read();
    let (button, popover, pressed) = (button.clone(), popover.clone(), menu.clone());
    page::use_document_capture(is_open, "mousedown", move |event| {
        if pressed.setup_dialog_is_showing() {
            return;
        }
        let target = page::target_node(&event);
        // The menu of a source is at the end of the page.
        let in_source_menu = target
            .as_ref()
            .and_then(|target| target.dyn_ref::<web_sys::Element>())
            .is_some_and(|target| {
                let menu = format!(r#"[data-testid="{SOURCE_MENU_TEST_ID}"]"#);
                matches!(target.closest(&menu), Ok(Some(_)))
            });
        if in_source_menu {
            return;
        }
        let is_outside =
            |element: &ElementRef| element.get().is_some() && !element.contains(target.as_ref());
        if is_outside(&popover) && is_outside(&button) {
            pressed.open.show(false);
            pressed.reset_add_flow();
        }
    });
    let menu = menu.clone();
    page::use_document_capture(is_open, "keydown", move |event| {
        if menu.setup_dialog_is_showing()
            || !page::is_key(&event, "Escape")
            || source_menu_is_open()
        {
            return;
        }
        event.stop_propagation();
        menu.step_back();
    });
}

/// The button that opens the menu, and the menu.
#[component]
pub fn ImportPopover(
    /// Opens the list of what a source has. It can be called after the button is gone.
    #[props(into)]
    open_import_dialog: Draw<ImportSource, ()>,
    collapse: Option<ToolbarControlCollapse>,
    /// The button shows no label, so its tooltip does.
    #[props(default)]
    label_hidden: bool,
) -> Element {
    let menu = use_import_menu(open_import_dialog);
    // A dialog that was cancelled can still save.
    let life = use_life();
    use_context_provider(|| Host(life));
    let import_tasks_label = t!("Import Tasks");
    let is_open = *menu.open.read();
    let button = use_element_ref();
    let popover = use_element_ref();
    let url_input = use_element_ref();
    use_popover_position(&button, &popover, is_open, PopoverOptions::FIXED);
    use_effect_on(is_open, {
        let menu = menu.clone();
        move |&is_open| {
            if !is_open {
                return;
            }
            drop(go_on(async move {
                // The original hides a list that could not be read.
                if let Ok(sources) = ask(&menu.core, ImportSourcesList {}).await {
                    menu.sources.show(sources);
                }
            }));
        }
    });
    let phase = *menu.add_phase.read();
    let source_type = *menu.selected_source_type.read();
    use_effect_after_children((phase, source_type), {
        let url_input = url_input.clone();
        move |&(phase, source_type)| {
            let is_named = source_type.is_some_and(|source_type| source_type.named);
            if let Some(input) = url_input
                .get()
                .filter(|_| phase == Some(AddPhase::Url) && !is_named)
            {
                page::focus(&input);
            }
        }
    });
    use_ways_out(&menu, &button, &popover);
    let setup_dialog_is_showing = menu.setup_dialog_is_showing();
    let (saved, closed) = (menu.clone(), menu.clone());
    // One for each dialog, because a dialog that is gone still calls its own.
    let drawn_with = (phase, *menu.selected_provider.read());
    let onsaved = use_memo_with(drawn_with, move |&(phase, provider)| {
        Callback::new(move |()| saved.setup_dialog_saved(phase, provider))
    });
    let onclose = use_callback(move |()| closed.setup_dialog_closed());
    let setup_dialog = (*menu.selected_provider.read())
        .and_then(|provider| provider.auth)
        .filter(|_| setup_dialog_is_showing)
        .map(|auth| {
            auth.kind.draw_setup_dialog(ProviderSetupDialogProps {
                onclose,
                onsaved,
                initial_error: menu.setup_error.read().clone(),
                prefill: menu.setup_prefill.read().clone(),
                notice: menu.setup_notice.read().clone(),
            })
        });
    let button_padding = collapse.map_or("px-3", |collapse| collapse.button);
    let dimmed = if setup_dialog_is_showing {
        "opacity-40"
    } else {
        ""
    };
    let toggle = {
        let menu = menu.clone();
        move |_| {
            let is_open = *menu.open.peek();
            if is_open {
                menu.reset_add_flow();
            }
            menu.open.show(!is_open);
        }
    };
    rsx! {
        div { class: "relative shrink-0",
            Tooltip {
                label: if label_hidden { import_tasks_label.clone() } else { String::new() },
                enabled: !is_open,
                draw: move |tip: Vec<Attribute>| {
                    let button = button.clone();
                    rsx! {
                        button {
                            onmounted: move |event| button.keep(&event),
                            r#type: "button",
                            onclick: toggle.clone(),
                            "aria-label": import_tasks_label.clone(),
                            class: "flex items-center gap-1.5 py-1.5 text-sm text-fg-muted hover:text-fg border border-edge/50 hover:bg-surface-hover/40 rounded transition-colors {button_padding}",
                            "data-testid": "import-sources-btn",
                            ..tip,
                            Icon { icon: DOWNLOAD, size: 14.0, class: "shrink-0" }
                            span { class: collapse.map(|collapse| collapse.label), {import_tasks_label.clone()} }
                        }
                    }
                },
            }
            OverlayPopover {
                open: is_open,
                popover,
                portal: true,
                "inert": setup_dialog_is_showing.then_some(INERT),
                class: "fixed z-[2147483646] w-80 bg-surface border border-edge rounded-lg shadow-xl transition-opacity {dimmed}",
                "data-testid": "import-popover",
                div { class: "px-3 py-2 border-b border-edge",
                    span { class: "text-xs font-medium text-fg-muted uppercase tracking-wider", {t!("Import Sources")} }
                }
                {draw_phase(&menu, phase, url_input)}
            }
            {setup_dialog}
        }
    }
}

fn draw_phase(menu: &ImportMenu, phase: Option<AddPhase>, url_input: ElementRef) -> Element {
    let provider = *menu.selected_provider.read();
    let source_type = *menu.selected_source_type.read();
    match (phase, provider, source_type) {
        (None, ..) => draw_saved_sources(menu),
        (Some(AddPhase::Provider), ..) => draw_providers(menu),
        (Some(AddPhase::SourceType), Some(provider), _) => draw_source_types(menu, provider),
        (Some(AddPhase::Url), Some(provider), Some(source_type)) => {
            draw_new_source(menu, provider, source_type, url_input)
        }
        (Some(AddPhase::Edit), Some(provider), Some(source_type)) => {
            draw_edited_source(menu, provider, source_type)
        }
        _ => VNode::empty(),
    }
}

fn draw_saved_sources(menu: &ImportMenu) -> Element {
    let sources = menu.sources.read().clone();
    let add_phase = menu.add_phase;
    rsx! {
        div { class: "max-h-48 overflow-y-auto",
            if sources.is_empty() {
                div { class: "px-3 py-4 text-center text-sm text-fg-faint",
                    {t!("No sources configured. Add one to start.")}
                }
            }
            for source in sources {
                Fragment { key: "{source.id}", {draw_saved_source(menu, source)} }
            }
        }
        div { class: "border-t border-edge",
            button {
                r#type: "button",
                onclick: move |_| add_phase.show(Some(AddPhase::Provider)),
                class: "flex items-center gap-1.5 w-full px-3 py-2 text-sm text-fg-muted hover:text-fg hover:bg-surface-hover/40 transition-colors",
                "data-testid": "add-import-source-btn",
                Icon { icon: PLUS, size: 14.0 }
                {t!("Add Source")}
            }
        }
    }
}

fn draw_saved_source(menu: &ImportMenu, source: ImportSource) -> Element {
    let is_folder = get_source_type_option(&source.source)
        .is_some_and(|option| option.folder_dialog_title.is_some());
    let tip = if is_folder {
        source.url.clone()
    } else {
        String::new()
    };
    let label = source.label.clone();
    let open = {
        let (menu, source) = (menu.clone(), source.clone());
        move |_| menu.open_source(source.clone())
    };
    let draw_items = {
        let (menu, source) = (menu.clone(), source.clone());
        move |close: Callback<()>| draw_source_actions(&menu, &source, close)
    };
    rsx! {
        div {
            class: "flex items-center gap-2.5 px-3 py-2 hover:bg-surface-hover/40 cursor-pointer select-none",
            onclick: open,
            "data-testid": "import-source-{source.id}",
            span { class: "w-5 flex justify-center text-fg-muted shrink-0", {get_source_icon(&source.source, None)} }
            div { class: "flex-1 min-w-0",
                Tooltip {
                    label: tip,
                    draw: move |tip: Vec<Attribute>| rsx! {
                        span { class: "text-sm text-fg truncate block", ..tip, {label.clone()} }
                    },
                }
                span { class: "text-[11px] text-fg-faint", {get_saved_source_label(&source)} }
            }
            // A press on an item bubbles here, although the menu is drawn at the end of the page.
            span { class: "flex", onclick: move |event| page::stop(&event),
                KebabMenu {
                    icon: rsx! {
                        Icon { icon: ELLIPSIS, size: 14.0 }
                    },
                    label: t!("Source actions"),
                    trigger_class: "p-1 rounded text-fg-faint hover:text-fg-tertiary hover:bg-surface-hover transition-colors",
                    trigger_test_id: "import-source-menu-btn-{source.id}",
                    menu_test_id: SOURCE_MENU_TEST_ID,
                    draw: draw_items,
                }
            }
        }
    }
}

fn draw_source_actions(menu: &ImportMenu, source: &ImportSource, close: Callback<()>) -> Element {
    let edit = {
        let (menu, source) = (menu.clone(), source.clone());
        move |_| {
            close.call(());
            menu.edit_source(&source);
        }
    };
    let remove = {
        let (menu, id) = (menu.clone(), source.id.clone());
        move |_| {
            close.call(());
            menu.remove_source(id.clone());
        }
    };
    let reconnect = {
        let (menu, source) = (menu.clone(), source.clone());
        move |_| {
            close.call(());
            menu.reconnect_source(&source);
        }
    };
    let reconnected = get_provider_for_source(&source.source)
        .filter(|provider| provider.auth.is_some_and(|auth| auth.reconnect))
        .map(|provider| provider.label.show());
    rsx! {
        KebabMenuItem {
            icon: rsx! {
                Icon { icon: PENCIL, size: 12.0 }
            },
            label: t!("Edit source"),
            onclick: edit,
            test_id: "edit-source-{source.id}",
        }
        if let Some(provider_name) = reconnected {
            KebabMenuItem {
                icon: rsx! {
                    Icon { icon: KEY_ROUND, size: 12.0 }
                },
                label: t!("Reconnect {providerName}", providerName = provider_name),
                onclick: reconnect,
                test_id: "reconnect-source-{source.id}",
            }
        }
        KebabMenuItem {
            icon: rsx! {
                Icon { icon: TRASH_2, size: 12.0 }
            },
            label: t!("Remove", context: "import source menu"),
            destructive: true,
            onclick: remove,
            test_id: "remove-source-{source.id}",
        }
    }
}

fn draw_providers(menu: &ImportMenu) -> Element {
    let back = menu.clone();
    rsx! {
        div {
            ImportSubmenuHeader { heading: t!("Add Source") }
            for provider in &PROVIDERS {
                Fragment { key: "{provider.id}", {draw_provider(menu, provider)} }
            }
            ImportSubmenuBack { onback: move |()| back.reset_add_flow() }
        }
    }
}

fn draw_provider(menu: &ImportMenu, provider: &'static Provider) -> Element {
    let menu = menu.clone();
    let look = if provider.available {
        "hover:bg-surface-hover/40 cursor-pointer"
    } else {
        "opacity-40 cursor-not-allowed"
    };
    rsx! {
        button {
            r#type: "button",
            disabled: !provider.available,
            onclick: move |_| menu.select_provider(provider),
            class: "flex items-center gap-2.5 w-full px-3 py-2.5 text-left transition-colors {look}",
            "data-testid": "import-provider-{provider.id}",
            span { class: "w-5 flex justify-center text-fg-muted shrink-0", {provider.icon.draw()} }
            div { class: "flex-1 min-w-0",
                span { class: "text-sm text-fg", {provider.label.show()} }
                if provider.coming_soon {
                    span { class: "text-[11px] text-fg-faint ml-2", {t!("Coming soon")} }
                }
            }
            if provider.available {
                Icon { icon: CHEVRON_RIGHT, size: 14.0, class: "text-fg-faint" }
            }
        }
    }
}

fn draw_source_types(menu: &ImportMenu, provider: &'static Provider) -> Element {
    let back = menu.clone();
    let error = menu.error.read().clone().filter(|error| !error.is_empty());
    rsx! {
        div {
            ImportSubmenuHeader { icon: provider.icon.draw(), heading: provider.label.show() }
            for source_type in provider.source_types {
                Fragment { key: "{source_type.value.as_str()}", {draw_source_type(menu, source_type)} }
            }
            if let Some(error) = error {
                p {
                    class: "px-3 py-2 border-t border-edge/50 text-xs text-danger break-words",
                    "data-testid": "import-source-error",
                    {error}
                }
            }
            ImportSubmenuBack { onback: move |()| back.return_to_provider_list() }
        }
    }
}

fn draw_source_type(menu: &ImportMenu, source_type: &'static SourceTypeOption) -> Element {
    let menu = menu.clone();
    let is_loading = *menu.loading.read();
    rsx! {
        button {
            r#type: "button",
            onclick: move |_| menu.select_source_type(source_type),
            disabled: is_loading,
            class: "flex items-center gap-2.5 w-full px-3 py-2.5 text-left hover:bg-surface-hover/40 transition-colors disabled:opacity-50",
            "data-testid": "import-source-type-{source_type.value.as_str()}",
            if let Some(icon) = source_type.icon {
                span { class: "w-5 flex justify-center text-fg-muted shrink-0", {icon.draw()} }
            }
            div { class: "flex-1 min-w-0",
                span { class: "text-sm text-fg", {source_type.label.show()} }
                span { class: "text-[11px] text-fg-faint block truncate", {source_type.description.show()} }
            }
        }
    }
}

fn draw_new_source(
    menu: &ImportMenu,
    provider: &'static Provider,
    source_type: &'static SourceTypeOption,
    url_input: ElementRef,
) -> Element {
    let source_name = menu.source_name;
    let (changed, labelled, submitted, back) =
        (menu.clone(), menu.clone(), menu.clone(), menu.clone());
    if let Some(picker) = source_type.picker {
        let (opened, failed) = (menu.clone(), menu.clone());
        let picker = picker.draw(SourcePickerProps {
            provider,
            existing_sources: menu.sources.read().clone(),
            onpick: EventHandler::new(move |url| submitted.connect(Some(url), false)),
            onopenexisting: EventHandler::new(move |source| opened.open_source(source)),
            onback: EventHandler::new(move |()| back.back_from_url()),
            onauthfailed: EventHandler::new(move |message| failed.picker_auth_failed(message)),
            busy: *menu.loading.read(),
            error: menu.error.read().clone(),
        });
        return rsx! {
            for generation in [*menu.picker_generation.read()] {
                Fragment { key: "{generation}", {picker.clone()} }
            }
        };
    }
    let onvaluechange = source_type
        .folder_dialog_title
        .is_none()
        .then(|| EventHandler::new(move |value| changed.change_source_value(value)));
    rsx! {
        ImportSourceForm {
            provider,
            source_type,
            mode: SourceFormMode::Add,
            value: menu.new_source_url.read().clone(),
            onvaluechange,
            source_name: source_name.read().clone(),
            onsourcenamechange: move |name| source_name.show(name),
            task_label: menu.task_label.read().clone(),
            ontasklabelchange: move |label| labelled.change_task_label(label),
            busy: *menu.loading.read(),
            error: menu.error.read().clone(),
            onsubmit: move |()| submitted.connect(None, false),
            onback: move |()| back.back_from_url(),
            value_input: url_input,
        }
    }
}

fn draw_edited_source(
    menu: &ImportMenu,
    provider: &'static Provider,
    source_type: &'static SourceTypeOption,
) -> Element {
    let Some(editing) = menu.editing_source.read().clone() else {
        return VNode::empty();
    };
    let source_name = menu.source_name;
    let (labelled, submitted, back) = (menu.clone(), menu.clone(), menu.clone());
    rsx! {
        ImportSourceForm {
            provider,
            source_type,
            mode: SourceFormMode::Edit,
            value: editing.url,
            source_name: source_name.read().clone(),
            onsourcenamechange: move |name| source_name.show(name),
            task_label: menu.task_label.read().clone(),
            ontasklabelchange: move |label| labelled.change_task_label(label),
            busy: *menu.loading.read(),
            error: menu.error.read().clone(),
            onsubmit: move |()| submitted.save_edit(),
            onback: move |()| back.reset_add_flow(),
        }
    }
}
