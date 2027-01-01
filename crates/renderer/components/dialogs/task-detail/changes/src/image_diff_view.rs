//! Two pictures beside each other, over each other, or as the pixels that changed: `ImageDiffView.tsx`.

use dioxus::prelude::*;
use kangentic_i18n::{ListForm, Message, format_number, join_list, language, msg, t};
use kangentic_shared_domain::git::IMAGE_PREVIEW_MAX_BYTES;
use kangentic_shared_domain::js::to_fixed;
use kangentic_shared_types::{AppConfigDiffViewMode, Number, OrUnknown};
use kangentic_ui_common::overlays::tooltip::Tooltip;
use kangentic_ui_hooks::format::format_bytes::format_bytes;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{
    BLEND, CHEVRONS_LEFT_RIGHT, COLUMNS_2, IMAGE_OFF, IconData, LOADER_CIRCLE, ROWS_2, SCAN_SEARCH,
    SQUARE_AXIS_VERTICAL,
};
use kangentic_ui_stores_board::Shared;
use kangentic_ui_stores_board::open::{DiffImageContent, DiffImageSide};
use kangentic_ui_utils_text::look::tooltip::tip_label;

use crate::diff_content::{ImageCompareMode, ImageCompareState, image_compare_state};
use crate::pixel_diff_client::{
    DecodedSide, PIXEL_DIFF_COLOR_CSS, PixelDiffOutcome, PixelDiffState, use_pixel_diff,
};

struct ModeOption {
    value: ImageCompareMode,
    label: Message,
    detail: Option<Message>,
    icon: IconData,
    test_id: &'static str,
}

fn mode_options(is_inline: bool) -> [ModeOption; 4] {
    let (label, icon) = if is_inline {
        (msg!("Stacked", context: "image compare mode"), ROWS_2)
    } else {
        (msg!("Side by side"), COLUMNS_2)
    };
    [
        ModeOption {
            value: ImageCompareMode::SideBySide,
            label,
            detail: None,
            icon,
            test_id: "diff-image-mode-side-by-side",
        },
        ModeOption {
            value: ImageCompareMode::Slider,
            label: msg!("Slider", context: "image compare mode"),
            detail: Some(msg!("Drag to reveal the new image")),
            icon: SQUARE_AXIS_VERTICAL,
            test_id: "diff-image-mode-slider",
        },
        ModeOption {
            value: ImageCompareMode::Overlay,
            label: msg!("Overlay", context: "image compare mode"),
            detail: Some(msg!("Fade between the two images")),
            icon: BLEND,
            test_id: "diff-image-mode-overlay",
        },
        ModeOption {
            value: ImageCompareMode::Diff,
            label: msg!("Diff", context: "image compare mode"),
            detail: Some(msg!("Highlight the pixels that changed")),
            icon: SCAN_SEARCH,
            test_id: "diff-image-mode-diff",
        },
    ]
}

fn mode_name(mode: ImageCompareMode) -> &'static str {
    match mode {
        ImageCompareMode::SideBySide => "side-by-side",
        ImageCompareMode::Slider => "slider",
        ImageCompareMode::Overlay => "overlay",
        ImageCompareMode::Diff => "diff",
    }
}

const TILE_CLASS: &str = "flex min-w-0 flex-none flex-wrap items-center gap-x-2 gap-y-0.5 overflow-hidden whitespace-nowrap rounded bg-surface-hover/50 px-2 py-1 text-xs @[300px]/image-diff:flex-1 @[300px]/image-diff:py-1.5";

fn before_label() -> String {
    t!("Before", context: "image compare mode")
}

fn after_label() -> String {
    t!("After", context: "image compare mode")
}

/// The largest box of this shape in the container. A picture of pixels is never drawn larger than it is.
fn fitted_size((width, height): (f64, f64), scalable: bool) -> String {
    let own = if scalable {
        String::new()
    } else {
        format!("{}px, ", Number::new(width))
    };
    let (ratio, width, height) = (
        Number::new(width / height),
        Number::new(width),
        Number::new(height),
    );
    format!("aspect-ratio: {width} / {height}; width: min({own}100cqw, calc(100cqh * {ratio}));")
}

