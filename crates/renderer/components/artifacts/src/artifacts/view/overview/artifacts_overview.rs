use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_content::artifacts::local_artifacts::{MAX_ARTIFACT_FILE_BYTES, never_copied};
use kangentic_shared_content::artifacts::platforms::parse_artifact_url;
use kangentic_shared_content::artifacts::task_artifacts::{ArtifactListItem, list_artifacts};
use kangentic_shared_content::artifacts::viewer_protocol::ARTIFACT_VIEWER_PARTITION;
use kangentic_shared_domain::js;
use kangentic_shared_types::{ArtifactImportFileInput, LocalArtifact, Task};
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::list_keys::unique_keys;
use kangentic_ui_common::marks::vendor_mark::ArtifactPlatformLogo;
use kangentic_ui_common::messages::OpenExternal;
use kangentic_ui_common::outside::use_outside;
use kangentic_ui_common::overlays::tooltip::TooltipRow;
use kangentic_ui_common::page::{self, WebEvent, use_element_ref};
use kangentic_ui_hooks::format::format_bytes::format_bytes;
use kangentic_ui_hooks::reactive::{use_memo_with, use_store};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{FILE_TEXT, FILE_UP, GLOBE, IMAGE, LOADER_CIRCLE, PLUS, WALLPAPER};
use kangentic_ui_stores::Shared;
use kangentic_ui_stores::local_artifacts::{
    ArtifactImportError, ArtifactLinkCopyState, artifact_link_copy_key, artifact_send_key,
    local_artifacts_key,
};
use kangentic_ui_stores::toasts::NewToast;
use kangentic_ui_stores::window::ToastVariant;
use kangentic_ui_stores_board::screen::{Life, use_effect_on};
use kangentic_ui_utils_board::input::keybindings::format_combo_segments;
use kangentic_ui_utils_text::links::link_open::{MODIFIED_CLICK_COMBO, PLAIN_CLICK_COMBO};
use wasm_bindgen::JsCast;
use web_sys::{ClipboardEvent, DataTransfer, DragEvent, File};

use super::artifact_card::{ArtifactCard, CardAccount, card_age};
use super::overview_canvas::OverviewCanvas;
use super::use_artifact_stills::{ArtifactStillRequest, use_artifact_stills};
use crate::app::{ArtifactsApp, use_artifacts_app, use_life};
use crate::artifacts::use_artifact_account_names::use_artifact_account_names;
use crate::artifacts::view::artifacts_view_model::pair_links_with_local_copies;
use crate::artifacts::view::designer_sign::DesignerDots;
use crate::artifacts::view::links::open_artifact_link::open_artifact_link;
use crate::artifacts::view::links::open_in_default_browser::open_in_default_browser;
use crate::artifacts::view::notes::file_to_base64::file_to_base64;
use crate::artifacts::view::notes::message_image::thrown;

/// Pasting is the browser's own event, so it is no shortcut anybody can change.
const PASTE_COMBO: &str = "Mod+V";

