//! A table that sorts by its heads, drags its rows, and draws only the rows in view when it is long.

use std::cell::{OnceCell, RefCell};
use std::cmp::Ordering;
use std::rc::Rc;

use dioxus::core::CapturedError;
use dioxus::prelude::*;
use kangentic_i18n::{compare_text, t};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::drag::{DragItemOptions, use_drag_item};
use kangentic_ui_kit::icon::{ARROW_DOWN, ARROW_UP, GRIP_VERTICAL};
use wasm_bindgen::JsCast;
use web_sys::{Element as WebElement, HtmlElement, ScrollToOptions};

use crate::Tooltip;
use crate::faults::Faults;
use crate::layout::virtual_rows::{Scroller, Shown, VirtualRows};
use crate::page::{self, ElementRef, Listener, Resized, SizeWatch, Timeout, use_element_ref};

/// The space at the left and the right of a cell's content, together.
pub const DATA_TABLE_CELL_PADDING_X_PX: u32 = 24;
/// The column with the grips of a table whose rows can be dragged.
pub const DATA_TABLE_GRIP_WIDTH_PX: u32 = 32;

/// How long after the last scroll the table rests.
const SCROLL_RESTS_AFTER_MS: i32 = 150;

/// A function a table is given. It equals its clones, and no other.
pub struct TableFn<Input: ?Sized, Answer>(Rc<dyn Fn(&Input) -> Answer>);

impl<Input: ?Sized, Answer> TableFn<Input, Answer> {
    pub fn new(call: impl Fn(&Input) -> Answer + 'static) -> Self {
        Self(Rc::new(call))
    }

    #[must_use]
    pub fn call(&self, input: &Input) -> Answer {
        (self.0)(input)
    }
}

impl<Input: ?Sized, Answer> Clone for TableFn<Input, Answer> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<Input: ?Sized, Answer> PartialEq for TableFn<Input, Answer> {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ColumnAlign {
    #[default]
    Left,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortDirection {
    Asc,
    Desc,
}

impl SortDirection {
    #[must_use]
    pub const fn reversed(self) -> Self {
        match self {
            Self::Asc => Self::Desc,
            Self::Desc => Self::Asc,
        }
    }
}

/// What a column sorts a row by.
#[derive(Debug, Clone, PartialEq)]
pub enum SortValue {
    Number(f64),
    Text(String),
}

impl SortValue {
    fn compare(&self, other: &Self) -> Ordering {
        match (self, other) {
            (Self::Text(left), Self::Text(right)) => compare_text(left, right),
            // The original's order is not defined for a value that is not a number. Here it is last.
            (Self::Number(left), Self::Number(right)) => left
                .partial_cmp(right)
                .unwrap_or_else(|| left.is_nan().cmp(&right.is_nan())),
            (Self::Number(_), Self::Text(_)) => Ordering::Less,
            (Self::Text(_), Self::Number(_)) => Ordering::Greater,
        }
    }
}

/// One column the table is sorted by. The first of a list counts most.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SortLevel {
    pub key: &'static str,
    pub direction: SortDirection,
}

/// What sorting has to know of a column.
pub struct SortableColumn<Row: 'static> {
    pub key: &'static str,
    pub align: ColumnAlign,
    /// `None` for a row with no value, which is last in both directions. Without this it does not sort.
    pub sort_value: Option<TableFn<Row, Option<SortValue>>>,
    /// The first click's direction. Unless told, a column at the right starts with the highest.
    pub initial_sort_direction: Option<SortDirection>,
}

pub struct DataTableColumn<Row: 'static> {
    pub key: &'static str,
    pub label: String,
    pub align: ColumnAlign,
    /// A class, such as `w-[40%]`.
    pub width: &'static str,
    /// A measured width.
    pub width_px: Option<f64>,
    pub sort_value: Option<TableFn<Row, Option<SortValue>>>,
    pub initial_sort_direction: Option<SortDirection>,
    pub render: TableFn<Row, Element>,
    /// Draws the head from all rows, in place of the label.
    pub header_render: Option<TableFn<[Row], Element>>,
    pub header_tip: Option<String>,
}

