//! How wide the columns of the backlog are, and how many of a row's labels fit in one line.

use indexmap::IndexMap;
use kangentic_ui_common::backlog::priority_badge::PRIORITY_PILL_CHROME_PX;
use kangentic_ui_common::backlog::priority_meter::priority_meter_width;
use kangentic_ui_common::badges::pill::{PILL_SM_MIN_WIDTH_PX, PILL_SM_PADDING_X_PX};
use kangentic_ui_common::layout::data_table::DATA_TABLE_CELL_PADDING_X_PX;
use kangentic_ui_utils_text::look::text_measure::{
    TextMeasurer, body_font_family, measure_text_width,
};

pub const CELL_PADDING_PX: f64 = DATA_TABLE_CELL_PADDING_X_PX as f64;
/// The place of a head's sort arrow, and the gap before it.
pub const SORT_SLOT_PX: f64 = 16.0;
/// Room between the longest date and the row's menu button.
pub const DATE_BREATHING_PX: f64 = 8.0;

/// A head's text: 11px, semibold, in capitals, with 0.05em between the letters.
#[must_use]
pub fn header_label_width(label: &str, measurer: &dyn TextMeasurer) -> f64 {
    let font = format!("600 11px {}", body_font_family(measurer));
    measure_text_width(measurer, &label.to_uppercase(), &font, 11.0 * 0.05)
}

/// The Priority column: as wide as its head or its pill. As in the original it is the pill's width at a pixel
/// ratio of 1, also where the bars are drawn a little wider.
#[must_use]
pub fn priority_column_width_px(
    header_label: &str,
    level_count: usize,
    measurer: &dyn TextMeasurer,
) -> f64 {
    let header = header_label_width(header_label, measurer) + SORT_SLOT_PX;
    let pill = priority_meter_width(level_count, 1.0) + PRIORITY_PILL_CHROME_PX;
    (header.max(pill) + CELL_PADDING_PX).ceil()
}

/// The Updated column: as wide as its head or the widest of these dates.
#[must_use]
pub fn updated_column_width_px(
    header_label: &str,
    date_samples: &[String],
    measurer: &dyn TextMeasurer,
) -> f64 {
    let font = format!("12px {}", body_font_family(measurer));
    let widths = date_samples
        .iter()
        .map(|sample| measure_text_width(measurer, sample, &font, 0.0));
    let widest_date = widths.fold(0.0, f64::max);
    let header = header_label_width(header_label, measurer) + SORT_SLOT_PX;
    (header.max(widest_date + DATE_BREATHING_PX) + CELL_PADDING_PX).ceil()
}

/// The Labels column. Two labels of about 100px and a "+N" fit in it.
pub const LABELS_WIDTH_PX: f64 = 260.0;
pub const LABELS_CONTENT_PX: f64 = LABELS_WIDTH_PX - CELL_PADDING_PX;
pub const LABEL_PILL_GAP_PX: f64 = 4.0;
/// Both sides together.
pub const LABEL_PILL_PADDING_PX: f64 = PILL_SM_PADDING_X_PX * 2.0;
pub const LABEL_PILL_MIN_PX: f64 = PILL_SM_MIN_WIDTH_PX;
/// The border of a label with a color, both sides together.
pub const LABEL_PILL_BORDER_PX: f64 = 2.0;

/// A label's pill. One with a color has a heavier text and a border.
#[must_use]
pub fn label_pill_width_px(
    text: &str,
    colored: bool,
    measurer: &dyn TextMeasurer,
    font_family: &str,
) -> f64 {
    let weight = if colored { "500 " } else { "" };
    let border = if colored { LABEL_PILL_BORDER_PX } else { 0.0 };
    let text = measure_text_width(measurer, text, &format!("{weight}12px {font_family}"), 0.0);
    LABEL_PILL_MIN_PX
        .max(text + LABEL_PILL_PADDING_PX + border)
        .ceil()
}

/// How many labels, from the first, fit in one line together with the "+N" for the others. At least one, when
/// there are any.
#[must_use]
pub fn fit_labels(
    pill_widths: &[f64],
    available_px: f64,
    chip_width_px: impl Fn(usize) -> f64,
) -> usize {
    let mut total = 0.0;
    for (place, width) in pill_widths.iter().enumerate() {
        total += width + if place > 0 { LABEL_PILL_GAP_PX } else { 0.0 };
    }
    if total <= available_px {
        return pill_widths.len();
    }
    let mut used = 0.0;
    let mut shown = 0;
    for width in pill_widths {
        let next = used + if shown > 0 { LABEL_PILL_GAP_PX } else { 0.0 } + width;
        let hidden_after = pill_widths.len() - (shown + 1);
        let reserve = if hidden_after > 0 {
            LABEL_PILL_GAP_PX + chip_width_px(hidden_after)
        } else {
            0.0
        };
        if next + reserve > available_px {
            break;
        }
        used = next;
        shown += 1;
    }
    shown.max(pill_widths.len().min(1))
}

/// How a row's labels stand in one line.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LabelLayout {
    pub shown_count: usize,
    /// The first one is wider than its room, and ends in an ellipsis.
    pub first_truncates: bool,
}

#[must_use]
pub fn layout_labels(
    labels: &[String],
    label_colors: &IndexMap<String, String>,
    measurer: &dyn TextMeasurer,
    font_family: &str,
    available_px: f64,
) -> LabelLayout {
    let is_colored = |label: &String| {
        label_colors
            .get(label)
            .is_some_and(|color| !color.is_empty())
    };
    let widths: Vec<f64> = labels
        .iter()
        .map(|label| label_pill_width_px(label, is_colored(label), measurer, font_family))
        .collect();
    let chip_width =
        |hidden: usize| label_pill_width_px(&format!("+{hidden}"), false, measurer, font_family);
    let shown_count = fit_labels(&widths, available_px, chip_width);
    let hidden_count = labels.len() - shown_count;
    let chip = if hidden_count > 0 {
        LABEL_PILL_GAP_PX + chip_width(hidden_count)
    } else {
        0.0
    };
    LabelLayout {
        shown_count,
        first_truncates: widths
            .first()
            .is_some_and(|first| *first > available_px - chip),
    }
}