/// How much of a dropped file has reached the host of a remote project.
#[component]
fn ImportProgress(
    project_id: String,
    task_id: String,
    #[props(default)] class: &'static str,
) -> Element {
    let app = use_artifacts_app();
    let key = local_artifacts_key(&project_id, &task_id);
    let running = use_store(app.local_artifacts.store(), move |state| {
        let running = state.imports.get(&key)?;
        let total_bytes = running.total_bytes?;
        Some((
            running.file_name.clone(),
            running.sent_bytes,
            total_bytes,
            running.canceled,
        ))
    });
    let Some((file_name, sent, total_bytes, canceled)) = running else {
        return rsx! {};
    };
    let (sent_bytes, total) = (sent.get(), total_bytes.get());
    let fraction = if total > 0.0 {
        (sent_bytes / total).min(1.0)
    } else {
        0.0
    };
    let cancel = move |_| {
        let canceled = app.local_artifacts.cancel_import(&project_id, &task_id);
        let ids = app.ids.clone();
        drop(app.start(async move {
            if let Err(error) = canceled.await {
                ids.report_failure("local-artifacts", "cancel-import", &error);
            }
        }));
    };
    rsx! {
        div {
            class: "flex w-full min-w-0 flex-col gap-1.5 rounded-md border border-edge bg-surface-raised px-3 py-2.5 text-left {class}",
            "data-testid": "artifacts-view-import-progress",
            span { class: "flex min-w-0 items-center gap-2",
                Icon { icon: FILE_UP, size: 16.0, class: "flex-shrink-0 text-fg-muted" }
                span { class: "min-w-0 flex-1 truncate text-xs font-medium text-fg", {file_name} }
                button {
                    r#type: "button",
                    onclick: cancel,
                    disabled: canceled,
                    class: "rounded-md border border-edge px-2 py-0.5 text-xs text-fg-secondary transition-colors hover:bg-surface-hover disabled:opacity-50",
                    "data-testid": "artifacts-view-import-cancel",
                    {t!("Cancel")}
                }
            }
            div {
                class: "h-1 overflow-hidden rounded-full bg-surface-hover",
                role: "progressbar",
                "aria-label": t!("Sent to the host"),
                "aria-valuemin": "0",
                "aria-valuemax": total_bytes.to_string(),
                "aria-valuenow": sent.to_string(),
                div {
                    class: "h-full w-full origin-left bg-accent transition-transform motion-reduce:transition-none [.no-motion_&]:transition-none",
                    style: "transform:scaleX({fraction})",
                }
            }
            span { class: "text-[11px] text-fg-faint",
                {t!("{sent} of {total} sent to the host", sent = format_bytes(sent_bytes), total = format_bytes(total))}
            }
        }
    }
}

/// Brings files, links and new canvases into a task.
#[derive(Clone)]
struct Bringing {
    app: ArtifactsApp,
    project_id: String,
    task_id: String,
    /// The overview is there.
    life: Life,
    /// Something is on its way in.
    is_busy: Signal<bool>,
    onopen: EventHandler<String>,
}

impl Bringing {
    fn show_busy(&self, busy: bool) {
        let mut is_busy = self.is_busy;
        if !self.life.is_over() && *is_busy.peek() != busy {
            is_busy.set(busy);
        }
    }

    fn open(&self, artifact_id: &str) {
        if !self.life.is_over() {
            self.onopen.call(artifact_id.to_owned());
        }
    }

    fn open_link(&self, url: &str) {
        open_artifact_link(&self.app, &self.project_id, &self.task_id, url);
    }

    /// Waits for one artifact. It gives `false` when the person stopped it.
    async fn bring_in(
        &self,
        work: impl Future<Output = Result<LocalArtifact, ArtifactImportError>>,
        failure_title: String,
        opens: bool,
    ) -> bool {
        self.show_busy(true);
        let brought = work.await;
        let goes_on = match brought {
            Ok(artifact) => {
                if opens {
                    self.open(&artifact.id);
                }
                true
            }
            Err(ArtifactImportError::Canceled) => false,
            Err(ArtifactImportError::Failed(error)) => {
                self.app
                    .toast_failure(ToastVariant::Error, failure_title, &error);
                true
            }
        };
        self.show_busy(false);
        goes_on
    }