impl<Row: 'static> DataTableColumn<Row> {
    pub fn new(
        key: &'static str,
        label: impl Into<String>,
        render: impl Fn(&Row) -> Element + 'static,
    ) -> Self {
        Self {
            key,
            label: label.into(),
            align: ColumnAlign::default(),
            width: "",
            width_px: None,
            sort_value: None,
            initial_sort_direction: None,
            render: TableFn::new(render),
            header_render: None,
            header_tip: None,
        }
    }

    #[must_use]
    pub fn sortable(&self) -> SortableColumn<Row> {
        SortableColumn {
            key: self.key,
            align: self.align,
            sort_value: self.sort_value.clone(),
            initial_sort_direction: self.initial_sort_direction,
        }
    }
}

impl<Row: 'static> Clone for DataTableColumn<Row> {
    fn clone(&self) -> Self {
        Self {
            key: self.key,
            label: self.label.clone(),
            align: self.align,
            width: self.width,
            width_px: self.width_px,
            sort_value: self.sort_value.clone(),
            initial_sort_direction: self.initial_sort_direction,
            render: self.render.clone(),
            header_render: self.header_render.clone(),
            header_tip: self.header_tip.clone(),
        }
    }
}

impl<Row: 'static> PartialEq for DataTableColumn<Row> {
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key
            && self.label == other.label
            && self.align == other.align
            && self.width == other.width
            && self.width_px == other.width_px
            && self.sort_value == other.sort_value
            && self.initial_sort_direction == other.initial_sort_direction
            && self.render == other.render
            && self.header_render == other.header_render
            && self.header_tip == other.header_tip
    }
}

/// A head over several columns.
#[derive(Debug, Clone, PartialEq)]
pub struct DataTableColumnGroup {
    /// Empty for columns that are in no group.
    pub label: String,
    pub span: usize,
    pub icon: Option<Element>,
}

/// The class and the style of a column's cells.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ColumnCellProps {
    pub class: String,
    pub style: Option<String>,
}

fn width_style(width_px: Option<f64>) -> Option<String> {
    width_px.map(|width| format!("width:{width}px"))
}

#[must_use]
pub fn column_cell_props<Row>(column: &DataTableColumn<Row>) -> ColumnCellProps {
    let align = if column.align == ColumnAlign::Right {
        "text-right"
    } else {
        ""
    };
    ColumnCellProps {
        class: format!("px-3 py-2.5 overflow-hidden {} {align}", column.width),
        style: width_style(column.width_px),
    }
}

/// The line of a head's tooltip that says how to sort by a second column.
#[must_use]
pub fn sort_hint() -> String {
    t!("Shift+Click adds a secondary sort")
}

/// The arrow of a column the table is sorted by, and its place when there are more.
#[component]
pub fn SortIndicator(
    sorts: Vec<SortLevel>,
    /// The place of the column in `sorts`.
    sort_index: Option<usize>,
) -> Element {
    let level = sort_index.and_then(|index| Some((index, *sorts.get(index)?)));
    rsx! {
        span { class: "w-3 h-3 flex items-center justify-center",
            if let Some((_, level)) = level {
                Icon {
                    icon: if level.direction == SortDirection::Asc { ARROW_UP } else { ARROW_DOWN },
                    size: 12.0,
                    class: "text-accent-fg",
                }
            }
        }
        if let Some((index, _)) = level.filter(|_| sorts.len() > 1) {
            span {
                class: "text-[11px] text-accent-fg tabular-nums",
                "data-testid": "sort-priority",
                "{index + 1}"
            }
        }
    }
}

/// `aria-sort` of a head: the direction when the table is sorted by it first.
#[must_use]
pub fn sort_state_of(primary_direction: Option<SortDirection>) -> Option<&'static str> {
    primary_direction.map(|direction| match direction {
        SortDirection::Asc => "ascending",
        SortDirection::Desc => "descending",
    })
}

