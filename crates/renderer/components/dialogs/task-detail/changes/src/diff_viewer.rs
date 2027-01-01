//! One changed file: `DiffViewer.tsx`. It shows both texts in the viewer, or a document or a picture as itself. What it
//! does with the viewer once that is there is in [`viewing`].
//!
//! The original loads Monaco first and shows a spinner meanwhile, which `showEditorBootSpinner` turns off. Nothing has
//! to load here, so neither is there.

mod viewing;

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use crate::diff_clipboard::{DiffSide, copy_diff_selection};
use dioxus::prelude::*;
use futures_util::FutureExt;
use futures_util::future::{LocalBoxFuture, Shared as SharedFuture};
use kangentic_diff_editor::page::{DiffEditor, Options, Side};
use kangentic_diff_editor::tokens::Theme;
use kangentic_i18n::t;
use kangentic_shared_domain::git::{ImageKind, image_kind_for_path};
use kangentic_shared_types::{
    AppConfigDiffViewMode, GitBlameInput, GitBlameLine, GitDiffStatus, OrUnknown,
};
use kangentic_ui_changes_list::file_status::file_status_config;
use kangentic_ui_common::overlays::tooltip::Tooltip;
use kangentic_ui_common::page::{self, ElementRef, Listener, use_element_ref};
use kangentic_ui_common::text::markdown_renderer::{
    ColorScheme, MarkdownDocumentOptions, MarkdownRenderer,
};
use kangentic_ui_hooks::input::use_keybinding::{KeybindingOptions, use_keybinding};
use kangentic_ui_hooks::reactive::{use_memo_with, use_store};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{
    CHEVRON_DOWN, CHEVRON_UP, COLUMNS_2, EYE, FILE_CODE, IMAGE_OFF, IconData, LOADER_CIRCLE, ROWS_2,
};
use kangentic_ui_pop_out::app::{DiffContentScope, LinkedFiles};
use kangentic_ui_stores_board::Shared;
use kangentic_ui_stores_board::open::DiffContent;
use kangentic_ui_stores_board::screen::{Life, use_effect_on};
use kangentic_ui_utils_board::diff_scroll_memory::make_diff_scroll_key;
use kangentic_ui_utils_text::links::markdown_repo_link::anchor_element_ids;
use kangentic_ui_utils_text::look::text_measure::mono_font_family;
use kangentic_window_api::messages::{clipboard, git};
use wasm_bindgen::{JsCast, JsValue};

pub use self::viewing::{ChangeDirection, ChangeFocus};
use self::viewing::{Drawn, FIND_MEMORY, Texts, Viewing};
use crate::app::{ChangesApp, use_changes_app};
use crate::diff_content::{
    ImageCompareMode, diff_scope_key, fetch_document_image, image_compare_state,
};
use crate::diff_render_options::{
    DiffAlgorithmOptions, select_diff_algorithm_options, viewer_theme,
};
use crate::diff_view_options_menu::{BlameToggle, DiffViewOptionsMenu, diff_toolbar_button_class};
use crate::image_diff_view::ImageDiffView;
use crate::markdown_preview_highlight::colorize_fenced_code;
use crate::use_line_comments::{EditorSlot, LineComments, SendComment, use_line_comments};

/// How long the viewer compares two texts unless it is told, in milliseconds.
const MAX_COMPUTATION_MS: f64 = 5000.0;

/// What is chosen for the open file. Another file starts without it.
#[derive(Clone, PartialEq)]
struct Chosen {
    file_path: String,
    shows_preview: bool,
    blame_on: bool,
}

#[derive(Clone, PartialEq)]
struct FetchedBlame {
    of: GitBlameInput,
    lines: Shared<Vec<GitBlameLine>>,
}

/// The side of a file that its preview shows. Two are the same when their texts are.
#[derive(Clone)]
struct Previewed {
    content: Shared<DiffContent>,
    side: Side,
}

