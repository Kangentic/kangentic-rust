//! The computers reached over SSH: `SshTab.tsx`.

use dioxus::prelude::*;
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_i18n::t;
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    Project, ProjectRemote, Secret, SelectFileOptions, SshClientStatus, SshConfigHost,
    SshDetectClientOptions, SshHostAddInput, SshHostConnectionState, SshHostKeyProbe,
    SshHostProgram, SshHostStatus, SshHostUpdateInput, SshSignIn,
};
use kangentic_ui_common::asking::{Show as _, ask, go_on};
use kangentic_ui_common::badges::pill::{Pill, PillSize};
use kangentic_ui_common::controls::segmented_control::{SegmentedControl, SegmentedControlOption};
use kangentic_ui_common::dialogs::base_dialog::BaseDialog;
use kangentic_ui_common::dialogs::confirm_dialog::{ConfirmDialog, ConfirmVariant};
use kangentic_ui_common::host_address_input::HostAddressInput;
use kangentic_ui_common::i18n::host_status_copy::describe_host_link_detail;
use kangentic_ui_common::overlays::tooltip::Tooltip;
use kangentic_ui_common::page;
use kangentic_ui_hooks::format::datetime::LocalTime;
use kangentic_ui_hooks::ipc_error::describe_ipc_error;
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_kit::icon::{
    CHECK, CIRCLE_EXCLAMATION_POINT, KEY_ROUND, LOADER_CIRCLE, PENCIL, PLUS, REFRESH_CW, SERVER,
    TRASH_2, X,
};
use kangentic_ui_kit::{Core, Icon, IconData, use_core};
use kangentic_ui_settings_panel::app::use_stats_accounts_app;
use kangentic_ui_settings_panel::setting_props;
use kangentic_ui_settings_panel::settings::settings_card::{
    CardStatusRow, CardStatusTone, CardTile, SettingsCard,
};
use kangentic_ui_settings_panel::settings::shared::{INPUT_CLASS, ReportedError};
use kangentic_ui_stores::ssh::SshHosts;
use kangentic_ui_stores::{Running, Shared};
use kangentic_ui_stores_board::screen::{Life, use_effect_after_children, use_effect_on};
use kangentic_ui_utils_text::projects::project_folder_toast::toast_project_folder_left;
use kangentic_window_api::messages::dialog::SelectFile;

use crate::app::use_settings_tabs_app;
use crate::fields::tile::{choice, glyph};
use crate::toast::{OpeningTabToasts, show_in_folder};
use crate::wait::Every;

/// How often a host's program is asked about.
const PROGRAM_REFRESH_MS: i32 = 15_000;
const FACT_CELL_CLASS: &str = "border-l border-edge pl-3";
const BUTTON_CLASS: &str = "inline-flex items-center gap-1.5 rounded-md border border-edge bg-surface-hover px-3 py-1.5 text-sm text-fg hover:bg-surface-hover/70 transition-colors disabled:opacity-50";
const DESTINATION_EXAMPLE: &str = "dev@build.example.com";
/// The words `ssh` says when a host has another key than before.
const CHANGED_KEY_WORDS: &str = "remote host identification has changed";

/// How to sign in to a host.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SignInMethod {
    /// The way it is done now, which only a host that is there has.
    Keep,
    Config,
    KeyFile,
    CreateKey,
}

#[derive(Clone, Copy, PartialEq)]
struct SignInDraft {
    method: Signal<SignInMethod>,
    key_file_path: Signal<String>,
    password: Signal<String>,
}

impl SignInDraft {
    fn start_over(self, method: SignInMethod) {
        self.method.show(method);
        self.key_file_path.show(String::new());
        self.password.show(String::new());
    }

    fn is_ready(self) -> bool {
        match (self.method)() {
            SignInMethod::Keep | SignInMethod::Config => true,
            SignInMethod::KeyFile => !js::trim(&self.key_file_path.read()).is_empty(),
            SignInMethod::CreateKey => !self.password.read().is_empty(),
        }
    }

    fn chosen(self) -> Option<SshSignIn> {
        match *self.method.peek() {
            SignInMethod::Keep => None,
            SignInMethod::Config => Some(SshSignIn::Config),
            SignInMethod::KeyFile => Some(SshSignIn::KeyFile {
                key_file_path: js::trim(&self.key_file_path.peek()).to_owned(),
            }),
            SignInMethod::CreateKey => Some(SshSignIn::CreateKey {
                password: Secret(self.password.peek().clone()),
            }),
        }
    }

    /// Asks for a key file, and whether it can be used. Nothing shows unless `is_wanted` when that is known.
    fn choose_key_file(
        self,
        core: Core,
        hosts: SshHosts,
        error: Signal<Option<String>>,
        is_wanted: impl Fn() -> bool + 'static,
    ) {
        drop(go_on(async move {
            let options = SelectFileOptions {
                title: Some(t!("Private key")),
                default_path: Some("~/.ssh".to_owned()),
                button_label: None,
            };
            let options = Some(options);
            let Ok(Some(chosen)) = ask(&core, SelectFile { options }).await else {
                return;
            };
            if chosen.is_empty() || !is_wanted() {
                return;
            }
            error.show(None);
            let checked = hosts.check_key_file(&chosen).await;
            if !is_wanted() {
                return;
            }
            match checked {
                Ok(()) => self.key_file_path.show(chosen),
                Err(failure) => {
                    self.key_file_path.show(String::new());
                    error.show(Some(describe_ipc_error(&failure, None)));
                }
            }
        }));
    }
}