/// What the table is sorted by after a click on a head.
///
/// A click sorts by this column alone, first in its own direction, then in the other, then not at all.
/// With Shift it adds the column, or turns its direction around.
#[must_use]
pub fn compute_next_sorts<Row>(
    sorts: &[SortLevel],
    column: &SortableColumn<Row>,
    shift_key: bool,
) -> Vec<SortLevel> {
    let direction =
        column
            .initial_sort_direction
            .unwrap_or(if column.align == ColumnAlign::Right {
                SortDirection::Desc
            } else {
                SortDirection::Asc
            });
    let first = SortLevel {
        key: column.key,
        direction,
    };
    let existing = sorts.iter().position(|level| level.key == column.key);
    if shift_key && !sorts.is_empty() {
        let mut next = sorts.to_vec();
        match existing.and_then(|index| next.get_mut(index)) {
            Some(level) => level.direction = level.direction.reversed(),
            None => next.push(first),
        }
        return next;
    }
    match sorts {
        [only] if only.key == column.key && only.direction == direction => vec![SortLevel {
            direction: direction.reversed(),
            ..first
        }],
        [only] if only.key == column.key => Vec::new(),
        _ => vec![first],
    }
}

/// The rows in order. Rows that are the same in every level keep the order they had.
#[must_use]
pub fn sort_rows<Row: Clone>(
    data: &[Row],
    sorts: &[SortLevel],
    columns: &[SortableColumn<Row>],
) -> Vec<Row> {
    let levels: Vec<(SortDirection, &TableFn<Row, Option<SortValue>>)> = sorts
        .iter()
        .filter_map(|level| {
            let column = columns.iter().find(|column| column.key == level.key)?;
            Some((level.direction, column.sort_value.as_ref()?))
        })
        .collect();
    if levels.is_empty() {
        return data.to_vec();
    }
    // A row is asked once for what a level sorts by, and never for a level that decides nothing.
    let mut rows: Vec<(&Row, Vec<OnceCell<Option<SortValue>>>)> = data
        .iter()
        .map(|row| (row, vec![OnceCell::new(); levels.len()]))
        .collect();
    let compare = |left: &(&Row, Vec<OnceCell<_>>), right: &(&Row, Vec<OnceCell<_>>)| {
        let values = left.1.iter().zip(&right.1);
        let by_level = levels
            .iter()
            .zip(values)
            .map(|((direction, value), values)| {
                let left = values.0.get_or_init(|| value.call(left.0));
                let right = values.1.get_or_init(|| value.call(right.0));
                match (left, right) {
                    (None, None) => Ordering::Equal,
                    (None, Some(_)) => Ordering::Greater,
                    (Some(_), None) => Ordering::Less,
                    (Some(left), Some(right)) => match direction {
                        SortDirection::Asc => left.compare(right),
                        SortDirection::Desc => left.compare(right).reverse(),
                    },
                }
            });
        by_level
            .into_iter()
            .find(|order| order.is_ne())
            .unwrap_or(Ordering::Equal)
    };
    rows.sort_by(compare);
    rows.into_iter().map(|(row, _)| row.clone()).collect()
}

/// The element a long table scrolls in.
struct PageScroller(WebElement, Faults);

impl PageScroller {
    fn outer(&self) -> f64 {
        f64::from(self.0.client_height())
    }

    fn offset(&self) -> f64 {
        page::scroll_offset(&self.0, "scrollTop")
    }
}

impl Scroller for PageScroller {
    fn max_offset(&self) -> f64 {
        f64::from(self.0.scroll_height() - self.0.client_height())
    }

    fn scroll_to(&self, offset: f64) {
        let options = ScrollToOptions::new();
        options.set_top(offset);
        self.0.scroll_to_with_scroll_to_options(&options);
    }

    fn height_unknown(&self) {
        self.1.tell("virtual_list", "height_unknown");
    }
}

/// Its height in the layout, whatever a dialog that opens around it is scaled to.
fn row_height(row: &WebElement) -> f64 {
    let row = row.dyn_ref::<HtmlElement>();
    row.map_or(0.0, |row| f64::from(row.offset_height()))
}

/// The rows among the elements that changed, by their place, and how high each is now.
fn changed_rows(changed: &[Resized]) -> Vec<(usize, f64)> {
    let row = |changed: &Resized| {
        let index = changed.element.get_attribute("data-index")?.parse().ok()?;
        // One that has just left the page says 0.
        changed
            .element
            .is_connected()
            .then_some((index, changed.height.round()))
    };
    changed.iter().filter_map(row).collect()
}