    async fn bring_in_file(&self, file: File, source_path: String, opens: bool) -> bool {
        let file_name = file.name();
        let import = |input| {
            let artifacts = &self.app.local_artifacts;
            artifacts.import_file(&self.project_id, &self.task_id, input)
        };
        let failure_title = t!("Couldn't bring it in");
        if !source_path.is_empty() {
            let input = ArtifactImportFileInput::SourcePath {
                file_name,
                source_path,
                import_id: None,
            };
            return self.bring_in(import(input), failure_title, opens).await;
        }
        let most = MAX_ARTIFACT_FILE_BYTES as f64;
        if file.size() > most {
            let message = t!(
                "A file not saved on this computer can be at most {limit}. Save it, then drop it from its folder.",
                limit = format_bytes(most)
            );
            self.app
                .toasts
                .add_toast(NewToast::timed(ToastVariant::Error, failure_title, message));
            return true;
        }
        let read_and_import = async {
            let data_base64 = file_to_base64(&file)
                .await
                .map_err(|error| ArtifactImportError::Failed(thrown(&error)))?;
            import(ArtifactImportFileInput::DataBase64 {
                file_name,
                data_base64,
            })
            .await
        };
        self.bring_in(read_and_import, failure_title, opens).await
    }

    /// One after the other. Only a file that comes alone opens, and stopping one stops the rest.
    fn bring_in_files(&self, files: Vec<File>) {
        let this = self.clone();
        // All of them now: once the drop is over, WebKit has nobody who knows where a file is.
        let files: Vec<_> = files
            .into_iter()
            .map(|file| (self.app.elsewhere.path_for_file(&file), file))
            .collect();
        drop(self.app.start(async move {
            let opens = files.len() == 1;
            for (source_path, file) in files {
                if !this.bring_in_file(file, source_path.await, opens).await {
                    return;
                }
            }
        }));
    }

    fn new_canvas(&self) {
        let this = self.clone();
        drop(self.app.start(async move {
            let made = this
                .app
                .local_artifacts
                .new_canvas(&this.project_id, &this.task_id);
            let made = async { made.await.map_err(ArtifactImportError::Failed) };
            this.bring_in(made, t!("Couldn't make a canvas"), true)
                .await;
        }));
    }

    /// A click on a link's card.
    fn open_link_card(&self, url: &str, copy_id: Option<&str>, with_modifier: bool) {
        if with_modifier {
            drop(self.app.ask(OpenExternal {
                url: url.to_owned(),
            }));
        } else if let Some(copy_id) = copy_id {
            self.open(copy_id);
        } else {
            self.open_link(url);
        }
    }

    fn drop_in(&self, transfer: Option<&DataTransfer>) {
        let files = files_in(transfer);
        if !files.is_empty() {
            self.bring_in_files(files);
            return;
        }
        let text = |kind: &str| {
            let text = transfer.and_then(|transfer| transfer.get_data(kind).ok());
            text.filter(|text| !text.is_empty())
        };
        let dropped = text("text/uri-list")
            .or_else(|| text("text/plain"))
            .unwrap_or_default();
        if let Some(link) = js::trim(&dropped)
            .split(js::is_space)
            .next()
            .filter(|link| !link.is_empty())
        {
            self.open_link(link);
        }
    }
}

fn files_in(transfer: Option<&DataTransfer>) -> Vec<File> {
    let Some(files) = transfer.and_then(DataTransfer::files) else {
        return Vec::new();
    };
    (0..files.length())
        .filter_map(|place| files.get(place))
        .collect()
}

fn has_modifier(event: &MouseEvent) -> bool {
    let held = event.modifiers();
    held.ctrl() || held.meta()
}