impl Previewed {
    fn text(&self) -> &str {
        match self.side {
            Side::Original => &self.content.text.original,
            Side::Modified => &self.content.text.modified,
        }
    }
}

impl PartialEq for Previewed {
    fn eq(&self, other: &Self) -> bool {
        self.side == other.side && (self.content == other.content || self.text() == other.text())
    }
}

type ImageRead = SharedFuture<LocalBoxFuture<'static, Option<String>>>;

/// The pictures of one document, by their paths.
type Images = Rc<RefCell<HashMap<String, ImageRead>>>;

/// A document, as far as its pictures depend on it.
#[derive(Clone, PartialEq)]
struct Document {
    scope: DiffContentScope,
    file_path: String,
    text: Previewed,
}

/// The pictures of the document that shows. Another one starts without any.
type ImageCache = Rc<RefCell<Option<(Document, Images)>>>;

/// Reads a picture once. A read that found nothing is made again the next time.
fn load_image(
    app: &ChangesApp,
    cache: &ImageCache,
    document: &Document,
    path: String,
) -> ImageRead {
    let images = {
        let mut cache = cache.borrow_mut();
        match &*cache {
            Some((of, images)) if of == document => Rc::clone(images),
            _ => {
                let images = Images::default();
                *cache = Some((document.clone(), Rc::clone(&images)));
                images
            }
        }
    };
    if let Some(read) = images.borrow().get(&path) {
        return read.clone();
    }
    let (reads, scope, side) = (app.reads(), document.scope.clone(), document.text.side);
    let (reports, wanted, kept) = (app.clone(), path.clone(), Rc::downgrade(&images));
    let running = app.start(async move {
        let read = fetch_document_image(&reads, &scope, &wanted, side).await;
        let url = read.unwrap_or_else(|error| {
            let elsewhere = &reports.elsewhere;
            elsewhere.report_renderer_failure("markdown", "image_load", &error);
            None
        });
        if url.is_none()
            && let Some(images) = kept.upgrade()
        {
            images.borrow_mut().remove(&wanted);
        }
        url
    });
    let read = running.boxed_local().shared();
    // One that found nothing before anybody waited is not kept either.
    if !matches!(read.peek(), Some(None)) {
        images.borrow_mut().insert(path, read.clone());
    }
    read
}

/// Scrolls the preview to an anchor. Only the preview, not what is around it.
fn scroll_to_anchor(preview: &ElementRef, anchor: &str) {
    let Some(preview) = preview.get() else {
        return;
    };
    let named = page::all_in(&preview, "[id], [name]");
    for wanted in anchor_element_ids(anchor) {
        let has_it = |element: &&web_sys::Element| {
            ["id", "name"]
                .iter()
                .any(|name| element.get_attribute(name).as_deref() == Some(wanted.as_str()))
        };
        if let Some(target) = named.iter().find(has_it) {
            let down =
                target.get_bounding_client_rect().top() - preview.get_bounding_client_rect().top();
            preview.scroll_by_with_x_and_y(0.0, down);
            return;
        }
    }
}

/// `monoFontFamily()`
fn font_family() -> String {
    let family = || {
        let root = page::document()?.document_element()?;
        let style = page::window()?.get_computed_style(&root).ok()??;
        style.get_property_value("--font-mono").ok()
    };
    mono_font_family(&family().unwrap_or_default()).to_owned()
}

struct ViewerSide<'a> {
    editor: &'a DiffEditor,
    side: Side,
}

impl DiffSide for ViewerSide<'_> {
    fn has_text_focus(&self) -> bool {
        self.editor.has_focus(self.side)
    }

    fn selected_text(&self) -> String {
        self.editor.selected_text(self.side)
    }
}

fn copy_selection(app: &ChangesApp, editor: &DiffEditor, preferred: Option<Side>) {
    let side = |side| ViewerSide { editor, side };
    let preferred = preferred.map(side);
    copy_diff_selection(
        &side(Side::Modified),
        &side(Side::Original),
        preferred.as_ref().map(|side| side as &dyn DiffSide),
        |text| {
            // As in the original, nobody hears of a clipboard that takes nothing.
            drop(app.ask(clipboard::WriteText {
                text: text.to_owned(),
            }));
        },
    );
}

