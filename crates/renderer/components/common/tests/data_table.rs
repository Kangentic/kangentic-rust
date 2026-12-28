//! The rows a long table draws beside what `@tanstack/virtual-core` draws, and the cases of
//! `tests/unit/data-table-sort.test.ts` and `tests/unit/data-table-colgroup.test.ts`.

#![expect(
    clippy::expect_used,
    reason = "a case that does not read as expected fails its test"
)]

mod pieces;

use std::cell::{Cell, RefCell};

use dioxus::prelude::*;
use kangentic_port_fixtures::load;
use kangentic_ui_common::data_table::{
    ColumnAlign, DATA_TABLE_GRIP_WIDTH_PX, DataTable, DataTableColumn, DataTableColumnGroup,
    SortDirection, SortLevel, SortValue, SortableColumn, TableFn, compute_next_sorts, sort_rows,
    sort_state_of,
};
use kangentic_ui_common::virtual_rows::{Scroller, Shown, VirtualRows};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use SortDirection::{Asc, Desc};

/// An element that is as high as a step says, and keeps where it was scrolled to.
#[derive(Default)]
struct FakeScroller {
    max: Cell<f64>,
    wrote: RefCell<Vec<f64>>,
}

impl Scroller for FakeScroller {
    fn max_offset(&self) -> f64 {
        self.max.get()
    }

    fn scroll_to(&self, offset: f64) {
        self.wrote.borrow_mut().push(offset);
    }
}

#[derive(Serialize)]
struct ShownRows {
    first: usize,
    last: usize,
    before: f64,
    after: f64,
}

impl From<Shown> for ShownRows {
    fn from(shown: Shown) -> Self {
        Self {
            first: shown.first,
            last: shown.last,
            before: shown.before,
            after: shown.after,
        }
    }
}

/// What the table did after a step.
#[derive(Serialize)]
struct Done {
    wrote: Vec<f64>,
    shown: Option<ShownRows>,
    /// Whether it asked to be drawn again.
    redraws: bool,
}

fn read<Part: for<'part> Deserialize<'part>>(step: &Value, index: usize) -> Part {
    let part = step.get(index).cloned().expect("a part of a step");
    serde_json::from_value(part).expect("a part as the recorder writes it")
}

#[test]
fn a_long_table_draws_and_scrolls_as_the_original_does() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "virtual-rows") {
        let mut outer: f64 = case.argument(0);
        let mut rows = VirtualRows::default();
        let scroller = FakeScroller::default();
        let mut is_attached = false;
        let steps: Vec<Value> = case.argument(1);
        let done: Vec<Done> = steps
            .iter()
            .map(|step| {
                let set_max = |index| scroller.max.set(read(step, index));
                let mut shown = None;
                let redraws = match read::<String>(step, 0).as_str() {
                    "draw" => {
                        set_max(2);
                        shown = rows.draw(read(step, 1)).map(ShownRows::from);
                        let is_new = !is_attached && rows.attach(outer, &scroller);
                        is_attached = true;
                        rows.drawn(&scroller) || is_new
                    }
                    "mount" => {
                        set_max(3);
                        rows.mounted(read(step, 1), read(step, 2), &scroller)
                    }
                    "measure" => {
                        set_max(2);
                        rows.measured(&read::<Vec<(usize, f64)>>(step, 1), &scroller)
                    }
                    "outer" => {
                        outer = read(step, 1);
                        rows.resize_outer(outer)
                    }
                    kind => {
                        set_max(2);
                        rows.scrolled(read(step, 1), kind == "scroll", &scroller)
                    }
                };
                Done {
                    wrote: scroller.wrote.take(),
                    shown,
                    redraws,
                }
            })
            .collect();
        case.assert_returns(&done);
    }
}

#[derive(Debug, Clone, PartialEq)]
struct Row {
    id: &'static str,
    name: &'static str,
    amount: Option<f64>,
}

const fn row(id: &'static str, name: &'static str, amount: Option<f64>) -> Row {
    Row { id, name, amount }
}

fn sortable(
    key: &'static str,
    align: ColumnAlign,
    value: impl Fn(&Row) -> Option<SortValue> + 'static,
) -> SortableColumn<Row> {
    SortableColumn {
        key,
        align,
        sort_value: Some(TableFn::new(value)),
        initial_sort_direction: None,
    }
}