fn use_sign_in_draft(method: SignInMethod) -> SignInDraft {
    SignInDraft {
        method: use_signal(|| method),
        key_file_path: use_signal(String::new),
        password: use_signal(String::new),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AddStep {
    Closed,
    Details,
    Trust,
    SignIn,
}

/// The form that adds a host.
#[derive(Clone, Copy, PartialEq)]
struct Adding {
    step: Signal<AddStep>,
    name: Signal<String>,
    destination: Signal<String>,
    probe: Signal<Option<SshHostKeyProbe>>,
    sign_in: SignInDraft,
    busy: Signal<bool>,
    error: Signal<Option<String>>,
    /// Another one each time the form closes, so that a late answer lands nowhere.
    session: Signal<u32>,
}

impl Adding {
    fn is_current(self, session: u32) -> bool {
        self.session
            .try_peek()
            .is_ok_and(|current| *current == session)
    }

    fn reset(self) {
        let session = *self.session.peek();
        self.session.show(session + 1);
        self.step.show(AddStep::Closed);
        self.name.show(String::new());
        self.destination.show(String::new());
        self.probe.show(None);
        self.sign_in.start_over(SignInMethod::Config);
        self.busy.show(false);
        self.error.show(None);
    }

    fn read_key(self, hosts: &SshHosts) {
        let session = *self.session.peek();
        self.busy.show(true);
        self.error.show(None);
        let learned = hosts.probe_host_key(js::trim(&self.destination.peek()));
        drop(go_on(async move {
            let learned = learned.await;
            if !self.is_current(session) {
                return;
            }
            match learned {
                Ok(probe) => {
                    self.probe.show(Some(probe));
                    self.step.show(AddStep::Trust);
                }
                Err(failure) => self.error.show(Some(describe_ipc_error(&failure, None))),
            }
            self.busy.show(false);
        }));
    }

    fn add(self, hosts: &SshHosts) {
        let Some(expected_fingerprint) = self
            .probe
            .peek()
            .as_ref()
            .map(|probe| probe.fingerprint.clone())
        else {
            return;
        };
        let session = *self.session.peek();
        self.busy.show(true);
        self.error.show(None);
        let added = hosts.add_host(&SshHostAddInput {
            name: js::trim(&self.name.peek()).to_owned(),
            destination: js::trim(&self.destination.peek()).to_owned(),
            sign_in: self.sign_in.chosen().unwrap_or(SshSignIn::Config),
            expected_fingerprint,
        });
        drop(go_on(async move {
            let added = added.await;
            if !self.is_current(session) {
                return;
            }
            match added {
                Ok(_) => self.reset(),
                Err(failure) => {
                    self.sign_in.password.show(String::new());
                    self.error.show(Some(describe_ipc_error(&failure, None)));
                    self.busy.show(false);
                }
            }
        }));
    }
}

/// The form in the row of a host. As in the original a late answer shows in whichever row has the form by then.
#[derive(Clone, Copy, PartialEq)]
struct Editing {
    target: Signal<Option<SshHostStatus>>,
    name: Signal<String>,
    destination: Signal<String>,
    sign_in: SignInDraft,
    probe: Signal<Option<SshHostKeyProbe>>,
    busy: Signal<bool>,
    error: Signal<Option<String>>,
}

impl Editing {
    fn open(self, status: SshHostStatus) {
        self.name.show(status.host.name.clone());
        self.destination.show(status.host.destination.clone());
        self.target.show(Some(status));
        self.sign_in.start_over(SignInMethod::Keep);
        self.probe.show(None);
        self.busy.show(false);
        self.error.show(None);
    }

    fn close(self) {
        self.target.show(None);
        self.sign_in.password.show(String::new());
        self.probe.show(None);
        self.busy.show(false);
        self.error.show(None);
    }

    fn has_new_address(self) -> bool {
        let target = self.target.read();
        target
            .as_ref()
            .is_some_and(|target| js::trim(&self.destination.read()) != target.host.destination)
    }

    /// The key the app made is on the old address.
    fn needs_sign_in(self) -> bool {
        let target = self.target.read();
        let has_own_key = target
            .as_ref()
            .is_some_and(|target| target.host.key_created);
        self.has_new_address() && has_own_key && (self.sign_in.method)() == SignInMethod::Keep
    }

    fn can_save(self) -> bool {
        !(self.busy)()
            && !js::trim(&self.name.read()).is_empty()
            && !js::trim(&self.destination.read()).is_empty()
            && !self.needs_sign_in()
            && self.sign_in.is_ready()
    }

    /// Saves. For a new address the first call only shows its key.
    fn save(self, hosts: &SshHosts) {
        let Some(host) = self
            .target
            .peek()
            .as_ref()
            .map(|target| target.host.clone())
        else {
            return;
        };
        let destination = js::trim(&self.destination.peek()).to_owned();
        self.busy.show(true);
        self.error.show(None);
        let trusted = self
            .probe
            .peek()
            .as_ref()
            .map(|probe| probe.fingerprint.clone());
        if destination != host.destination && trusted.is_none() {
            let learned = hosts.probe_host_key(&destination);
            drop(go_on(async move {
                match learned.await {
                    Ok(probe) => self.probe.show(Some(probe)),
                    Err(failure) => self.fail(&failure),
                }
                self.busy.show(false);
            }));
            return;
        }
        let input = SshHostUpdateInput {
            name: js::trim(&self.name.peek()).to_owned(),
            destination,
            expected_fingerprint: trusted,
            sign_in: self.sign_in.chosen(),
        };
        let updated = hosts.update_host(&host.id, &input);
        drop(go_on(async move {
            match updated.await {
                Ok(_) => self.close(),
                Err(failure) => self.fail(&failure),
            }
            self.busy.show(false);
        }));
    }

    fn fail(self, failure: &CaughtError) {
        self.sign_in.password.show(String::new());
        self.error.show(Some(describe_ipc_error(failure, None)));
    }
}

#[derive(Debug, Clone, PartialEq)]
struct RowError {
    host_id: String,
    message: String,
}

/// What the buttons of the rows started.
#[derive(Clone, Copy, PartialEq)]
struct Rows {
    error: Signal<Option<RowError>>,
    removing: Signal<Option<SshHostStatus>>,
    /// With the projects the host had when its button was clicked.
    clearing: Signal<Option<(SshHostStatus, Vec<Shared<Project>>)>>,
    trusting: Signal<Option<(SshHostStatus, SshHostKeyProbe)>>,
    trust_busy: Signal<bool>,
}

impl Rows {
    fn fail(self, host_id: String, failure: &CaughtError) {
        let message = describe_ipc_error(failure, None);
        self.error.show(Some(RowError { host_id, message }));
    }

    /// `runRowAction`: the answer, or its failure on the row.
    async fn run<T: 'static>(
        self,
        host_id: String,
        action: Running<Result<T, CaughtError>>,
    ) -> Option<T> {
        self.error.show(None);
        match action.await {
            Ok(answer) => Some(answer),
            Err(failure) => {
                self.fail(host_id, &failure);
                None
            }
        }
    }

    fn read_new_key(self, hosts: &SshHosts, status: SshHostStatus) {
        self.error.show(None);
        let probed = hosts.probe_changed_key(&status.host.id);
        drop(go_on(async move {
            match probed.await {
                Ok(probe) => self.trusting.show(Some((status, probe))),
                Err(failure) => self.fail(status.host.id, &failure),
            }
        }));
    }

    fn trust_new_key(self, hosts: &SshHosts) {
        let Some((status, probe)) = self.trusting.peek().clone() else {
            return;
        };
        self.trust_busy.show(true);
        let trusted = hosts.trust_new_key(&status.host.id, &probe.fingerprint);
        drop(go_on(async move {
            self.run(status.host.id, trusted).await;
            self.trust_busy.show(false);
            self.trusting.show(None);
        }));
    }
}

fn use_hosts() -> SshHosts {
    use_settings_tabs_app().ssh.clone()
}

#[component]
pub fn SshTab() -> Element {
    let ssh = use_hosts();
    let hosts = use_store(ssh.store(), |state| state.hosts.clone());
    let hosts_loaded = use_store(ssh.store(), |state| state.hosts_loaded);
    let hosts_error = use_store(ssh.store(), |state| state.hosts_error.clone());
    let hosts_error = hosts_error.filter(|error| !error.is_empty());
    let client = use_store(ssh.store(), |state| state.client.clone());
    let adding = Adding {
        step: use_signal(|| AddStep::Closed),
        name: use_signal(String::new),
        destination: use_signal(String::new),
        probe: use_signal(|| None),
        sign_in: use_sign_in_draft(SignInMethod::Config),
        busy: use_signal(|| false),
        error: use_signal(|| None),
        session: use_signal(|| 0),
    };
    let editing = Editing {
        target: use_signal(|| None),
        name: use_signal(String::new),
        destination: use_signal(String::new),
        sign_in: use_sign_in_draft(SignInMethod::Keep),
        probe: use_signal(|| None),
        busy: use_signal(|| false),
        error: use_signal(|| None),
    };
    let rows = Rows {
        error: use_signal(|| None),
        removing: use_signal(|| None),
        clearing: use_signal(|| None),
        trusting: use_signal(|| None),
        trust_busy: use_signal(|| false),
    };
    let config_hosts = use_signal(Vec::<SshConfigHost>::new);
    // After the rows, which ask for their programs first.
    use_effect_after_children((), move |()| {
        drop(ssh.load_hosts());
        // Main keeps its first answer, and `ssh` may have been installed since.
        let options = SshDetectClientOptions {
            refresh: Some(true),
        };
        drop(ssh.load_client(Some(options)));
        let found = ssh.list_config_hosts();
        drop(go_on(async move {
            if let Ok(found) = found.await {
                config_hosts.show(found);
            }
        }));
    });
    let step = (adding.step)();
    let is_empty =
        hosts_loaded && hosts_error.is_none() && hosts.is_empty() && step == AddStep::Closed;
    let hosts_props = setting_props!("ssh.hosts");
    let client_props = setting_props!("ssh.client");
    rsx! {
        div { class: "space-y-4",
            SettingsCard {
                icon: glyph(SERVER),
                label: hosts_props.label,
                description: hosts_props.description,
                search_id: hosts_props.search_id,
                test_id: "ssh-hosts-card",
                CardTile { class: "flex flex-col gap-2.5", test_id: "ssh-hosts-tile",
                    if let Some(error) = hosts_error {
                        ReportedError { error, test_id: "ssh-hosts-load-error" }
                    }
                    if is_empty {
                        p {
                            class: "text-sm text-fg-faint",
                            "data-testid": "ssh-no-hosts",
                            {t!("No hosts yet.")}
                        }
                    }
                    if !hosts.is_empty() {
                        ul { class: "space-y-2",
                            for status in hosts.iter() {
                                HostRow {
                                    key: "{status.host.id}",
                                    status: status.clone(),
                                    editing,
                                    rows,
                                    config_hosts,
                                }
                            }
                        }
                    }
                    if step == AddStep::Closed {
                        div {
                            button {
                                r#type: "button",
                                class: "inline-flex items-center gap-1.5 rounded-md border border-edge bg-surface-hover px-3 py-1.5 text-sm text-fg hover:bg-surface-hover/70 transition-colors",
                                "data-testid": "ssh-add-host",
                                onclick: move |_| adding.step.show(AddStep::Details),
                                Icon { icon: PLUS, size: 16.0 }
                                {t!("Add host")}
                            }
                        }
                    } else {
                        AddPanel { adding, config_hosts }
                    }
                }
            }
            SettingsCard {
                icon: glyph(SERVER),
                label: client_props.label,
                description: client_props.description,
                search_id: client_props.search_id,
                test_id: "ssh-client-card",
                {client_row(client.as_deref())}
            }
            HostDialogs { rows }
        }
    }
}

fn client_row(client: Option<&SshClientStatus>) -> Element {
    let (label, value, tone) = match client {
        None => (
            t!("Checking"),
            t!("Looking for ssh…"),
            CardStatusTone::Neutral,
        ),
        Some(client) if client.found => {
            let version = client.version.clone().unwrap_or_default();
            (t!("ssh found"), version, CardStatusTone::Ready)
        }
        Some(client) => {
            let error = client.error.clone().unwrap_or_default();
            (t!("ssh not found"), error, CardStatusTone::Failure)
        }
    };
    rsx! {
        CardStatusRow { label, value, tone, test_id: "ssh-client-status" }
    }
}

/// The name, the color and the sign of a state.
fn connection_display(state: SshHostConnectionState) -> (String, &'static str, Element) {
    let turning = || {
        rsx! {
            Icon { icon: LOADER_CIRCLE, size: 12.0, class: "animate-spin" }
        }
    };
    let still = |icon: IconData| {
        rsx! {
            Icon { icon, size: 12.0 }
        }
    };
    match state {
        SshHostConnectionState::Connected => (t!("Connected"), "text-green-400", still(CHECK)),
        SshHostConnectionState::Connecting => (t!("Connecting…"), "text-fg-muted", turning()),
        SshHostConnectionState::Reconnecting => (t!("Reconnecting…"), "text-fg-muted", turning()),
        SshHostConnectionState::Unreachable => {
            let icon = still(CIRCLE_EXCLAMATION_POINT);
            (t!("Unreachable"), "text-danger", icon)
        }
        SshHostConnectionState::Stopped => (t!("Stopped"), "text-fg-faint", still(X)),
    }
}

#[component]
fn HostRow(
    status: SshHostStatus,
    editing: Editing,
    rows: Rows,
    config_hosts: Signal<Vec<SshConfigHost>>,
) -> Element {
    let host_id = status.host.id.clone();
    let is_edited = {
        let target = editing.target.read();
        target
            .as_ref()
            .is_some_and(|target| target.host.id == host_id)
    };
    let raw_detail = status.detail.as_deref();
    let raw_detail = raw_detail.filter(|_| status.state == SshHostConnectionState::Unreachable);
    let detail = describe_host_link_detail(raw_detail).filter(|detail| !detail.is_empty());
    let row_error = rows.error.read().clone();
    let row_error = row_error.filter(|error| error.host_id == host_id);
    let destination = status.host.destination.clone();
    rsx! {
        li {
            class: "rounded-md border border-edge bg-surface-hover/40 px-3 py-2.5 space-y-2.5",
            "data-testid": "ssh-host-row",
            div { class: "flex items-center justify-between gap-3",
                if !is_edited {
                    div { class: "min-w-0 flex items-center gap-2",
                        span {
                            class: "text-sm font-medium text-fg truncate",
                            "data-testid": "ssh-host-name",
                            {status.host.name.clone()}
                        }
                    }
                    HostActions { status: status.clone(), editing, rows }
                }
            }
            if is_edited {
                EditForm { editing, config_hosts }
            } else {
                div { class: "min-w-0 -mt-1.5",
                    Tooltip {
                        label: destination.clone(),
                        draw: move |tip: Vec<Attribute>| rsx! {
                            span { class: "inline-flex max-w-full min-w-0", ..tip,
                                Pill {
                                    size: PillSize::Sm,
                                    class: "max-w-full truncate bg-surface-hover/60 text-fg-faint font-mono",
                                    "data-testid": "ssh-host-destination",
                                    {destination.clone()}
                                }
                            }
                        },
                    }
                }
            }
            HostFacts { status, rows }
            if let Some(error) = detail {
                div {
                    ReportedError { error, test_id: "ssh-host-error" }
                }
            }
            if let Some(error) = row_error {
                ReportedError { error: error.message, test_id: "ssh-host-row-error" }
            }
        }
    }
}

/// A button of a row, which is only an icon.
#[component]
fn RowButton(
    label: String,
    icon: IconData,
    test_id: String,
    #[props(default)] is_danger: bool,
    onclick: EventHandler<()>,
) -> Element {
    rsx! {
        Tooltip {
            label: label.clone(),
            describe: false,
            draw: move |tip: Vec<Attribute>| rsx! {
                button {
                    r#type: "button",
                    class: if is_danger { "rounded p-1.5 text-fg-faint hover:text-danger hover:bg-danger/10 transition-colors" } else { "rounded p-1.5 text-fg-faint hover:text-fg hover:bg-surface-hover transition-colors" },
                    "aria-label": label.clone(),
                    "data-testid": test_id.clone(),
                    onclick: move |_| onclick.call(()),
                    ..tip,
                    Icon { icon: icon.clone(), size: 14.0 }
                }
            },
        }
    }
}

#[component]
fn HostActions(status: SshHostStatus, editing: Editing, rows: Rows) -> Element {
    let hosts = use_hosts();
    let detail = status.detail.as_deref();
    let detail = detail.filter(|_| status.state == SshHostConnectionState::Unreachable);
    let has_changed_key =
        detail.is_some_and(|detail| detail.to_ascii_lowercase().contains(CHANGED_KEY_WORDS));
    let is_connected = status.state == SshHostConnectionState::Connected;
    let trust = {
        let (hosts, status) = (hosts.clone(), status.clone());
        move |()| rows.read_new_key(&hosts, status.clone())
    };
    let reconnect = {
        let host_id = status.host.id.clone();
        move |()| {
            let reconnected = hosts.reconnect_host(&host_id);
            let host_id = host_id.clone();
            drop(go_on(async move {
                rows.run(host_id, reconnected).await;
            }));
        }
    };
    let edit = {
        let status = status.clone();
        move |()| {
            rows.error.show(None);
            editing.open(status.clone());
        }
    };
    let remove = move |()| rows.removing.show(Some(status.clone()));
    rsx! {
        div { class: "shrink-0 flex items-center gap-1",
            if has_changed_key {
                RowButton {
                    label: t!("Trust new key"),
                    icon: KEY_ROUND,
                    test_id: "ssh-host-trust-new-key",
                    onclick: trust,
                }
            }
            if !is_connected {
                RowButton {
                    label: t!("Reconnect"),
                    icon: REFRESH_CW,
                    test_id: "ssh-host-reconnect",
                    onclick: reconnect,
                }
            }
            RowButton {
                label: t!("Edit", context: "host row action"),
                icon: PENCIL,
                test_id: "ssh-host-edit",
                onclick: edit,
            }
            RowButton {
                label: t!("Remove"),
                icon: TRASH_2,
                test_id: "ssh-host-remove",
                is_danger: true,
                onclick: remove,
            }
        }
    }
}

/// `project.remote`: the host of a project and its folder there.
fn remote_of(project: &Project) -> Option<&ProjectRemote> {
    project.remote.as_ref()?.as_ref()
}

/// The last line of a row: the connection, the projects and the program.
#[component]
fn HostFacts(status: SshHostStatus, rows: Rows) -> Element {
    let app = use_stats_accounts_app();
    let time = LocalTime::at(app.window.now() as f64);
    let (label, tone, icon) = connection_display(status.state);
    let since = status.since.clone().filter(|since| !since.is_empty());
    let project_count = status.project_count;
    let is_connected = status.state == SshHostConnectionState::Connected;
    let host_id = status.host.id.clone();
    let clear = move |_| {
        let projects = app.projects.get();
        let of_host = projects.projects.iter().filter(|project| {
            remote_of(project).is_some_and(|remote| remote.host_id == status.host.id)
        });
        let of_host = of_host.cloned().collect();
        rows.clearing.show(Some((status.clone(), of_host)));
    };
    rsx! {
        div { class: "flex flex-wrap items-center gap-x-3 gap-y-1 border-t border-edge pt-2.5 text-xs text-fg-faint",
            span { class: "flex items-center gap-2",
                span {
                    class: "flex items-center gap-1 font-medium {tone}",
                    "data-testid": "ssh-host-connection",
                    {icon}
                    {label}
                }
                if let Some(since) = since {
                    Tooltip {
                        label: time.format_date_time(&*since),
                        draw: {
                            let since = time.format_short_date_time(&*since);
                            move |tip: Vec<Attribute>| rsx! {
                                span { "data-testid": "ssh-host-connection-since", ..tip,
                                    {t!("since {since}", since = &since)}
                                }
                            }
                        },
                    }
                }
            }
            span { class: FACT_CELL_CLASS, "data-testid": "ssh-host-project-count",
                {t!("{projectCount, plural, one {# project} other {# projects}}", projectCount = project_count.get())}
            }
            if is_connected {
                HostProgramLine { host_id }
            }
            if project_count.get() > 0.0 {
                button {
                    r#type: "button",
                    class: "ml-auto rounded-md border border-danger/60 px-2.5 py-0.5 text-xs text-danger hover:bg-danger/10 transition-colors",
                    "data-testid": "ssh-host-clear-data",
                    onclick: clear,
                    {t!("Clear data")}
                }
            }
        }
    }
}

/// What the program on a host says about itself. Nothing while the host cannot answer.
#[component]
fn HostProgramLine(host_id: String) -> Element {
    let hosts = use_hosts();
    let program = use_signal(|| None::<SshHostProgram>);
    use_effect_on(host_id, move |host_id| {
        let life = Life::default();
        let refresh = {
            let (hosts, host_id, life) = (hosts.clone(), host_id.clone(), life.clone());
            move || {
                let (answer, life) = (hosts.host_program(&host_id), life.clone());
                drop(go_on(async move {
                    let answer = answer.await.ok();
                    if !life.is_over() {
                        program.show(answer);
                    }
                }));
            }
        };
        refresh();
        (Every::new(PROGRAM_REFRESH_MS, refresh), life.end_on_drop())
    });
    let Some(program) = program() else {
        return VNode::empty();
    };
    let version = match (program.version, program.app_version) {
        (None, _) => t!("Program version unknown"),
        (Some(version), Some(app_version)) if version != app_version => t!(
            "Program {version} (this app is {appVersion})",
            version = &version,
            appVersion = &app_version
        ),
        (Some(version), _) => t!("Program {version}", version = &version),
    };
    rsx! {
        span {
            class: "flex basis-full flex-wrap items-center gap-x-3",
            "data-testid": "ssh-host-program",
            span { "data-testid": "ssh-host-program-version", {version} }
            span { class: FACT_CELL_CLASS, "data-testid": "ssh-host-program-sessions",
                {t!("{liveSessions, plural, one {# terminal running} other {# terminals running}}", liveSessions = program.live_sessions.get())}
            }
        }
    }
}

/// The words over a field.
#[component]
fn FieldLabel(text: String) -> Element {
    rsx! {
        span { class: "text-xs text-fg-muted", {text} }
    }
}

/// The name of a host, which has the keyboard when it shows.
#[component]
fn HostNameInput(
    value: Signal<String>,
    #[props(into)] test_id: String,
    placeholder: Option<String>,
    onkeydown: EventHandler<KeyboardEvent>,
) -> Element {
    rsx! {
        input {
            onmounted: move |event| {
                if let Some(input) = page::mounted(&event) {
                    page::focus(&input);
                }
            },
            r#type: "text",
            maxlength: "60",
            class: INPUT_CLASS,
            value: value(),
            placeholder,
            "data-testid": test_id,
            oninput: move |event| value.set(event.value()),
            onkeydown: move |event| onkeydown.call(event),
        }
    }
}

/// The kind of a key and its fingerprint.
#[component]
fn KeyFacts(probe: SshHostKeyProbe, #[props(into)] test_id: String) -> Element {
    rsx! {
        dl { class: "grid grid-cols-[auto_1fr] gap-x-4 gap-y-1.5 text-xs",
            dt { class: "text-fg-faint", {t!("Type")} }
            dd { class: "font-mono text-fg-secondary", {probe.key_type} }
            dt { class: "text-fg-faint", {t!("Fingerprint")} }
            dd {
                class: "font-mono text-fg select-text [overflow-wrap:anywhere]",
                "data-testid": test_id,
                {probe.fingerprint}
            }
        }
    }
}

/// `is_edit` is the form of a host that is there, which can also keep what it has.
#[component]
fn SignInChoice(draft: SignInDraft, is_edit: bool) -> Element {
    let of_form =
        |edit: &'static str, add: &'static str| Some(if is_edit { edit } else { add }.to_owned());
    let options = [
        SegmentedControlOption {
            test_id: of_form("ssh-edit-signin-keep", ""),
            ..choice(
                SignInMethod::Keep,
                t!("Keep"),
                Some(t!("Keep signing in the way the host does now")),
            )
        },
        SegmentedControlOption {
            test_id: of_form("ssh-edit-signin-config", "ssh-signin-config"),
            ..choice(
                SignInMethod::Config,
                t!("My SSH config"),
                Some(t!(
                    "Use your own ssh setup: its config, agent and keys, as a terminal does"
                )),
            )
        },
        SegmentedControlOption {
            test_id: of_form("ssh-edit-signin-key-file", "ssh-signin-key-file"),
            ..choice(
                SignInMethod::KeyFile,
                t!("Key file"),
                Some(t!(
                    "A private key file; Kangentic keeps a copy in its own folder"
                )),
            )
        },
        SegmentedControlOption {
            test_id: of_form("ssh-edit-signin-password", "ssh-signin-password"),
            ..choice(
                SignInMethod::CreateKey,
                t!("Password"),
                Some(t!(
                    "Use the password once to add a key Kangentic makes. It is never stored"
                )),
            )
        },
    ];
    let shown = options.into_iter().skip(usize::from(!is_edit));
    rsx! {
        SegmentedControl::<SignInMethod> {
            options: shown.collect::<Vec<_>>(),
            value: (draft.method)(),
            onchange: move |method| draft.method.show(method),
            quiet: true,
            aria_label: t!("How Kangentic signs in"),
            test_id: if is_edit { "ssh-edit-signin-method" } else { "ssh-signin-method" },
        }
    }
}

#[component]
fn SignInFields(
    /// `ssh-add` or `ssh-edit`.
    prefix: &'static str,
    draft: SignInDraft,
    onchoose: EventHandler<()>,
    onsubmit: EventHandler<()>,
) -> Element {
    let (mut key_file_path, mut password) = (draft.key_file_path, draft.password);
    match (draft.method)() {
        SignInMethod::Keep => VNode::empty(),
        SignInMethod::Config => rsx! {
            p { class: "text-xs text-fg-faint",
                {t!("Kangentic uses your SSH config, agent and keys, the way a terminal does.")}
            }
        },
        SignInMethod::KeyFile => rsx! {
            label { class: "block space-y-1",
                FieldLabel { text: t!("Path to the private key") }
                div { class: "flex gap-2",
                    input {
                        r#type: "text",
                        class: "{INPUT_CLASS} min-w-0 flex-1 font-mono",
                        value: key_file_path(),
                        spellcheck: "false",
                        "data-testid": "{prefix}-key-path",
                        oninput: move |event| key_file_path.set(event.value()),
                    }
                    button {
                        r#type: "button",
                        class: "shrink-0 rounded-md border border-edge bg-surface-hover px-3 py-1.5 text-sm text-fg hover:bg-surface-hover/70 transition-colors",
                        "data-testid": "{prefix}-key-choose",
                        onclick: move |_| onchoose.call(()),
                        {t!("Choose…")}
                    }
                }
                span { class: "block text-xs text-fg-faint",
                    {t!("A key with a passphrase must be in your SSH agent.")}
                }
            }
        },
        SignInMethod::CreateKey => rsx! {
            label { class: "block space-y-1",
                FieldLabel { text: t!("Password for the host") }
                input {
                    r#type: "password",
                    class: INPUT_CLASS,
                    value: password(),
                    autocomplete: "off",
                    "data-testid": "{prefix}-password",
                    oninput: move |event| password.set(event.value()),
                    onkeydown: move |event: KeyboardEvent| {
                        if event.key() == Key::Enter {
                            onsubmit.call(());
                        }
                    },
                }
                span { class: "block text-xs text-fg-faint",
                    {t!("Used once to add a key Kangentic makes for this host. It is never stored.")}
                }
            }
        },
    }
}

#[component]
fn EditForm(editing: Editing, config_hosts: Signal<Vec<SshConfigHost>>) -> Element {
    let core = use_core();
    let hosts = use_hosts();
    let save = use_callback({
        let hosts = hosts.clone();
        move |()| editing.save(&hosts)
    });
    let save_if_ready = use_callback(move |()| {
        if editing.can_save() {
            save.call(());
        }
    });
    let choose = move |()| {
        let draft = editing.sign_in;
        draft.choose_key_file(core.clone(), hosts.clone(), editing.error, || true);
    };
    let leave = use_callback(move |event: KeyboardEvent| {
        if event.key() == Key::Escape {
            page::stop(&event);
            editing.close();
        }
    });
    let (mut destination, mut probe) = (editing.destination, editing.probe);
    let busy = (editing.busy)();
    let error = (editing.error)().filter(|error| !error.is_empty());
    let shown_key = probe();
    let save_label = if shown_key.is_some() {
        t!("Trust this key and save")
    } else if editing.has_new_address() {
        t!("Continue")
    } else {
        t!("Save")
    };
    rsx! {
        div { class: "space-y-3", "data-testid": "ssh-edit-form",
            label { class: "block space-y-1",
                FieldLabel { text: t!("Name") }
                HostNameInput {
                    value: editing.name,
                    test_id: "ssh-edit-name",
                    onkeydown: move |event: KeyboardEvent| {
                        if event.key() == Key::Enter {
                            save_if_ready.call(());
                        }
                        leave.call(event);
                    },
                }
            }
            label { class: "block space-y-1",
                FieldLabel { text: t!("Address") }
                HostAddressInput {
                    value: destination(),
                    onchange: move |next| {
                        destination.set(next);
                        probe.set(None);
                    },
                    onenter: move |()| save_if_ready.call(()),
                    onkeydown: move |event| leave.call(event),
                    suggestions: config_hosts(),
                    test_id: "ssh-edit-destination",
                    read_only: busy,
                }
            }
            SignInChoice { draft: editing.sign_in, is_edit: true }
            SignInFields {
                prefix: "ssh-edit",
                draft: editing.sign_in,
                onchoose: choose,
                onsubmit: move |()| save_if_ready.call(()),
            }
            if editing.needs_sign_in() {
                p {
                    class: "text-xs text-fg-faint",
                    "data-testid": "ssh-edit-needs-signin",
                    {t!("The key Kangentic made was added to the old address, so choose how to sign in to the new one.")}
                }
            }
            if let Some(probe) = shown_key {
                div {
                    class: "rounded-md border border-edge bg-surface-hover/40 px-3 py-2.5 space-y-1.5",
                    "data-testid": "ssh-edit-trust",
                    p { class: "text-sm font-medium text-fg",
                        {t!("This is the key {0} presents.", 0 = &probe.hostname)}
                    }
                    KeyFacts { probe, test_id: "ssh-edit-fingerprint" }
                }
            }
            if let Some(error) = error {
                ReportedError { error, test_id: "ssh-edit-error" }
            }
            div { class: "flex gap-2",
                button {
                    r#type: "button",
                    class: BUTTON_CLASS,
                    disabled: !editing.can_save(),
                    "data-testid": "ssh-edit-save",
                    onclick: move |_| save.call(()),
                    if busy {
                        Icon { icon: LOADER_CIRCLE, size: 14.0, class: "animate-spin" }
                    }
                    {save_label}
                }
                button {
                    r#type: "button",
                    class: "rounded-md px-3 py-1.5 text-sm text-fg-muted hover:text-fg hover:bg-surface-hover transition-colors",
                    "data-testid": "ssh-edit-cancel",
                    onclick: move |_| editing.close(),
                    {t!("Cancel")}
                }
            }
        }
    }
}

#[component]
fn AddPanel(adding: Adding, config_hosts: Signal<Vec<SshConfigHost>>) -> Element {
    let core = use_core();
    let hosts = use_hosts();
    let mut destination = adding.destination;
    let step = (adding.step)();
    let busy = (adding.busy)();
    let is_named = !js::trim(&adding.name.read()).is_empty();
    let can_continue = is_named && !js::trim(&destination.read()).is_empty() && !busy;
    let can_add = !busy && adding.sign_in.is_ready();
    let error = (adding.error)().filter(|error| !error.is_empty());
    let shown_key = (adding.probe)().filter(|_| step == AddStep::Trust);
    let read_key = use_callback({
        let hosts = hosts.clone();
        move |()| adding.read_key(&hosts)
    });
    let add = use_callback({
        let hosts = hosts.clone();
        move |()| adding.add(&hosts)
    });
    let choose = move |()| {
        let session = *adding.session.peek();
        let is_wanted = move || adding.is_current(session);
        adding
            .sign_in
            .choose_key_file(core.clone(), hosts.clone(), adding.error, is_wanted);
    };
    rsx! {
        div {
            class: "space-y-3 rounded-md border border-edge bg-surface-hover/40 p-4",
            "data-testid": "ssh-add-panel",
            if step == AddStep::Details {
                label { class: "block space-y-1",
                    FieldLabel { text: t!("Name") }
                    HostNameInput {
                        value: adding.name,
                        test_id: "ssh-add-name",
                        placeholder: t!("Build server"),
                        onkeydown: |_| {},
                    }
                }
                label { class: "block space-y-1",
                    FieldLabel { text: t!("Address") }
                    HostAddressInput {
                        value: destination(),
                        onchange: move |next| destination.set(next),
                        onenter: move |()| {
                            if can_continue {
                                read_key.call(());
                            }
                        },
                        suggestions: config_hosts(),
                        placeholder: DESTINATION_EXAMPLE,
                        test_id: "ssh-add-destination",
                        read_only: busy,
                    }
                }
                p { class: "text-xs text-fg-faint",
                    {t!("A name from your SSH config works too, which is how a jump host or a port is set.")}
                }
            }
            if let Some(probe) = shown_key {
                div { class: "space-y-3", "data-testid": "ssh-add-trust",
                    p { class: "text-sm font-medium text-fg",
                        {t!("This is the key {0} presents.", 0 = &probe.hostname)}
                    }
                    div { class: "rounded-md border border-edge bg-surface-hover/40 px-3 py-2.5",
                        KeyFacts { probe, test_id: "ssh-add-fingerprint" }
                    }
                    p { class: "text-xs text-fg-faint",
                        {t!("Trust it only if it matches the host. Kangentic records it once, and refuses the host if its key ever changes.")}
                    }
                }
            }
            if step == AddStep::SignIn {
                div { class: "space-y-3", "data-testid": "ssh-add-signin",
                    SignInChoice { draft: adding.sign_in, is_edit: false }
                    SignInFields {
                        prefix: "ssh-add",
                        draft: adding.sign_in,
                        onchoose: choose,
                        onsubmit: move |()| {
                            if can_add {
                                add.call(());
                            }
                        },
                    }
                }
            }
            if let Some(error) = error {
                ReportedError { error, test_id: "ssh-add-error" }
            }
            div { class: "flex gap-2",
                if step == AddStep::Details {
                    button {
                        r#type: "button",
                        class: BUTTON_CLASS,
                        disabled: !can_continue,
                        "data-testid": "ssh-add-continue",
                        onclick: move |_| read_key.call(()),
                        if busy {
                            Icon { icon: LOADER_CIRCLE, size: 14.0, class: "animate-spin" }
                        }
                        {t!("Continue")}
                    }
                }
                if step == AddStep::Trust {
                    button {
                        r#type: "button",
                        class: "rounded-md border border-edge bg-surface-hover px-3 py-1.5 text-sm text-fg hover:bg-surface-hover/70 transition-colors",
                        "data-testid": "ssh-add-trust-accept",
                        onclick: move |_| {
                            adding.error.show(None);
                            adding.step.show(AddStep::SignIn);
                        },
                        {t!("Trust this key")}
                    }
                }
                if step == AddStep::SignIn {
                    button {
                        r#type: "button",
                        class: BUTTON_CLASS,
                        disabled: !can_add,
                        "data-testid": "ssh-add-submit",
                        onclick: move |_| add.call(()),
                        if busy {
                            Icon { icon: LOADER_CIRCLE, size: 14.0, class: "animate-spin" }
                        }
                        {t!("Add host")}
                    }
                }
                button {
                    r#type: "button",
                    class: "rounded-md border border-edge px-3 py-1.5 text-sm text-fg-secondary hover:bg-surface-hover transition-colors",
                    "data-testid": "ssh-add-cancel",
                    onclick: move |_| adding.reset(),
                    {t!("Cancel")}
                }
            }
        }
    }
}

/// The questions about a host.
#[component]
fn HostDialogs(rows: Rows) -> Element {
    let core = use_core();
    let app = use_stats_accounts_app();
    let hosts = use_hosts();
    let trusting = (rows.trusting)();
    let removing = (rows.removing)();
    let clearing = (rows.clearing)();
    let trust = {
        let hosts = hosts.clone();
        move |()| rows.trust_new_key(&hosts)
    };
    let remove = {
        let hosts = hosts.clone();
        move |_| {
            let Some(target) = rows.removing.peek().clone() else {
                return;
            };
            rows.removing.show(None);
            let removed = hosts.remove_host(&target.host.id);
            drop(go_on(async move {
                rows.run(target.host.id, removed).await;
            }));
        }
    };
    let clear = move |_| {
        let Some((target, _)) = rows.clearing.peek().clone() else {
            return;
        };
        rows.clearing.show(None);
        let cleared = hosts.clear_host_data(&target.host.id);
        let (toasts, show) = (OpeningTabToasts(app.toasts.clone()), show_in_folder(&core));
        drop(go_on(async move {
            for folder in rows.run(target.host.id, cleared).await.unwrap_or_default() {
                toast_project_folder_left(&folder, &toasts, show.clone());
            }
        }));
    };
    rsx! {
        if let Some((_, probe)) = trusting {
            NewHostKeyDialog {
                probe,
                busy: (rows.trust_busy)(),
                onconfirm: trust,
                onclose: move |()| rows.trusting.show(None),
            }
        }
        if let Some(target) = removing {
            ConfirmDialog {
                title: t!("Remove host"),
                message: remove_message(&target),
                confirm_label: t!("Remove"),
                icon: rsx! {
                    Icon { icon: SERVER, size: 20.0, class: "text-accent-fg" }
                },
                test_id: "ssh-remove-host-confirm",
                onconfirm: remove,
                oncancel: move |()| rows.removing.show(None),
            }
        }
        if let Some((_, projects)) = clearing {
            ConfirmDialog {
                title: t!("Clear data"),
                message: clear_message(&projects),
                confirm_label: t!("Clear data"),
                variant: ConfirmVariant::Danger,
                test_id: "ssh-clear-data-confirm",
                onconfirm: clear,
                oncancel: move |()| rows.clearing.show(None),
            }
        }
    }
}

fn remove_message(target: &SshHostStatus) -> String {
    let name = &target.host.name;
    if target.project_count.get() == 0.0 {
        t!(
            "Removing \"{removeName}\" forgets the connection, and nothing is deleted.",
            removeName = name
        )
    } else {
        t!(
            "Removing \"{removeName}\" hides its projects and suspends their agents until it is added again, and nothing is deleted.",
            removeName = name
        )
    }
}

fn clear_message(projects: &[Shared<Project>]) -> Element {
    rsx! {
        p {
            {
                t!(
                    "{clearCount, plural, one {Stop the running agents of this project and delete its boards, tasks and history for good? Its files on the host stay.} other {Stop the running agents of these # projects and delete their boards, tasks and history for good? Their files on the host stay.}}",
                    clearCount = projects.len()
                )
            }
        }
        ul {
            class: "mt-3 divide-y divide-edge rounded-md border border-edge text-sm",
            "data-testid": "ssh-clear-data-projects",
            for project in projects.iter() {
                li {
                    key: "{project.id}",
                    class: "flex items-center justify-between gap-3 px-3 py-1.5",
                    span { class: "min-w-0 truncate text-fg", {project.name.clone()} }
                    span { class: "min-w-0 truncate font-mono text-xs text-fg-faint",
                        {remote_of(project).map(|remote| remote.path.clone())}
                    }
                }
            }
        }
    }
}

#[component]
fn NewHostKeyDialog(
    probe: SshHostKeyProbe,
    busy: bool,
    onconfirm: EventHandler<()>,
    onclose: EventHandler<()>,
) -> Element {
    let previous = probe.previous_fingerprint.flatten();
    let previous = previous.filter(|previous| !previous.is_empty());
    rsx! {
        BaseDialog {
            onclose,
            title: rsx! {
                {t!("New host key")}
            },
            test_id: "ssh-trust-new-key",
            footer: rsx! {
                div { class: "flex justify-end gap-3",
                    button {
                        r#type: "button",
                        onclick: move |_| onclose.call(()),
                        class: "px-4 py-1.5 text-xs text-fg-muted hover:text-fg-secondary border border-edge-input hover:border-fg-faint rounded transition-colors",
                        "data-testid": "ssh-trust-new-key-cancel",
                        {t!("Cancel")}
                    }
                    button {
                        r#type: "button",
                        disabled: busy,
                        onclick: move |_| onconfirm.call(()),
                        class: "inline-flex items-center gap-1.5 px-4 py-1.5 text-xs rounded transition-colors bg-accent-emphasis hover:bg-accent text-accent-on disabled:opacity-50",
                        "data-testid": "ssh-trust-new-key-confirm",
                        if busy {
                            Icon { icon: LOADER_CIRCLE, size: 12.0, class: "animate-spin" }
                        }
                        {t!("Trust new key")}
                    }
                }
            },
            div { class: "space-y-3",
                p { class: "text-sm font-medium text-fg",
                    {t!("{hostname} now presents a different key.", hostname = &probe.hostname)}
                }
                div { class: "rounded-md border border-edge bg-surface-hover/40 px-3 py-2.5",
                    dl { class: "grid grid-cols-[auto_1fr] gap-x-4 gap-y-1.5 text-xs",
                        dt { class: "text-fg-faint", {t!("Type")} }
                        dd { class: "font-mono text-fg-secondary", {probe.key_type} }
                        if let Some(previous) = previous {
                            dt { class: "text-fg-faint", {t!("Before")} }
                            dd {
                                class: "font-mono text-fg-secondary select-text [overflow-wrap:anywhere]",
                                "data-testid": "ssh-trust-previous-fingerprint",
                                {previous}
                            }
                        }
                        dt { class: "text-fg-faint", {t!("Now")} }
                        dd {
                            class: "font-mono text-fg select-text [overflow-wrap:anywhere]",
                            "data-testid": "ssh-trust-new-fingerprint",
                            {probe.fingerprint}
                        }
                    }
                }
                p { class: "text-xs text-fg-faint",
                    {t!("Trust it only if you know the host was rebuilt or reinstalled. Kangentic records it once and connects.")}
                }
            }
        }
    }
}