/// Where a menu of the app was opened: `event.detail`.
fn point_of(event: &web_sys::Event) -> Option<(f64, f64)> {
    let detail = event.dyn_ref::<web_sys::CustomEvent>()?.detail();
    let number = |name: &str| {
        js_sys::Reflect::get(&detail, &JsValue::from_str(name))
            .ok()?
            .as_f64()
    };
    Some((number("x")?, number("y")?))
}

fn holds(element: &web_sys::Element, (across, down): (f64, f64)) -> bool {
    let rect = element.get_bounding_client_rect();
    (rect.left()..=rect.right()).contains(&across) && (rect.top()..=rect.bottom()).contains(&down)
}

/// The text at a point of the viewer. The old one has no width when both are shown in one.
fn side_at(editor: &DiffEditor, point: (f64, f64)) -> Side {
    let original = editor.element(Side::Original);
    if original.get_bounding_client_rect().width() > 0.0 && holds(&original, point) {
        Side::Original
    } else {
        Side::Modified
    }
}

fn spinner() -> Element {
    rsx! {
        div { class: "flex items-center justify-center h-full",
            Icon { icon: LOADER_CIRCLE, size: 20.0, class: "animate-spin text-fg-muted" }
        }
    }
}

fn separator() -> Element {
    rsx! {
        div { class: "w-px h-4 bg-edge mx-1", "aria-hidden": "true" }
    }
}

#[component]
fn ToolbarButton(
    label: String,
    icon: IconData,
    #[props(default)] active: bool,
    pressed: Option<bool>,
    detail: Option<String>,
    keys: Option<String>,
    test_id: &'static str,
    onclick: Callback<()>,
) -> Element {
    rsx! {
        Tooltip {
            label: label.clone(),
            detail,
            keys,
            draw: move |tip: Vec<Attribute>| rsx! {
                button {
                    onclick: move |_| onclick.call(()),
                    class: diff_toolbar_button_class(active),
                    "aria-label": label.clone(),
                    "aria-pressed": pressed.map(|pressed| pressed.to_string()),
                    "data-testid": test_id,
                    ..tip,
                    Icon { icon: icon.clone(), size: 16.0 }
                }
            },
        }
    }
}