/// Every artifact of a task: its links, its local ones, and the ways to bring one in.
#[component]
pub fn ArtifactsOverview(
    task: Task,
    project_id: String,
    /// The view is the one in front.
    showing: bool,
    owns_keys: bool,
    /// `None` until the list came.
    artifacts: Option<Vec<LocalArtifact>>,
    failed: bool,
    onopen: EventHandler<String>,
    /// Whether the Designer works. `None` while the view is hidden, where no sign is drawn.
    designer_sign: Option<bool>,
) -> Element {
    let app = use_artifacts_app();
    let is_mac = use_outside().is_mac();
    let root = use_element_ref();
    let account_names = use_artifact_account_names(&task.artifacts);
    let is_listed = artifacts.is_some();
    let local = artifacts.clone().unwrap_or_default();
    let name_of = account_names
        .as_ref()
        .map(|names| |account_id: &str| names.get(account_id));
    let links: Vec<ArtifactListItem> = list_artifacts(
        &task.artifacts,
        name_of
            .as_ref()
            .map(|name_of| name_of as &dyn Fn(&str) -> Option<String>),
    );
    let mut drag_over = use_signal(|| false);
    let is_busy = use_signal(|| false);
    let mut link = use_signal(String::new);
    let life = use_life();
    let link_copies = use_store(app.local_artifacts.store(), |state| {
        state.link_copies.clone()
    });
    let retaking = use_store(app.local_artifacts.store(), |state| state.retaking.clone());
    let bringing = Bringing {
        app: app.clone(),
        project_id: project_id.clone(),
        task_id: task.id.clone(),
        life,
        is_busy,
        onopen,
    };
    let expected = use_hook(|| Rc::new(RefCell::new(None)));
    use_effect_on(showing, {
        let app = app.clone();
        move |showing| {
            let next = showing.then(|| app.elsewhere.expect_guest_page(ARTIFACT_VIEWER_PARTITION));
            drop(expected.replace(next));
        }
    });
    let retaken_this_open = use_hook(|| Rc::new(Cell::new(false)));
    use_effect_on(
        (
            showing,
            artifacts.clone(),
            project_id.clone(),
            task.id.clone(),
        ),
        {
            let app = app.clone();
            move |(showing, artifacts, project_id, task_id)| {
                if !showing {
                    retaken_this_open.set(false);
                    return;
                }
                let Some(artifacts) = artifacts else {
                    return;
                };
                if retaken_this_open.replace(true) {
                    return;
                }
                let is_stale = |artifact: &&LocalArtifact| {
                    let original = artifact.original.as_ref();
                    let is_live = original.is_some_and(|original| {
                        original.url.as_ref().is_some_and(|url| !url.is_empty())
                            && original.captured != Some(true)
                    });
                    is_live && artifact.versions.is_empty() && !never_copied(artifact)
                };
                let stale: Vec<String> = artifacts
                    .iter()
                    .filter(is_stale)
                    .map(|artifact| artifact.id.clone())
                    .collect();
                let (project_id, task_id, this) =
                    (project_id.clone(), task_id.clone(), app.clone());
                drop(app.start(async move {
                    for artifact_id in stale {
                        this.local_artifacts
                            .retake_original(&project_id, &task_id, &artifact_id)
                            .await;
                    }
                }));
            }
        },
    );
    page::use_document_bubble(showing, "paste", {
        let (bringing, root) = (bringing.clone(), root.clone());
        move |event| {
            let Some(target) = event
                .target()
                .and_then(|target| target.dyn_into::<web_sys::Element>().ok())
            else {
                return;
            };
            let is_field =
                |selector: &str| target.closest(selector).is_ok_and(|field| field.is_some());
            if event.default_prevented()
                || is_field("input, textarea, [contenteditable=\"true\"], .xterm")
            {
                return;
            }
            let frame = root.get().and_then(|root| {
                root.closest("[data-testid^=\"window-frame-\"]")
                    .ok()
                    .flatten()
            });
            // What another window has is that window's.
            if frame
                .is_some_and(|frame| target.tag_name() != "BODY" && !frame.contains(Some(&target)))
            {
                return;
            }
            let transfer = event
                .dyn_ref::<ClipboardEvent>()
                .and_then(ClipboardEvent::clipboard_data);
            let files = files_in(transfer.as_ref());
            let text = transfer.and_then(|transfer| transfer.get_data("text/plain").ok());
            let text = text.unwrap_or_default();
            let text = js::trim(&text);
            if files.is_empty() {
                if parse_artifact_url(text).is_some() {
                    event.prevent_default();
                    bringing.open_link(text);
                }
            } else if !*bringing.is_busy.peek() {
                event.prevent_default();
                bringing.bring_in_files(files);
            }
        }
    });
    let requests = use_memo_with((showing, artifacts), |(showing, artifacts)| {
        let artifacts = artifacts.as_ref().filter(|_| *showing)?;
        let copied = artifacts.iter().filter(|artifact| !never_copied(artifact));
        let requests = copied.map(|artifact| ArtifactStillRequest {
            artifact: artifact.clone(),
            version: None,
        });
        Some(Shared::new(requests.collect::<Vec<_>>()))
    });
    use_artifact_stills(&project_id, requests);

    let ondragover = move |event: Event<DragData>| {
        event.prevent_default();
        if !drag_over() {
            drag_over.set(true);
        }
    };
    let ondragleave = move |_| drag_over.set(false);
    let ondrop = {
        let bringing = bringing.clone();
        move |event: Event<DragData>| {
            event.prevent_default();
            drag_over.set(false);
            let event = event
                .web()
                .and_then(|event| event.dyn_into::<DragEvent>().ok());
            let transfer = event.and_then(|event| event.data_transfer());
            bringing.drop_in(transfer.as_ref());
        }
    };
    let on_new_canvas = {
        let bringing = bringing.clone();
        move |_| bringing.new_canvas()
    };
    let busy = is_busy();
    let task_id = task.id;

    if is_listed && local.is_empty() && links.is_empty() {
        let zone_class = if drag_over() {
            "flex w-full flex-col items-center gap-3 rounded-lg border border-dashed px-5 py-6 transition-colors border-accent bg-accent/5"
        } else {
            "flex w-full flex-col items-center gap-3 rounded-lg border border-dashed px-5 py-6 transition-colors border-edge-input"
        };
        return rsx! {
            // Over the dots of the whole view, and beside what scrolls, so they stay with them.
            if let Some(working) = designer_sign {
                DesignerDots { working }
            }
            div {
                onmounted: move |event| root.keep(&event),
                class: "flex min-h-0 flex-1 flex-col items-center overflow-y-auto p-6",
                "data-testid": "artifacts-view-empty",
                ondragover,
                ondragleave,
                ondrop,
                div { class: "my-auto flex w-full max-w-[420px] flex-col items-center gap-4 text-center",
                    Icon { icon: WALLPAPER, size: 32.0, class: "text-fg-faint" }
                    p { class: "text-sm font-medium text-fg", {t!("No artifacts yet")} }
                    button {
                        r#type: "button",
                        onclick: on_new_canvas,
                        disabled: busy,
                        class: "flex items-center gap-1.5 rounded-md bg-accent-emphasis px-3.5 py-2 text-xs font-medium text-accent-on transition-colors hover:bg-accent disabled:opacity-60",
                        "data-testid": "artifacts-view-new-canvas",
                        Icon { icon: PLUS, size: 14.0 }
                        {t!("New canvas")}
                    }
                    div { class: "flex w-full items-center gap-3 text-xs text-fg-faint",
                        span { class: "h-px flex-1 bg-edge", "aria-hidden": "true" }
                        {t!("or")}
                        span { class: "h-px flex-1 bg-edge", "aria-hidden": "true" }
                    }
                    div {
                        class: zone_class,
                        "data-testid": "artifacts-view-drop-zone",
                        "data-drag-over": drag_over().then_some("true"),
                        span { class: "flex h-5 items-center gap-3.5 text-fg-muted", "aria-hidden": "true",
                            if busy {
                                Icon { icon: LOADER_CIRCLE, size: 20.0, class: "animate-spin" }
                            } else {
                                ArtifactPlatformLogo { platform_id: "figma", size: 18.0 }
                                ArtifactPlatformLogo { platform_id: "claude", size: 18.0 }
                                Icon { icon: GLOBE, size: 18.0 }
                                Icon { icon: IMAGE, size: 18.0 }
                                Icon { icon: FILE_TEXT, size: 18.0 }
                            }
                        }
                        p { class: "text-sm text-fg-tertiary", {t!("Drop any file here")} }
                        form {
                            class: "w-full",
                            onsubmit: move |event| {
                                event.prevent_default();
                                let value = js::trim(&link()).to_owned();
                                if !value.is_empty() {
                                    link.set(String::new());
                                    bringing.open_link(&value);
                                }
                            },
                            span { class: "flex min-w-0 items-center gap-2 rounded-md border border-edge-input bg-surface-control py-1 pl-3 pr-1.5",
                                input {
                                    r#type: "text",
                                    value: link(),
                                    oninput: move |event| link.set(event.value()),
                                    placeholder: t!("Paste a Figma, claude.ai or any link"),
                                    "aria-label": t!("Link to bring in"),
                                    class: "min-w-0 flex-1 bg-transparent py-1 text-xs text-fg outline-none placeholder:text-fg-faint",
                                    "data-testid": "artifacts-view-link-input",
                                }
                                span { class: "flex flex-shrink-0 items-center gap-0.5", "aria-hidden": "true",
                                    for segment in format_combo_segments(PASTE_COMBO, is_mac) {
                                        kbd {
                                            key: "{segment}",
                                            class: "rounded border border-edge bg-surface px-1.5 py-0.5 font-sans text-[11px] text-fg-faint",
                                            {segment.clone()}
                                        }
                                    }
                                }
                            }
                        }
                    }
                    ImportProgress { project_id, task_id }
                }
            }
        };
    }

    let urls: Vec<&str> = links
        .iter()
        .map(|item| item.artifact.url.as_str())
        .collect();
    let copies = pair_links_with_local_copies(&urls, &local);
    let is_copying = |url: &str| {
        let copy = link_copies.get(&artifact_link_copy_key(&project_id, &task_id, url));
        matches!(copy, Some(ArtifactLinkCopyState::Copying { .. }))
    };
    let is_retaking = |artifact: &LocalArtifact| {
        let retaken = retaking.get(&artifact_send_key(&project_id, &task_id, &artifact.id));
        retaken.copied().unwrap_or_default()
    };
    let own_cards = copies.own_cards.iter().map(|artifact| {
        let url = artifact
            .original
            .as_ref()
            .and_then(|original| original.url.clone());
        let uncopied_url = url
            .clone()
            .filter(|url| !url.is_empty() && never_copied(artifact));
        let copied = uncopied_url.is_none().then(|| (*artifact).clone());
        let age = copied
            .as_ref()
            .map(|artifact| card_age(&app, &artifact.updated_at));
        let busy = is_retaking(artifact) || uncopied_url.as_deref().is_some_and(is_copying);
        let onclick = {
            let (bringing, artifact) = (bringing.clone(), (*artifact).clone());
            move |event: MouseEvent| {
                let with_modifier = has_modifier(&event);
                if let Some(url) = &uncopied_url {
                    bringing.open_link_card(url, None, with_modifier);
                } else if with_modifier {
                    drop(open_in_default_browser(
                        &bringing.app,
                        &bringing.project_id,
                        &bringing.task_id,
                        &artifact,
                        t!("Couldn't open the artifact"),
                        None,
                    ));
                } else {
                    bringing.open(&artifact.id);
                }
            }
        };
        rsx! {
            ArtifactCard {
                key: "{artifact.id}",
                project_id: project_id.clone(),
                task_id: task_id.clone(),
                artifact: copied,
                name: artifact.name.clone(),
                url,
                age,
                busy,
                busy_test_id: "artifacts-view-card-retaking",
                onclick,
                "data-testid": "artifacts-view-card",
            }
        }
    });
    let click_rows = [
        ("here", t!("Open here"), PLAIN_CLICK_COMBO),
        (
            "default",
            t!("Open in default browser"),
            MODIFIED_CLICK_COMBO,
        ),
    ];
    let click_rows = click_rows.map(|(id, label, combo)| TooltipRow {
        label,
        keys: format_combo_segments(combo, is_mac),
        icon: None,
        id: Some(id.to_owned()),
    });
    let click_rows = click_rows.to_vec();
    let link_keys = unique_keys(links.iter().map(|item| item.artifact.url.as_str()));
    let link_cards = links.iter().zip(link_keys).map(|(item, link_key)| {
        let url = item.artifact.url.clone();
        let copy = copies.copy_by_link.get(&url).copied();
        let copy = copy.filter(|copy| !never_copied(copy)).cloned();
        let busy = is_copying(&url) || copy.as_ref().is_some_and(is_retaking);
        let account = item.account.as_ref().map(|account| CardAccount {
            name: account.name.clone(),
            time: app
                .elsewhere
                .local_time()
                .format_publish_time(account.published_at.as_str()),
        });
        let dated = copy.as_ref().filter(|_| account.is_none());
        let age = dated.map(|copy| card_age(&app, &copy.updated_at));
        let copy_id = copy.as_ref().map(|copy| copy.id.clone());
        let (project_id, task_id, name) = (project_id.clone(), task_id.clone(), item.name.clone());
        let platform_id = item.platform_id.map(str::to_owned);
        let (bringing, destination) = (bringing.clone(), url.clone());
        rsx! {
            Tooltip {
                key: "{link_key}",
                label: item.tool.clone(),
                destination,
                rows: click_rows.clone(),
                describe: false,
                draw: move |mut tip: Vec<Attribute>| {
                    let of_card = [("data-testid", "artifacts-view-link-card"), ("data-artifact-url", url.as_str())];
                    tip.extend(of_card.map(|(name, value)| Attribute::new(name, value, None, false)));
                    let (bringing, url, copy_id) = (bringing.clone(), url.clone(), copy_id.clone());
                    rsx! {
                        ArtifactCard {
                            project_id: project_id.clone(),
                            task_id: task_id.clone(),
                            artifact: copy.clone(),
                            name: name.clone(),
                            url: url.clone(),
                            platform_id: platform_id.clone(),
                            age: age.clone(),
                            account: account.clone(),
                            busy,
                            busy_test_id: "artifacts-view-link-card-busy",
                            onclick: move |event: MouseEvent| {
                                bringing.open_link_card(&url, copy_id.as_deref(), has_modifier(&event));
                            },
                            attributes: tip,
                        }
                    }
                },
            }
        }
    });
    rsx! {
        div {
            onmounted: move |event| root.keep(&event),
            class: "relative flex min-h-0 flex-1 flex-col",
            "data-testid": "artifacts-view-overview",
            ondragover,
            ondragleave,
            ondrop,
            if drag_over() {
                div { class: "pointer-events-none absolute inset-0 z-10 bg-accent/5", "aria-hidden": "true" }
            }
            if failed {
                p { class: "mx-3 mt-3 text-xs text-danger", role: "alert",
                    {t!("Couldn't list this task's artifacts.")}
                }
            }
            div { class: "px-3 pt-3 empty:hidden",
                ImportProgress { project_id: project_id.clone(), task_id: task_id.clone(), class: "max-w-md" }
            }
            OverviewCanvas { owns_keys: showing && owns_keys, designer_sign,
                button {
                    r#type: "button",
                    onclick: on_new_canvas,
                    disabled: busy,
                    class: "flex min-h-[170px] flex-col items-center justify-center gap-2 rounded-lg border border-dashed border-edge-input text-xs text-fg-muted transition-colors hover:border-accent/60 hover:text-fg disabled:opacity-60",
                    "data-testid": "artifacts-view-new-canvas",
                    if busy {
                        Icon { icon: LOADER_CIRCLE, size: 18.0, class: "animate-spin" }
                    } else {
                        Icon { icon: PLUS, size: 18.0 }
                    }
                    {t!("New canvas")}
                }
                {own_cards}
                {link_cards}
            }
        }
    }
}