fn name() -> SortableColumn<Row> {
    let value = |row: &Row| Some(SortValue::Text(row.name.to_owned()));
    sortable("name", ColumnAlign::Left, value)
}

fn amount() -> SortableColumn<Row> {
    let value = |row: &Row| row.amount.map(SortValue::Number);
    sortable("amount", ColumnAlign::Right, value)
}

fn unsortable() -> SortableColumn<Row> {
    SortableColumn {
        sort_value: None,
        ..sortable("id", ColumnAlign::Left, |_| None)
    }
}

const fn level(key: &'static str, direction: SortDirection) -> SortLevel {
    SortLevel { key, direction }
}

#[test]
fn a_click_on_a_head_sorts_by_it_and_then_clears() {
    let next = |sorts: &[SortLevel], column: &SortableColumn<Row>| {
        compute_next_sorts(sorts, column, false)
    };
    assert_eq!(next(&[], &name()), [level("name", Asc)]);
    assert_eq!(next(&[], &amount()), [level("amount", Desc)]);
    assert_eq!(
        next(&[level("amount", Desc)], &amount()),
        [level("amount", Asc)]
    );
    assert_eq!(next(&[level("amount", Asc)], &amount()), []);
    assert_eq!(
        next(&[level("amount", Desc)], &name()),
        [level("name", Asc)]
    );
    let both = [level("amount", Desc), level("name", Asc)];
    assert_eq!(next(&both, &name()), [level("name", Asc)]);

    let updated = SortableColumn {
        key: "updated",
        initial_sort_direction: Some(Desc),
        ..name()
    };
    assert_eq!(next(&[], &updated), [level("updated", Desc)]);
    assert_eq!(
        next(&[level("updated", Desc)], &updated),
        [level("updated", Asc)]
    );
    assert_eq!(next(&[level("updated", Asc)], &updated), []);
}

#[test]
fn a_click_with_shift_adds_a_level_or_turns_it_around() {
    let next =
        |sorts: &[SortLevel], column: &SortableColumn<Row>| compute_next_sorts(sorts, column, true);
    assert_eq!(next(&[], &amount()), [level("amount", Desc)]);
    let by_amount = [level("amount", Desc)];
    assert_eq!(
        next(&by_amount, &name()),
        [level("amount", Desc), level("name", Asc)]
    );
    assert_eq!(next(&by_amount, &amount()), [level("amount", Asc)]);
    let both = [level("amount", Desc), level("name", Asc)];
    assert_eq!(
        next(&both, &name()),
        [level("amount", Desc), level("name", Desc)]
    );
}

#[test]
fn a_head_says_how_the_table_is_sorted() {
    assert_eq!(sort_state_of(Some(Asc)), Some("ascending"));
    assert_eq!(sort_state_of(Some(Desc)), Some("descending"));
    assert_eq!(sort_state_of(None), None);
}

fn ids(rows: &[Row], sorts: &[SortLevel]) -> String {
    let columns = [name(), amount(), unsortable()];
    let sorted = sort_rows(rows, sorts, &columns);
    sorted
        .iter()
        .map(|row| row.id)
        .collect::<Vec<_>>()
        .join(" ")
}

#[test]
fn rows_are_sorted_by_each_level_in_turn() {
    let rows = [
        row("a", "Bravo", Some(5.0)),
        row("b", "Alpha", Some(5.0)),
        row("c", "Charlie", Some(1.0)),
    ];
    assert_eq!(ids(&rows, &[]), "a b c");
    assert_eq!(ids(&rows, &[level("amount", Desc)]), "a b c");
    assert_eq!(
        ids(&rows, &[level("amount", Desc), level("name", Asc)]),
        "b a c"
    );
    assert_eq!(
        ids(&rows, &[level("amount", Desc), level("name", Desc)]),
        "a b c"
    );
    // A column that does not sort, or is not there, is passed over.
    assert_eq!(ids(&rows, &[level("id", Asc), level("name", Asc)]), "b a c");
    assert_eq!(ids(&rows, &[level("id", Asc)]), "a b c");
    // `localeCompare` puts a small letter beside its capital.
    let rows = [
        row("b", "Beta", None),
        row("c", "charlie", None),
        row("a", "alpha", None),
    ];
    assert_eq!(ids(&rows, &[level("name", Asc)]), "a b c");
}