/// The rows in view of a table, and what in the page changes them.
#[derive(Clone)]
struct RowsInView {
    rows: Rc<RefCell<VirtualRows>>,
    scroller: ElementRef,
    watch: Rc<RefCell<Option<(Listener, SizeWatch)>>>,
    redraw: Signal<u32>,
    faults: Faults,
}

fn use_rows_in_view() -> RowsInView {
    let scroller = use_element_ref();
    let redraw = use_signal(|| 0);
    let view = use_hook(|| RowsInView {
        rows: Rc::default(),
        scroller,
        watch: Rc::default(),
        redraw,
        faults: Faults::here(),
    });
    // What listens has the rows in it, and the rows have what listens. Neither goes by itself.
    use_drop({
        let watch = Rc::clone(&view.watch);
        move || drop(watch.take())
    });
    view
}

impl RowsInView {
    /// Tells the rows about the page, and draws again when that changes them.
    fn tell(&self, news: impl FnOnce(&mut VirtualRows, &PageScroller) -> bool) {
        let Some(element) = self.scroller.get() else {
            return;
        };
        let scroller = PageScroller(element, self.faults.clone());
        let is_new = news(&mut self.rows.borrow_mut(), &scroller);
        if is_new {
            let mut redraw = self.redraw;
            redraw += 1;
        }
    }

    /// The element that scrolls is in the page.
    fn attach(&self, event: &MountedEvent) {
        self.scroller.keep(event);
        let Some(element) = self.scroller.get() else {
            return;
        };
        let scroll = Listener::bubble(&element, "scroll", {
            let view = self.clone();
            let rest = RefCell::new(None);
            move |_| {
                view.tell(|rows, scroller| rows.scrolled(scroller.offset(), true, scroller));
                let view = view.clone();
                let timer = Timeout::new(SCROLL_RESTS_AFTER_MS, move || {
                    view.tell(|rows, scroller| rows.scrolled(scroller.offset(), false, scroller));
                });
                // Each scroll calls the timer of the one before off.
                drop(rest.replace(timer));
            }
        });
        let sizes = SizeWatch::of_each({
            let view = self.clone();
            move |changed| {
                view.tell(|rows, scroller| {
                    let is_new = rows.resize_outer(scroller.outer());
                    rows.measured(&changed_rows(&changed), scroller) || is_new
                });
            }
        });
        if let Some(sizes) = &sizes {
            sizes.watch(&element);
        }
        *self.watch.borrow_mut() = sizes.map(|sizes| (scroll, sizes));
        self.tell(|rows, scroller| rows.attach(scroller.outer(), scroller));
    }

    /// A row is in the page.
    fn mounted(&self, index: usize, event: &MountedEvent) {
        let Some(row) = page::mounted(event) else {
            return;
        };
        if let Some((_, sizes)) = &*self.watch.borrow() {
            sizes.watch(&row);
        }
        self.tell(|rows, scroller| rows.mounted(index, row_height(&row), scroller));
    }
}

/// What a row does and how it looks. Each row has the same.
struct RowProps<Row: 'static> {
    onclick: Option<EventHandler<Row>>,
    ondoubleclick: Option<EventHandler<Row>>,
    oncontextmenu: Option<EventHandler<(Row, MouseEvent)>>,
    test_id: Option<String>,
}

impl<Row: 'static> Clone for RowProps<Row> {
    fn clone(&self) -> Self {
        Self {
            onclick: self.onclick,
            ondoubleclick: self.ondoubleclick,
            oncontextmenu: self.oncontextmenu,
            test_id: self.test_id.clone(),
        }
    }
}

impl<Row: 'static> PartialEq for RowProps<Row> {
    fn eq(&self, other: &Self) -> bool {
        self.onclick == other.onclick
            && self.ondoubleclick == other.ondoubleclick
            && self.oncontextmenu == other.oncontextmenu
            && self.test_id == other.test_id
    }
}