/// The diff of one file, or its preview.
#[component]
pub fn DiffViewer(
    content: Shared<DiffContent>,
    file_path: String,
    /// The file `content` belongs to, while another one is still read. None before the first is there.
    content_file_path: Option<String>,
    /// Names what is reviewed, so that each review keeps its own places in a file.
    scroll_key: String,
    status: GitDiffStatus,
    binary: bool,
    view_mode: OrUnknown<AppConfigDiffViewMode>,
    on_view_mode_change: Callback<AppConfigDiffViewMode>,
    /// Whether it takes the keys for going from change to change.
    #[props(default)]
    is_focused: bool,
    /// Goes to the file beside this one, past the last change.
    on_cross_file: Option<Callback<ChangeDirection>>,
    pending_change_focus: Option<ChangeFocus>,
    on_pending_change_focus_consumed: Option<Callback<()>>,
    #[props(default = true)] blame_eligible: bool,
    content_scope: DiffContentScope,
    linked_files: LinkedFiles,
    /// Another number once the pane has the width it was moved to.
    #[props(default)]
    pane_settle_count: u32,
    /// Without it no lines can be picked.
    line_comments: Option<SendComment>,
) -> Element {
    let app = use_changes_app();
    let store = app.configs.store();
    let theme = use_store(store, |state| viewer_theme(&state.shown_theme()));
    let (ignores_whitespace, collapses_unchanged, wraps_lines, is_inline_when_narrow) =
        use_store(store, |state| {
            let config = &state.config;
            (
                config.diff_ignore_whitespace,
                config.diff_collapse_unchanged,
                config.diff_wrap_lines,
                config.diff_use_inline_when_narrow,
            )
        });

    let image_kind = image_kind_for_path(&file_path);
    let is_svg = image_kind == Some(ImageKind::Svg);
    let is_raster = image_kind == Some(ImageKind::Raster);
    let is_markdown = content.text.language == "markdown" && !binary;
    let is_previewable_svg = is_svg && !binary;
    let is_blame_unavailable = binary || is_raster || status == GitDiffStatus::D || !blame_eligible;

    // The file that a link in a preview was followed to. It opens on its own preview.
    let link_target = use_hook(|| Rc::new(RefCell::new(None::<String>)));
    let mut chosen = use_signal(|| Chosen {
        file_path: file_path.clone(),
        shows_preview: false,
        blame_on: false,
    });
    if chosen.peek().file_path != file_path {
        let shows_preview = link_target.take().as_ref() == Some(&file_path);
        chosen.set(Chosen {
            file_path: file_path.clone(),
            shows_preview,
            blame_on: false,
        });
    }
    if is_blame_unavailable && chosen.peek().blame_on {
        chosen.write().blame_on = false;
    }
    let Chosen {
        shows_preview,
        blame_on,
        ..
    } = chosen();
    let mut compare_mode = use_signal(|| ImageCompareMode::SideBySide);

    let is_preview_active = (is_markdown || is_previewable_svg) && shows_preview;
    let is_document_active = is_markdown && shows_preview;
    let is_image_active = is_raster || (is_svg && (binary || is_preview_active));
    let is_editor_hidden = binary || is_preview_active || is_image_active;
    let is_own_content = content_file_path.as_ref() == Some(&file_path);
    let is_editor_shown = !is_editor_hidden && content_file_path.is_some();
    let shows_layout_toggle = is_image_active
        && content
            .image
            .as_ref()
            .is_some_and(|image| image_compare_state(image, compare_mode()).shows_layout_toggle);

    // A document's links and pictures
    let preview = use_element_ref();
    let link_anchor = use_hook(|| Rc::new(RefCell::new(None::<(String, String)>)));
    let images = use_hook(ImageCache::default);
    let previewed = Previewed {
        content: content.clone(),
        side: if status == GitDiffStatus::D {
            Side::Original
        } else {
            Side::Modified
        },
    };
    let (is_file_listed, open_file) = use_memo_with(linked_files, |linked| {
        let listed = linked.listed.clone();
        let (open, anchor, target) = (
            linked.open,
            Rc::clone(&link_anchor),
            Rc::clone(&link_target),
        );
        (
            Callback::new(move |path: String| listed.contains(&path)),
            Callback::new(move |(path, to): (String, Option<String>)| {
                anchor.replace(to.map(|to| (path.clone(), to)));
                target.replace(Some(path.clone()));
                open.call(path);
            }),
        )
    });
    let document = Document {
        scope: content_scope.clone(),
        file_path: file_path.clone(),
        text: previewed.clone(),
    };
    let load = use_memo_with(document, |document| {
        let (app, images, document) = (app.clone(), Rc::clone(&images), document.clone());
        Callback::new(move |path: String| {
            let read = load_image(&app, &images, &document, path);
            async move { Ok(read.await) }.boxed_local()
        })
    });
    let highlight = use_memo_with(theme, |&theme| {
        Callback::new(move |(code, fence): (String, String)| {
            let known = FIND_MEMORY.peek().known();
            let colored = colorize_fenced_code(known, &code, &fence, theme);
            async move { Ok(colored) }.boxed_local()
        })
    });
    let to_anchor = {
        let preview = preview.clone();
        use_callback(move |anchor: String| scroll_to_anchor(&preview, &anchor))
    };
    use_effect_on(is_document_active, move |&is_active| {
        if !is_active {
            images.take();
        }
    });
    let followed = (
        file_path.clone(),
        content_file_path.clone(),
        is_document_active,
    );
    use_effect_on(
        followed,
        move |(file_path, content_file_path, is_active)| {
            if content_file_path.as_ref() != Some(file_path) {
                return;
            }
            // Used up, whether or not it leads anywhere.
            if let Some((path, anchor)) = link_anchor.take()
                && path == *file_path
                && *is_active
            {
                to_anchor.call(anchor);
            }
        },
    );

    // Blame
    let mut fetched = use_signal(|| None::<FetchedBlame>);
    let of = GitBlameInput {
        worktree_path: content_scope.worktree_path.clone(),
        project_path: content_scope.project_path.clone(),
        file_path: file_path.clone(),
    };
    let blame = fetched
        .read()
        .as_ref()
        .filter(|fetched| blame_on && !is_blame_unavailable && fetched.of == of)
        .map(|fetched| fetched.lines.clone());
    let asks = app.clone();
    use_effect_on(
        (blame_on && !is_blame_unavailable, of),
        move |(is_on, of)| {
            if !is_on {
                return None;
            }
            let life = Life::default();
            let end = life.clone().end_on_drop();
            let of = of.clone();
            let asked = asks.ask(git::Blame { input: of.clone() });
            drop(asks.start(async move {
                let lines = asked.await.map(|result| result.lines).unwrap_or_default();
                if !life.is_over() {
                    fetched.set(Some(FetchedBlame {
                        of,
                        lines: Shared::new(lines),
                    }));
                }
            }));
            Some(end)
        },
    );

    // The viewer
    let slot = use_hook(EditorSlot::default);
    let (area, container, frame) = (use_element_ref(), use_element_ref(), use_element_ref());
    let scope_key = diff_scope_key(&content_scope);
    let view_key = format!("{file_path}\n{scope_key}");
    let is_pickable = line_comments.is_some();
    let LineComments { events, field } = use_line_comments(
        line_comments,
        &slot,
        &area,
        view_key.clone(),
        content.clone(),
    );
    let laid_out = use_signal(|| false);
    let memory_key = make_diff_scroll_key(&scroll_key, &file_path);
    let texts = Texts {
        key: content_file_path
            .as_ref()
            .map(|path| make_diff_scroll_key(&scroll_key, path)),
        content: content.clone(),
    };
    let drawn = Drawn {
        collapses_unchanged,
        view_mode: view_mode.as_str().to_owned(),
        memory_key: memory_key.clone(),
        content_matches: is_own_content && !is_editor_hidden,
        texts: texts.clone(),
        blame: blame.clone(),
        change_focus: pending_change_focus,
        on_change_focus_consumed: on_pending_change_focus_consumed,
        on_cross_file,
        comments: events,
    };
    let viewing = use_hook(|| {
        Rc::new(Viewing::new(
            app.clone(),
            Rc::clone(&slot),
            container.clone(),
            laid_out,
            drawn.clone(),
        ))
    });
    viewing.draw(drawn);
    let ending = Rc::clone(&viewing);
    use_drop(move || ending.end());

    let family = use_hook(font_family);
    let DiffAlgorithmOptions {
        algorithm,
        max_computation_time,
    } = use_memo_with(content.clone(), |content| {
        let length = |text: &str| text.encode_utf16().count();
        select_diff_algorithm_options(
            length(&content.text.original),
            length(&content.text.modified),
        )
    });
    let options = Options {
        is_side_by_side: view_mode == AppConfigDiffViewMode::Split,
        is_inline_when_narrow,
        wraps: wraps_lines,
        ignores_trim_whitespace: ignores_whitespace,
        // Only `Viewing::apply_folds` turns it on.
        hides_unchanged: false,
        has_sticky_lines: true,
        algorithm,
        max_computation_time: max_computation_time.map_or(MAX_COMPUTATION_MS, f64::from),
        theme,
        font_family: family,
    };

    // The order of these is the original's.
    let of = Rc::clone(&viewing);
    use_effect_on(texts, move |_| of.swap());
    let of = Rc::clone(&viewing);
    let has_own_limit = max_computation_time.is_some();
    use_effect_on((options.clone(), has_own_limit), move |(options, _)| {
        let options = options.clone();
        let Some(editor) = of.editor() else {
            return;
        };
        editor.configure(move |now| {
            let (hides_unchanged, limit) = (now.hides_unchanged, now.max_computation_time);
            *now = options;
            now.hides_unchanged = hides_unchanged;
            // As in the original, the shorter limit of a large file stays for the files after it.
            if !has_own_limit {
                now.max_computation_time = limit;
            }
        });
    });
    let of = Rc::clone(&viewing);
    use_effect_on(blame, move |_| of.apply_blame());
    let of = Rc::clone(&viewing);
    use_effect_on(memory_key.clone(), move |key| of.enter_file(key));
    let of = Rc::clone(&viewing);
    use_effect_on(
        (
            memory_key.clone(),
            content_file_path.clone(),
            is_editor_hidden,
        ),
        move |_| of.consume_reveal(false),
    );
    let of = Rc::clone(&viewing);
    let was_hidden = use_hook(|| Rc::new(RefCell::new(is_editor_hidden)));
    use_effect_on((is_editor_hidden, memory_key), move |(is_hidden, key)| {
        if was_hidden.replace(*is_hidden) && !is_hidden {
            of.start_again(key);
        }
    });
    let is_focus_lost = is_editor_hidden && !is_document_active && pending_change_focus.is_some();
    use_effect_on(
        (is_focus_lost, pending_change_focus),
        move |(is_lost, _)| {
            if let Some(consumed) = on_pending_change_focus_consumed.filter(|_| *is_lost) {
                consumed.call(());
            }
        },
    );
    let of = Rc::clone(&viewing);
    use_effect_on(pane_settle_count, move |_| {
        if let Some(editor) = of.editor() {
            editor.fit();
            editor.rearm_side_by_side();
        }
    });
    let of = Rc::clone(&viewing);
    use_effect_on(collapses_unchanged, move |_| of.apply_folds());
    let of = Rc::downgrade(&viewing);
    let elsewhere = Rc::clone(&app.elsewhere);
    use_effect_on((), move |()| {
        elsewhere.register_snapshot_reader(Rc::new(move || of.upgrade()?.snapshot()))
    });
    let (of, shown_in) = (Rc::clone(&viewing), frame.clone());
    use_effect_on(is_editor_shown, move |&is_shown| {
        of.unmount();
        if let Some(parent) = shown_in.get().filter(|_| is_shown) {
            of.mount(&parent, options);
        }
    });

    // Keys and the app's own menu
    let navigates = KeybindingOptions {
        capture: true,
        enabled: is_focused && !is_document_active,
        ..KeybindingOptions::default()
    };
    let to = |direction| {
        let viewing = Rc::clone(&viewing);
        move |_: &dyn kangentic_ui_hooks::input::InputEvent| {
            viewing.enter(|| viewing.navigate(direction));
        }
    };
    use_keybinding(
        "changes.nextChange",
        to(ChangeDirection::Next),
        navigates.clone(),
    );
    use_keybinding(
        "changes.prevChange",
        to(ChangeDirection::Previous),
        navigates,
    );
    let (copies, copied, asked) = (app.clone(), Rc::clone(&viewing), Rc::clone(&viewing));
    use_keybinding(
        "changes.copy",
        move |_| {
            if let Some(editor) = copied.editor() {
                copy_selection(&copies, &editor, None);
            }
        },
        KeybindingOptions {
            capture: true,
            enabled: is_focused && !is_editor_hidden,
            when: Some(Rc::new(move |_| {
                asked.editor().is_some_and(|editor| {
                    editor.has_focus(Side::Modified) || editor.has_focus(Side::Original)
                })
            })),
            ..KeybindingOptions::default()
        },
    );
    let (menu_app, of, inside) = (app.clone(), Rc::clone(&viewing), container.clone());
    use_effect_on((), move |()| {
        let window = page::window()?;
        let place = {
            let of = Rc::clone(&of);
            move |event: &web_sys::Event| {
                let point = point_of(event)?;
                inside.get().filter(|container| holds(container, point))?;
                let editor = of.editor()?;
                let side = side_at(&editor, point);
                Some((editor, side))
            }
        };
        let place = Rc::new(place);
        let at = Rc::clone(&place);
        let copy = Listener::bubble(&window, "diff-copy", move |event| {
            if let Some((editor, side)) = at(&event) {
                copy_selection(&menu_app, &editor, Some(side));
            }
        });
        let select = Listener::bubble(&window, "diff-select-all", move |event| {
            if let Some((editor, side)) = place(&event) {
                editor.focus(side);
                editor.select_all(side);
            }
        });
        Some([copy, select])
    });

    let look = file_status_config(status);
    let status_class = look.color_class;
    let previous = Rc::clone(&viewing);
    let next = Rc::clone(&viewing);
    let rearmed = Rc::clone(&viewing);
    let is_split = view_mode == AppConfigDiffViewMode::Split;
    let is_inline = view_mode == AppConfigDiffViewMode::Inline;
    let preview_label = match (is_markdown, is_preview_active) {
        (true, true) => t!("Show diff"),
        (true, false) => t!("Preview rendered markdown"),
        (false, true) => t!("Show text diff"),
        (false, false) => t!("Preview image"),
    };
    let preview_id = if is_markdown {
        "diff-markdown-preview"
    } else {
        "diff-svg-preview"
    };
    let pickable_class = if is_pickable {
        " line-pick-enabled"
    } else {
        ""
    };
    let laid_out_state = if laid_out() { "laid-out" } else { "pending" };

    let shown = if is_image_active {
        match &content.image {
            _ if !is_own_content => spinner(),
            Some(image) => rsx! {
                ImageDiffView {
                    image: image.clone(),
                    layout: view_mode,
                    mode: compare_mode(),
                    onmodechange: move |mode| compare_mode.set(mode),
                    scalable: is_svg,
                }
            },
            None => rsx! {
                div {
                    class: "flex flex-col items-center justify-center h-full gap-2 p-4 text-center",
                    "data-testid": "diff-image-load-failed",
                    Icon { icon: IMAGE_OFF, size: 22.0, class: "text-fg-disabled", "aria-hidden": "true" }
                    span { class: "text-sm text-fg-muted", {t!("Could not read this image")} }
                }
            },
        }
    } else if binary {
        rsx! {
            div { class: "flex flex-col items-center justify-center h-full gap-2 p-4 text-center",
                Icon { icon: FILE_CODE, size: 22.0, class: "text-fg-disabled" }
                span { class: "text-sm text-fg-muted", {t!("Binary file - cannot display diff")} }
            }
        }
    } else if content_file_path.is_none() || (is_preview_active && !is_own_content) {
        spinner()
    } else if is_preview_active {
        let options = MarkdownDocumentOptions {
            base_file_path: file_path.clone(),
            color_scheme: match theme {
                Theme::Light => ColorScheme::Light,
                Theme::Dark => ColorScheme::Dark,
            },
            is_file_listed,
            open_file,
            scroll_to_anchor: to_anchor,
            load_image: load,
            highlight,
        };
        rsx! {
            // Another document starts at its top.
            for key in [view_key] {
                div {
                    key: "{key}",
                    onmounted: {
                        let preview = preview.clone();
                        move |event| preview.keep(&event)
                    },
                    "data-testid": "diff-markdown-preview-content",
                    class: "h-full overflow-y-auto px-6 py-4",
                    MarkdownRenderer {
                        content: previewed.text(),
                        document_options: options.clone(),
                    }
                }
            }
        }
    } else {
        rsx! {
            div {
                onmounted: move |event| container.keep(&event),
                class: "h-full w-full",
                "data-diff-veil": "on",
                // What `@monaco-editor/react` draws around the viewer.
                section { style: "display: flex; position: relative; text-align: initial; width: 100%; height: 100%;",
                    div {
                        onmounted: move |event| frame.keep(&event),
                        style: "width: 100%;",
                    }
                }
            }
        }
    };

    rsx! {
        div { class: "flex flex-col h-full",
            div { class: "flex items-center gap-2 px-3 py-1.5 border-b border-edge flex-shrink-0 min-h-[41px]",
                Icon { icon: FILE_CODE, size: 12.0, class: "text-fg-muted flex-shrink-0" }
                span { class: "text-xs text-fg-secondary truncate min-w-0", {file_path.clone()} }
                span { class: "text-xs {status_class} flex-shrink-0", {look.label.show()} }
                div { class: "ml-auto flex items-center gap-1",
                    if is_markdown || is_previewable_svg {
                        ToolbarButton {
                            label: preview_label,
                            icon: EYE,
                            active: is_preview_active,
                            pressed: is_preview_active,
                            test_id: preview_id,
                            onclick: move |()| {
                                let shows = chosen.peek().shows_preview;
                                chosen.write().shows_preview = !shows;
                            },
                        }
                    }
                    if shows_layout_toggle {
                        if is_previewable_svg {
                            {separator()}
                        }
                        ToolbarButton {
                            label: t!("Side by side"),
                            icon: COLUMNS_2,
                            active: is_split,
                            test_id: "diff-view-split",
                            onclick: move |()| on_view_mode_change.call(AppConfigDiffViewMode::Split),
                        }
                        ToolbarButton {
                            label: t!("Stacked", context: "image compare mode"),
                            icon: ROWS_2,
                            active: is_inline,
                            test_id: "diff-view-inline",
                            onclick: move |()| on_view_mode_change.call(AppConfigDiffViewMode::Inline),
                        }
                    }
                    if !is_preview_active && !is_image_active {
                        if is_markdown {
                            {separator()}
                        }
                        ToolbarButton {
                            label: t!("Previous change"),
                            icon: CHEVRON_UP,
                            keys: "changes.prevChange",
                            test_id: "diff-prev-change",
                            onclick: move |()| previous.navigate(ChangeDirection::Previous),
                        }
                        ToolbarButton {
                            label: t!("Next change"),
                            icon: CHEVRON_DOWN,
                            keys: "changes.nextChange",
                            test_id: "diff-next-change",
                            onclick: move |()| next.navigate(ChangeDirection::Next),
                        }
                        {separator()}
                        ToolbarButton {
                            label: t!("Side by side"),
                            icon: COLUMNS_2,
                            active: is_split,
                            detail: is_inline_when_narrow.then(|| t!("A narrow pane renders inline")),
                            test_id: "diff-view-split",
                            onclick: move |()| {
                                // A viewer that a narrow pane has set to one text tries both again.
                                if let Some(editor) = rearmed.editor().filter(|_| is_split) {
                                    editor.rearm_side_by_side();
                                }
                                on_view_mode_change.call(AppConfigDiffViewMode::Split);
                            },
                        }
                        ToolbarButton {
                            label: t!("Inline", context: "image compare mode"),
                            icon: ROWS_2,
                            active: is_inline,
                            test_id: "diff-view-inline",
                            onclick: move |()| on_view_mode_change.call(AppConfigDiffViewMode::Inline),
                        }
                        {separator()}
                        DiffViewOptionsMenu {
                            blame: BlameToggle {
                                on: blame_on,
                                unavailable: is_blame_unavailable,
                                ontoggle: use_callback(move |()| {
                                    let is_on = chosen.peek().blame_on;
                                    chosen.write().blame_on = !is_on;
                                }),
                            },
                        }
                    }
                }
            }
            div {
                onmounted: move |event| area.keep(&event),
                class: "flex-1 min-h-0 relative{pickable_class}",
                "data-testid": "diff-editor-area",
                "data-diff-state": laid_out_state,
                {shown}
                if !is_editor_hidden {
                    {field}
                }
            }
        }
    }
}