#[test]
fn a_row_with_no_value_is_last_in_both_directions() {
    let rows = [
        row("unreported", "", None),
        row("cheap", "", Some(1.0)),
        row("dear", "", Some(9.0)),
    ];
    assert_eq!(
        ids(&rows, &[level("amount", Desc)]),
        "dear cheap unreported"
    );
    assert_eq!(ids(&rows, &[level("amount", Asc)]), "cheap dear unreported");
    let blank = [row("b", "Bravo", None), row("a", "Alpha", None)];
    assert_eq!(
        ids(&blank, &[level("amount", Desc), level("name", Asc)]),
        "a b"
    );
}

#[derive(Clone, Copy, PartialEq, Default)]
struct Table {
    is_grouped: bool,
    virtualized: bool,
    sortable_enabled: bool,
    name_width_px: Option<f64>,
    group_span: usize,
    has_rows: bool,
}

#[component]
fn Shows(table: Table) -> Element {
    let columns = vec![
        DataTableColumn {
            width: if table.name_width_px.is_some() {
                ""
            } else {
                "w-[40%]"
            },
            width_px: table.name_width_px,
            sort_value: name().sort_value,
            ..DataTableColumn::new("name", "Name", |row: &Row| rsx! { {row.name} })
        },
        DataTableColumn {
            width: "w-[60%]",
            ..DataTableColumn::new("amount", "Amount", |_: &Row| rsx! { "0" })
        },
    ];
    let column_groups = table.is_grouped.then(|| {
        vec![DataTableColumnGroup {
            label: "Details".to_owned(),
            span: table.group_span,
            icon: None,
        }]
    });
    let rows = [row("a", "Bravo", None), row("b", "Alpha", None)];
    rsx! {
        DataTable {
            columns,
            column_groups,
            data: if table.has_rows { rows.to_vec() } else { Vec::new() },
            row_key: use_hook(|| TableFn::new(|row: &Row| row.id.to_owned())),
            default_sort_key: "name",
            default_sort_direction: Asc,
            row_test_id: "row",
            virtualized: table.virtualized,
            sortable_enabled: table.sortable_enabled,
        }
    }
}

fn drawn(table: Table) -> Vec<String> {
    let mut page = VirtualDom::new_with_props(Shows, ShowsProps { table });
    page.rebuild_in_place();
    pieces::pieces(&dioxus_ssr::render(&page))
}

/// The class or the style of each `<col>`.
fn column_widths(table: Table) -> Vec<String> {
    let drawn = drawn(table);
    let columns = drawn
        .iter()
        .filter_map(|piece| piece.strip_prefix("<col | "));
    columns.map(str::to_owned).collect()
}

#[test]
fn a_table_has_column_widths_of_its_own_only_with_groups() {
    let grouped = Table {
        is_grouped: true,
        group_span: 2,
        ..Table::default()
    };
    for virtualized in [false, true] {
        let table = Table {
            virtualized,
            ..Table::default()
        };
        assert!(!drawn(table).contains(&"<colgroup".to_owned()));
        let grip = format!("style=width:{DATA_TABLE_GRIP_WIDTH_PX}px");
        let table = Table {
            virtualized,
            sortable_enabled: true,
            ..grouped
        };
        assert_eq!(
            column_widths(table),
            [&grip, "class=w-[40%]", "class=w-[60%]"]
        );
    }
    assert_eq!(column_widths(grouped), ["class=w-[40%]", "class=w-[60%]"]);
    let measured = Table {
        name_width_px: Some(92.0),
        ..grouped
    };
    assert_eq!(
        column_widths(measured),
        ["style=width:92px", "class=w-[60%]"]
    );
}

#[test]
fn groups_that_do_not_cover_the_columns_are_an_error() {
    let table = Table {
        is_grouped: true,
        group_span: 3,
        ..Table::default()
    };
    assert!(!drawn(table).contains(&"<table".to_owned()));
}

#[test]
fn a_table_draws_its_rows_in_order_or_says_it_has_none() {
    let table = Table {
        has_rows: true,
        ..Table::default()
    };
    let shown = drawn(table);
    let places = ["Alpha", "Bravo"].map(|name| shown.iter().position(|piece| piece == name));
    assert!(places[0].is_some() && places[0] < places[1], "{shown:?}");
    assert!(
        shown
            .iter()
            .any(|piece| piece.contains("aria-sort=ascending"))
    );
    assert!(drawn(Table::default()).contains(&"No data".to_owned()));
}