fn layer_width(side: &DecodedSide, frame: (f64, f64)) -> String {
    format!("width: {}%;", Number::new(side.width / frame.0 * 100.0))
}

fn frame_of(before: &DecodedSide, after: &DecodedSide) -> (f64, f64) {
    (
        before.width.max(after.width),
        before.height.max(after.height),
    )
}

fn size_of(side: &DiffImageSide) -> Option<f64> {
    match side {
        DiffImageSide::Image { size, .. }
        | DiffImageSide::TooLarge { size }
        | DiffImageSide::LfsPointer { size }
        | DiffImageSide::Undecodable { size } => Some(size.get()),
        DiffImageSide::Unreadable => None,
    }
}

/// A number a range was moved to.
fn moved_to(event: &FormEvent) -> f64 {
    event.value().parse().unwrap_or_default()
}

#[component]
pub fn ImageDiffView(
    image: DiffImageContent,
    layout: OrUnknown<AppConfigDiffViewMode>,
    mode: ImageCompareMode,
    onmodechange: Callback<ImageCompareMode>,
    /// A drawing, which can be shown larger than its own size.
    scalable: bool,
) -> Element {
    let DiffImageContent {
        original, modified, ..
    } = image.clone();
    let decoded_original = DecodedSide::of(original.as_ref());
    let decoded_modified = DecodedSide::of(modified.as_ref());
    let ImageCompareState {
        comparable,
        effective_mode,
        shows_mode_row,
        ..
    } = image_compare_state(&image, mode);
    let mut slider_position = use_signal(|| 50.0);
    let mut overlay_opacity = use_signal(|| 50.0);
    let is_diff = effective_mode == ImageCompareMode::Diff;
    let pixel_diff = use_pixel_diff(
        decoded_original.as_ref(),
        decoded_modified.as_ref(),
        is_diff,
        scalable,
    );
    let is_inline = layout == AppConfigDiffViewMode::Inline;
    let present: Vec<_> = original.iter().chain(&modified).collect();
    let is_too_large = !present.is_empty()
        && present
            .iter()
            .all(|side| matches!(&***side, DiffImageSide::TooLarge { .. }));

    let stage = match (&original, &modified, decoded_original, decoded_modified) {
        _ if is_too_large => {
            #[expect(clippy::cast_precision_loss, reason = "10 MB")]
            let preview_limit = format_bytes(IMAGE_PREVIEW_MAX_BYTES as f64);
            rsx! {
                div {
                    class: "flex flex-1 flex-col items-center justify-center gap-2 text-center",
                    "data-testid": "diff-image-too-large",
                    Icon { icon: IMAGE_OFF, size: 22.0, class: "text-fg-disabled", "aria-hidden": "true" }
                    span { class: "text-sm text-fg-muted", {t!("Too large to preview")} }
                    span { class: "text-xs text-fg-faint",
                        {t!("Previews stop at {previewLimit} per image", previewLimit = preview_limit)}
                    }
                }
            }
        }
        (Some(_), Some(_), Some(before), Some(after))
            if effective_mode != ImageCompareMode::SideBySide =>
        {
            rsx! {
                CompositeStage {
                    before,
                    after,
                    mode: effective_mode,
                    scalable,
                    slider_position: slider_position(),
                    onslide: move |position| slider_position.set(position),
                    overlay_opacity: overlay_opacity(),
                    pixel_diff: pixel_diff.clone(),
                }
            }
        }
        (Some(before), Some(after), decoded_before, decoded_after) => {
            let frame = decoded_before
                .zip(decoded_after)
                .map(|(before, after)| frame_of(&before, &after));
            let class = if is_inline {
                "flex min-h-0 min-w-0 flex-1 gap-3 flex-col"
            } else {
                "flex min-h-0 min-w-0 flex-1 gap-3 flex-row"
            };
            rsx! {
                div { class,
                    ImageBox {
                        side: before.clone(),
                        alt: before_label(),
                        scalable,
                        frame,
                        test_id: "diff-image-before",
                    }
                    ImageBox {
                        side: after.clone(),
                        alt: after_label(),
                        scalable,
                        frame,
                        test_id: "diff-image-after",
                    }
                }
            }
        }
        (Some(side), None, ..) | (None, Some(side), ..) => rsx! {
            ImageBox {
                side: side.clone(),
                alt: t!("Image preview"),
                scalable,
                test_id: "diff-image-single",
            }
        },
        (None, None, ..) => rsx! {},
    };

    rsx! {
        div {
            class: "@container/image-diff flex h-full flex-col",
            "data-testid": "diff-image-view",
            "data-mode": mode_name(effective_mode),
            div {
                class: "flex min-h-0 flex-1 select-none p-3",
                "data-testid": "diff-image-stage",
                {stage}
            }
            ImageInfoBar { original, modified, pixel_diff: is_diff.then_some(pixel_diff) }
            if effective_mode == ImageCompareMode::Overlay {
                div { class: "flex flex-shrink-0 items-center gap-2 px-3 pb-2 text-xs text-fg-tertiary",
                    span { {before_label()} }
                    input {
                        r#type: "range",
                        min: "0",
                        max: "100",
                        value: "{overlay_opacity}",
                        oninput: move |event| overlay_opacity.set(moved_to(&event)),
                        "aria-label": t!("After image opacity"),
                        "data-testid": "diff-image-overlay-opacity",
                        class: "h-1.5 min-w-0 flex-1 cursor-pointer accent-[var(--kng-accent)]",
                    }
                    span { {after_label()} }
                }
            }
            if shows_mode_row {
                div { class: "flex-shrink-0 px-2 pb-1.5",
                    div {
                        role: "radiogroup",
                        "aria-label": t!("Image comparison"),
                        "data-testid": "diff-image-modes",
                        class: "flex gap-0.5 rounded border border-edge-input bg-surface-hover p-0.5",
                        for option in mode_options(is_inline) {
                            ModeButton {
                                key: "{option.test_id}",
                                label: option.label.show(),
                                detail: option.detail.map(|detail| detail.show()),
                                icon: option.icon,
                                test_id: option.test_id,
                                active: effective_mode == option.value,
                                disabled: option.value != ImageCompareMode::SideBySide && !comparable,
                                onpick: move |()| onmodechange.call(option.value),
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn ModeButton(
    label: String,
    detail: Option<String>,
    icon: IconData,
    test_id: &'static str,
    active: bool,
    disabled: bool,
    onpick: Callback<()>,
) -> Element {
    let reason = t!("Needs both images");
    let class = if active {
        "flex flex-1 flex-col items-center justify-center gap-0.5 rounded border px-0.5 py-1.5 text-[11px] transition-colors disabled:cursor-default disabled:opacity-40 @[300px]/image-diff:py-1 border-accent/30 bg-accent/15 font-medium text-accent-fg"
    } else {
        "flex flex-1 flex-col items-center justify-center gap-0.5 rounded border px-0.5 py-1.5 text-[11px] transition-colors disabled:cursor-default disabled:opacity-40 @[300px]/image-diff:py-1 border-transparent text-fg-muted enabled:hover:bg-surface-raised/60 enabled:hover:text-fg"
    };
    rsx! {
        Tooltip {
            label: tip_label(disabled, Some(&reason), Some(&label)).to_owned(),
            detail: detail.filter(|_| !disabled),
            draw: move |tip: Vec<Attribute>| rsx! {
                button {
                    r#type: "button",
                    role: "radio",
                    "aria-checked": active.to_string(),
                    "aria-label": label.clone(),
                    disabled,
                    onclick: move |_| onpick.call(()),
                    "data-testid": test_id,
                    class,
                    ..tip,
                    Icon { icon: icon.clone(), size: 16.0, "aria-hidden": "true" }
                    span { class: "hidden whitespace-nowrap @[300px]/image-diff:block", {label.clone()} }
                }
            },
        }
    }
}

#[component]
fn ImageBox(
    side: Shared<DiffImageSide>,
    alt: String,
    scalable: bool,
    /// The size of both pictures together, when both are there.
    frame: Option<(f64, f64)>,
    test_id: &'static str,
) -> Element {
    let placeholder = |reason: &'static str, text: String| {
        rsx! {
            div {
                class: "flex h-full max-h-56 w-full max-w-40 flex-col items-center justify-center gap-1.5 rounded border border-dashed border-edge-input p-2 text-center",
                "data-testid": "diff-image-placeholder",
                "data-reason": reason,
                Icon { icon: IMAGE_OFF, size: 18.0, class: "text-fg-disabled", "aria-hidden": "true" }
                span { class: "text-xs text-fg-muted", {text} }
            }
        }
    };
    let content = match (&*side, DecodedSide::of(Some(&side))) {
        (_, Some(picture)) => match frame {
            Some(frame) => rsx! {
                div { class: "relative", style: fitted_size(frame, scalable),
                    img {
                        src: picture.data_url(),
                        alt,
                        draggable: "false",
                        class: "image-diff-checkerboard absolute left-0 top-0 block",
                        style: layer_width(&picture, frame),
                    }
                }
            },
            None => rsx! {
                img {
                    src: picture.data_url(),
                    alt,
                    draggable: "false",
                    class: "image-diff-checkerboard block",
                    style: fitted_size((picture.width, picture.height), scalable),
                }
            },
        },
        (DiffImageSide::TooLarge { .. }, _) => placeholder("too-large", t!("Too large to preview")),
        (DiffImageSide::LfsPointer { .. }, _) => placeholder("lfs-pointer", t!("Git LFS pointer")),
        (DiffImageSide::Undecodable { .. }, _) => placeholder("undecodable", t!("Not image data")),
        _ => placeholder("unreadable", t!("Could not read")),
    };
    rsx! {
        div {
            class: "flex min-h-0 min-w-0 flex-1 items-center justify-center @container-size",
            "data-testid": test_id,
            {content}
        }
    }
}

/// Both pictures in one place.
#[component]
fn CompositeStage(
    before: DecodedSide,
    after: DecodedSide,
    mode: ImageCompareMode,
    scalable: bool,
    slider_position: f64,
    onslide: Callback<f64>,
    overlay_opacity: f64,
    pixel_diff: PixelDiffState,
) -> Element {
    let frame = frame_of(&before, &after);
    let is_slider = mode == ImageCompareMode::Slider;
    let layers = if mode == ImageCompareMode::Diff {
        rsx! {
            img {
                src: after.data_url(),
                alt: t!("After, faded"),
                draggable: "false",
                class: "absolute left-0 top-0 block opacity-30 grayscale",
                style: layer_width(&after, frame),
            }
            if let PixelDiffState::Settled(PixelDiffOutcome::Done { mask_url, .. }) = &pixel_diff {
                img {
                    src: mask_url.as_str(),
                    alt: t!("Changed pixels"),
                    draggable: "false",
                    class: "absolute inset-0 block h-full w-full",
                    "data-testid": "diff-image-diff-mask",
                }
            }
            if pixel_diff == PixelDiffState::Pending {
                div { class: "absolute inset-0 flex items-center justify-center",
                    Icon {
                        icon: LOADER_CIRCLE,
                        size: 20.0,
                        class: "animate-spin text-fg-muted",
                        "aria-label": t!("Comparing pixels"),
                    }
                }
            }
        }
    } else {
        // Two properties, because Dioxus keeps what a new `style` no longer names.
        let clip_path = is_slider.then(|| format!("inset(0 0 0 {slider_position}%)"));
        let opacity = (!is_slider).then(|| (overlay_opacity / 100.0).to_string());
        // The space at the end is the original's.
        let after_class = if is_slider {
            "absolute left-0 top-0 block image-diff-checkerboard"
        } else {
            "absolute left-0 top-0 block "
        };
        rsx! {
            img {
                src: before.data_url(),
                alt: before_label(),
                draggable: "false",
                class: "image-diff-checkerboard absolute left-0 top-0 block",
                style: layer_width(&before, frame),
            }
            div {
                class: "absolute inset-0",
                clip_path,
                opacity,
                "data-testid": "diff-image-after-layer",
                img {
                    src: after.data_url(),
                    alt: after_label(),
                    draggable: "false",
                    class: after_class,
                    style: layer_width(&after, frame),
                }
            }
        }
    };
    rsx! {
        div { class: "flex min-h-0 min-w-0 flex-1 items-center justify-center @container-size",
            div {
                class: "relative",
                style: fitted_size(frame, scalable),
                "data-testid": "diff-image-composite",
                {layers}
                if is_slider {
                    // The range lies over the whole picture, so that a press anywhere moves it.
                    input {
                        r#type: "range",
                        min: "0",
                        max: "100",
                        step: "0.5",
                        value: "{slider_position}",
                        oninput: move |event| onslide.call(moved_to(&event)),
                        "aria-label": t!("Slider position"),
                        "data-testid": "diff-image-slider",
                        class: "peer absolute inset-0 h-full w-full cursor-ew-resize appearance-none bg-transparent opacity-0",
                    }
                    span { class: "pointer-events-none absolute left-1.5 top-1.5 rounded bg-black/60 px-1.5 text-[11px] text-white",
                        {before_label()}
                    }
                    span { class: "pointer-events-none absolute right-1.5 top-1.5 rounded bg-black/60 px-1.5 text-[11px] text-white",
                        {after_label()}
                    }
                    div {
                        class: "pointer-events-none absolute bottom-0 top-0 w-0.5 -translate-x-1/2 bg-fg",
                        style: "left: {slider_position}%;",
                    }
                    div {
                        class: "pointer-events-none absolute top-1/2 flex h-6 w-6 -translate-x-1/2 -translate-y-1/2 items-center justify-center rounded-full bg-fg text-surface shadow peer-focus-visible:ring-2 peer-focus-visible:ring-accent",
                        style: "left: {slider_position}%;",
                        Icon { icon: CHEVRONS_LEFT_RIGHT, size: 14.0, "aria-hidden": "true" }
                    }
                }
            }
        }
    }
}

/// What is known of both pictures, under them.
#[component]
fn ImageInfoBar(
    original: Option<Shared<DiffImageSide>>,
    modified: Option<Shared<DiffImageSide>>,
    pixel_diff: Option<PixelDiffState>,
) -> Element {
    let has_both = original.is_some() && modified.is_some();
    let decoded = DecodedSide::of(original.as_ref()).zip(DecodedSide::of(modified.as_ref()));
    let dimensions_changed = decoded.is_some_and(|(before, after)| {
        (before.width, before.height) != (after.width, after.height)
    });
    let size = |side: &Option<Shared<DiffImageSide>>| side.as_deref().and_then(size_of);
    let size_delta = size(&original)
        .zip(size(&modified))
        .map(|(before, after)| after - before)
        .filter(|delta| *delta != 0.0);
    rsx! {
        div { class: "flex flex-shrink-0 flex-col gap-1 px-2 pb-2", "data-testid": "diff-image-info",
            div { class: "flex flex-col gap-1 @[300px]/image-diff:flex-row @[300px]/image-diff:gap-1.5",
                if let Some(side) = original {
                    InfoTile {
                        side,
                        label: has_both.then(before_label),
                        test_ids: [
                            "diff-image-info-before",
                            "diff-image-info-before-dimensions",
                            "diff-image-info-before-size",
                        ],
                    }
                }
                if let Some(side) = modified {
                    InfoTile {
                        side,
                        label: has_both.then(after_label),
                        size_delta,
                        dimensions_changed,
                        test_ids: [
                            "diff-image-info-after",
                            "diff-image-info-after-dimensions",
                            "diff-image-info-after-size",
                        ],
                    }
                }
            }
            if let Some(state) = pixel_diff {
                PixelDiffTile { state }
            }
        }
    }
}

#[component]
fn InfoTile(
    side: Shared<DiffImageSide>,
    label: Option<String>,
    size_delta: Option<f64>,
    #[props(default)] dimensions_changed: bool,
    /// Of the tile, the dimensions and the size.
    test_ids: [&'static str; 3],
) -> Element {
    let dimensions = DecodedSide::of(Some(&side))
        .map(|side| format!("{} x {}", Number::new(side.width), Number::new(side.height)));
    let size = size_of(&side).map(format_bytes);
    let delta = size_delta.map(|delta| {
        let sign = if delta > 0.0 { "+" } else { "-" };
        format!("{sign}{}", format_bytes(delta.abs()))
    });
    let size_text = size.clone().unwrap_or_else(|| t!("not readable"));
    let parts: Vec<String> = [label.clone(), dimensions.clone(), Some(size_text)]
        .into_iter()
        .flatten()
        .collect();
    let dimensions_class = if dimensions_changed {
        "text-modified"
    } else {
        "text-fg-secondary"
    };
    let [tile_id, dimensions_id, size_id] = test_ids;
    rsx! {
        Tooltip {
            label: join_list(language(), ListForm::Short, &parts),
            draw: move |tip: Vec<Attribute>| rsx! {
                div { class: TILE_CLASS, "data-testid": tile_id, ..tip,
                    if let Some(label) = label.clone() {
                        span { class: "order-1 font-medium text-fg-tertiary", {label} }
                    }
                    span { class: "order-2 flex min-w-0 gap-2 @[300px]/image-diff:order-3 @[300px]/image-diff:basis-full",
                        if let Some(dimensions) = dimensions.clone() {
                            span { class: dimensions_class, "data-testid": dimensions_id, {dimensions} }
                        }
                        span { class: "text-fg-muted", "data-testid": size_id,
                            {size.clone().unwrap_or_else(|| t!("Not readable"))}
                        }
                    }
                    if let Some(delta) = delta.clone() {
                        span {
                            class: "order-3 ml-auto rounded-full bg-modified/15 px-1.5 text-[11px] text-modified @[300px]/image-diff:order-2",
                            "data-testid": "diff-image-size-delta",
                            {delta}
                        }
                    }
                }
            },
        }
    }
}

#[component]
fn PixelDiffTile(state: PixelDiffState) -> Element {
    let mut counts = String::new();
    let (status, text) = match state {
        PixelDiffState::Idle => ("idle", t!("Comparing pixels")),
        PixelDiffState::Pending => ("pending", t!("Comparing pixels")),
        PixelDiffState::Settled(PixelDiffOutcome::Failed) => {
            ("failed", t!("Could not compare pixels"))
        }
        PixelDiffState::Settled(PixelDiffOutcome::Done {
            changed_pixels,
            total_pixels,
            ..
        }) => {
            let changed_share = changed_pixels / total_pixels * 100.0;
            counts = t!(
                "{changedCount} of {totalPixels, plural, one {# pixel differs} other {# pixels differ}}",
                changedCount = format_number(language(), changed_pixels),
                totalPixels = total_pixels,
            );
            let text = if changed_pixels == 0.0 {
                t!("No pixel changes")
            } else if changed_share < 0.1 {
                t!("Under 0.1% of pixels changed")
            } else {
                t!(
                    "{percent}% of pixels changed",
                    percent = to_fixed(changed_share, 1)
                )
            };
            ("done", text)
        }
    };
    rsx! {
        Tooltip {
            label: counts,
            draw: move |tip: Vec<Attribute>| rsx! {
                div {
                    class: TILE_CLASS,
                    "data-testid": "diff-image-pixel-stat",
                    "data-status": status,
                    ..tip,
                    span {
                        class: "h-2 w-2 flex-shrink-0 rounded-sm",
                        style: "background-color: {PIXEL_DIFF_COLOR_CSS};",
                        "aria-hidden": "true",
                    }
                    span { class: "text-fg-secondary", {text.clone()} }
                }
            },
        }
    }
}