impl<Row: Clone + 'static> RowProps<Row> {
    fn class(&self) -> &'static str {
        if self.onclick.is_some() || self.ondoubleclick.is_some() {
            "border-b border-edge/30 transition-colors even:bg-surface/20 hover:bg-surface-hover/30 cursor-pointer select-none"
        } else {
            "border-b border-edge/30 transition-colors even:bg-surface/20 "
        }
    }

    fn click(&self, row: &Row) {
        if let Some(onclick) = self.onclick {
            onclick.call(row.clone());
        }
    }

    fn double_click(&self, row: &Row) {
        if let Some(ondoubleclick) = self.ondoubleclick {
            ondoubleclick.call(row.clone());
        }
    }

    fn context_menu(&self, row: &Row, event: MouseEvent) {
        if let Some(oncontextmenu) = self.oncontextmenu {
            event.prevent_default();
            oncontextmenu.call((row.clone(), event));
        }
    }
}

fn cells<Row>(columns: &[DataTableColumn<Row>], row: &Row) -> Element {
    let cells = columns.iter().map(|column| {
        let props = column_cell_props(column);
        let content = column.render.call(row);
        rsx! {
            td { class: props.class, style: props.style, {content} }
        }
    });
    rsx! {
        {cells}
    }
}

/// A row with a grip.
#[component]
fn SortableRow<Row: Clone + PartialEq + 'static>(
    row: Row,
    row_id: String,
    columns: ReadSignal<Vec<DataTableColumn<Row>>>,
    props: RowProps<Row>,
) -> Element {
    let item = use_drag_item(DragItemOptions::sortable(row_id.as_str()));
    let handle = item.handle();
    let content = cells(&columns.read(), &row);
    let row = Rc::new(row);
    rsx! {
        tr {
            opacity: if item.is_dragging() { "0.4" } else { "1" },
            position: "relative",
            z_index: if item.is_dragging() { "10" },
            class: props.class(),
            onclick: {
                let (props, row) = (props.clone(), row.clone());
                move |_| props.click(&row)
            },
            ondoubleclick: {
                let (props, row) = (props.clone(), row.clone());
                move |_| props.double_click(&row)
            },
            oncontextmenu: {
                let props = props.clone();
                move |event| props.context_menu(&row, event)
            },
            "data-testid": props.test_id.clone(),
            "data-row-id": row_id,
            ..item.node(),
            // The keyboard starts a drag here and not on the row, which only opens.
            td { class: "px-1 py-2.5", width: "{DATA_TABLE_GRIP_WIDTH_PX}px",
                Tooltip {
                    label: t!("Drag to reorder"),
                    draw: move |tip: Vec<Attribute>| rsx! {
                        div {
                            class: "flex items-center justify-center text-fg-disabled hover:text-fg-muted cursor-grab active:cursor-grabbing",
                            "aria-label": t!("Drag to reorder"),
                            "data-testid": "row-drag-handle",
                            "data-no-dismiss": "true",
                            ..handle.clone(),
                            ..tip,
                            Icon { icon: GRIP_VERTICAL, size: 14.0 }
                        }
                    },
                }
            }
            {content}
        }
    }
}

/// The heads over groups of columns.
fn group_row(groups: &[DataTableColumnGroup], has_grips: bool) -> Element {
    let heads = groups.iter().map(|group| {
        let label = (!group.label.is_empty()).then(|| {
            let (icon, label) = (group.icon.clone(), group.label.clone());
            rsx! {
                span { class: "flex items-center gap-1.5 text-[11px] font-semibold uppercase tracking-wider text-fg-faint",
                    {icon}
                    {label}
                }
            }
        });
        rsx! {
            th {
                colspan: "{group.span}",
                class: "px-3 pt-2 pb-1 text-left align-bottom",
                {label}
            }
        }
    });
    rsx! {
        tr { class: "bg-surface-raised",
            if has_grips {
                th { width: "{DATA_TABLE_GRIP_WIDTH_PX}px" }
            }
            {heads}
        }
    }
}

/// The widths of the columns. A table takes them from its first row, and the groups have none.
fn column_widths<Row>(columns: &[DataTableColumn<Row>], has_grips: bool) -> Element {
    let widths = columns.iter().map(|column| {
        let class = (!column.width.is_empty()).then_some(column.width);
        rsx! {
            col { class, style: width_style(column.width_px) }
        }
    });
    rsx! {
        colgroup {
            if has_grips {
                col { width: "{DATA_TABLE_GRIP_WIDTH_PX}px" }
            }
            {widths}
        }
    }
}

#[component]
pub fn DataTable<Row: Clone + PartialEq + 'static>(
    columns: ReadSignal<Vec<DataTableColumn<Row>>>,
    /// Heads over the heads. Their spans have to add up to the number of columns.
    column_groups: Option<Vec<DataTableColumnGroup>>,
    data: ReadSignal<Vec<Row>>,
    row_key: TableFn<Row, String>,
    onrowclick: Option<EventHandler<Row>>,
    onrowdoubleclick: Option<EventHandler<Row>>,
    onrowcontextmenu: Option<EventHandler<(Row, MouseEvent)>>,
    default_sort_key: Option<&'static str>,
    #[props(default = SortDirection::Desc)] default_sort_direction: SortDirection,
    #[props(into)] empty_message: Option<String>,
    #[props(into)] row_test_id: Option<String>,
    /// Draws only the rows in view.
    #[props(default)]
    virtualized: bool,
    /// Rows have a grip. The table then needs a `DragArea` and a `SortableList` around it.
    #[props(default)]
    sortable_enabled: bool,
    /// The column it is sorted by first, after a click on a head.
    onsortchange: Option<EventHandler<Option<&'static str>>>,
    min_table_width: Option<f64>,
) -> Element {
    let mut sorts = use_signal(|| {
        let level = default_sort_key.map(|key| SortLevel {
            key,
            direction: default_sort_direction,
        });
        Vec::from_iter(level)
    });
    let sorted = use_memo(move || {
        let columns: Vec<_> = columns
            .read()
            .iter()
            .map(DataTableColumn::sortable)
            .collect();
        sort_rows(&data.read(), &sorts.read(), &columns)
    });
    let view = use_rows_in_view();
    // Read here, so the table is drawn again when other rows are in view.
    let draws = (view.redraw)();
    let count = sorted.read().len();
    let shown = virtualized
        .then(|| view.rows.borrow_mut().draw(count))
        .flatten();
    use_effect({
        let view = view.clone();
        use_reactive!(|(shown, draws)| {
            let _ = (shown, draws);
            if virtualized {
                view.tell(|rows, scroller| rows.drawn(scroller));
            }
        })
    });

    let sort_by = use_callback(move |(index, shift_key): (usize, bool)| {
        let column = columns.read().get(index).map(DataTableColumn::sortable);
        if let Some(column) = column.filter(|column| column.sort_value.is_some()) {
            let next = compute_next_sorts(&sorts.read(), &column, shift_key);
            let primary = next.first().map(|level| level.key);
            sorts.set(next);
            if let Some(onsortchange) = onsortchange {
                onsortchange.call(primary);
            }
        }
    });

    let column_list = columns.read();
    let covered = column_groups
        .as_ref()
        .map(|groups| groups.iter().map(|group| group.span).sum::<usize>());
    if let Some(covered) = covered.filter(|covered| *covered != column_list.len()) {
        return Err(CapturedError::from_display(format!(
            "DataTable columnGroups cover {covered} columns but there are {}",
            column_list.len()
        ))
        .into());
    }
    let widths = column_groups
        .is_some()
        .then(|| column_widths(&column_list, sortable_enabled));
    let groups = column_groups.map(|groups| group_row(&groups, sortable_enabled));

    let heads = column_list.iter().enumerate().map(|(index, column)| {
        let is_sortable = column.sort_value.is_some();
        let sorts = sorts.read();
        let sort_index = sorts.iter().position(|level| level.key == column.key);
        let is_right = column.align == ColumnAlign::Right;
        let hint = is_sortable.then(sort_hint);
        let tip = [column.header_tip.clone().filter(|tip| !tip.is_empty()), hint];
        let tip = tip.into_iter().flatten().collect::<Vec<_>>().join("\n");
        let class = [
            "px-3 py-2 text-[11px] font-semibold uppercase tracking-wider text-fg-faint select-none transition-colors",
            column.width,
            if is_right { "text-right" } else { "text-left" },
            if is_sortable { "cursor-pointer hover:text-fg-muted" } else { "" },
        ]
        .join(" ");
        let state = sort_state_of(
            sorts
                .first()
                .filter(|_| is_sortable && sort_index == Some(0))
                .map(|level| level.direction),
        );
        let content = match &column.header_render {
            Some(render) => render.call(&sorted.read()),
            None => rsx! {
                span {
                    class: "inline-flex items-center gap-1",
                    class: if is_right { "flex-row-reverse" },
                    {column.label.clone()}
                    if is_sortable {
                        SortIndicator { sorts: sorts.clone(), sort_index }
                    }
                }
            },
        };
        let (key, style) = (column.key, width_style(column.width_px));
        rsx! {
            Tooltip {
                key: "{key}-{index}",
                label: tip,
                draw: move |tip: Vec<Attribute>| rsx! {
                    th {
                        class: class.clone(),
                        style: style.clone(),
                        onclick: move |event| sort_by.call((index, event.modifiers().shift())),
                        "data-column-key": key,
                        "aria-sort": state,
                        ..tip,
                        {content.clone()}
                    }
                },
            }
        }
    });

    let props = RowProps {
        onclick: onrowclick,
        ondoubleclick: onrowdoubleclick,
        oncontextmenu: onrowcontextmenu,
        test_id: row_test_id,
    };
    let span = column_list.len() + usize::from(sortable_enabled);
    let rows = sorted.read();
    let (first, drawn) = match shown {
        Some(Shown { first, last, .. }) => (first, rows.get(first..=last).unwrap_or_default()),
        None if virtualized => (0, &rows[..0]),
        None => (0, &rows[..]),
    };
    let body = drawn.iter().enumerate().map(|(place, row)| {
        let index = first + place;
        let id = row_key.call(row);
        let row = row.clone();
        let props = props.clone();
        if sortable_enabled {
            return rsx! {
                SortableRow { key: "{id}", row, row_id: id, columns, props }
            };
        }
        let content = cells(&column_list, &row);
        let row = Rc::new(row);
        let view = view.clone();
        rsx! {
            tr {
                key: "{id}",
                "data-index": if virtualized { index.to_string() },
                onmounted: move |event| {
                    if virtualized {
                        view.mounted(index, &event);
                    }
                },
                class: props.class(),
                onclick: {
                    let (props, row) = (props.clone(), row.clone());
                    move |_| props.click(&row)
                },
                ondoubleclick: {
                    let (props, row) = (props.clone(), row.clone());
                    move |_| props.double_click(&row)
                },
                oncontextmenu: {
                    let props = props.clone();
                    move |event| props.context_menu(&row, event)
                },
                "data-testid": props.test_id.clone(),
                "data-row-id": id,
                {content}
            }
        }
    });
    let empty_message = rows
        .is_empty()
        .then(|| empty_message.unwrap_or_else(|| t!("No data")));
    let attach = view.clone();
    rsx! {
        div {
            onmounted: move |event| {
                if virtualized {
                    attach.attach(&event);
                }
            },
            class: "flex-1 min-h-0 overflow-auto",
            table {
                class: "w-full table-fixed text-sm",
                style: min_table_width.map(|width| format!("min-width:{width}px")),
                {widths}
                thead { class: "sticky top-0 z-10",
                    {groups}
                    tr { class: "border-b-2 border-edge bg-surface-raised",
                        if sortable_enabled {
                            th { width: "{DATA_TABLE_GRIP_WIDTH_PX}px" }
                        }
                        {heads}
                    }
                }
                tbody {
                    // They stand for the rows above and below that are not drawn.
                    if let Some(shown) = shown.filter(|shown| shown.before > 0.0) {
                        tr {
                            td { colspan: "{span}", style: "height:{shown.before}px;padding:0" }
                        }
                    }
                    {body}
                    if let Some(shown) = shown {
                        tr {
                            td { colspan: "{span}", style: "height:{shown.after}px;padding:0" }
                        }
                    }
                    if let Some(empty_message) = empty_message {
                        tr {
                            td { colspan: "{span}", class: "px-3 py-8 text-center text-fg-disabled text-sm",
                                {empty_message}
                            }
                        }
                    }
                }
            }
        }
    }
}
