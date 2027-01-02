//! Rows, heights, folds and the zones between two texts against recordings of monaco's own.

use kangentic_diff_editor::compare::normalized;
use kangentic_diff_editor::ranges::{Change, InnerChange, LineRange, Position, Range};
use kangentic_diff_editor::tokens::TokenStyle;
use kangentic_diff_editor::view::diff::align::{
    Filling, LineZone, Maker, added_heights, align, zones,
};
use kangentic_diff_editor::view::diff::deleted::{
    DeletedLines, DeletedSize, DrawnDeletedLines, draw_deleted_lines, measure_deleted_lines,
};
use kangentic_diff_editor::view::diff::folds::{End, Fold, FoldOptions, Folds, From};
use kangentic_diff_editor::view::draw::guides::{active_guide_of_rows, guides_of_rows};
use kangentic_diff_editor::view::draw::layout::{Layout, PlacedZone, Zone};
use kangentic_diff_editor::view::draw::line::SpaceSigns;
use kangentic_diff_editor::view::draw::rows::Rows;
use kangentic_diff_editor::view::draw::spaces::{SpaceDrawing, draw_spaces};
use kangentic_diff_editor::view::text::Text;
use kangentic_diff_editor::view::text::wrap::{Breaks, CharacterWidths, Injected, ShownLine, Side};
use kangentic_port_fixtures::{Case, load};
use proptest::prelude::*;
use serde_json::{Value, json};

const FOLDER: &str = env!("CARGO_MANIFEST_DIR");
const ROW_HEIGHT: usize = 18;
const WIDTHS: CharacterWidths = CharacterWidths {
    half: 7.0,
    full: 14.0,
};

fn numbers(Position { line, column }: Position) -> [usize; 2] {
    [line, column]
}

fn range_numbers(Range { start, end }: Range) -> [usize; 4] {
    [start.line, start.column, end.line, end.column]
}

fn text_of(lines: &[u16]) -> String {
    String::from_utf16_lossy(lines)
}

#[test]
fn reads_a_text_as_monaco_does() {
    for case in load(FOLDER, "texts") {
        let text = Text::new(&case.argument::<String>(0));
        let places: Vec<(usize, usize)> = case.argument(1);
        let places: Vec<Position> = places
            .into_iter()
            .map(|(line, column)| Position::new(line, column))
            .collect();
        let ranges = places.iter().enumerate().map(|(index, place)| {
            let range = Range::new(*place, places[(index * 7 + 3) % places.len()]);
            let [line, column, end_line, end_column] = range_numbers(text.valid_range(range));
            json!([
                line,
                column,
                end_line,
                end_column,
                text.between(range, "\n")
            ])
        });
        case.assert_returns(&json!({
            "lines": text.lines().iter().map(|line| text_of(line)).collect::<Vec<_>>(),
            "tabSize": text.tab_size(),
            "valid": places.iter().map(|place| numbers(text.valid(*place))).collect::<Vec<_>>(),
            "ranges": ranges.collect::<Vec<_>>(),
        }));
    }
}

/// How each line of a text wraps, with a text before the lines of `authored`.
fn breaks_of(text: &Text, column: Option<usize>, authored: &[usize]) -> Vec<Option<Breaks>> {
    (1..=text.count())
        .map(|line| {
            let author = authored.contains(&line).then(|| Injected {
                offset: 0,
                text: "a1b2c3d  Some Author".encode_utf16().collect(),
                class: "blame".into(),
                affects_letter_spacing: false,
                width: None,
            });
            let injected = author.into_iter().collect();
            Breaks::new(text.line(line), injected, text.tab_size(), column, WIDTHS)
        })
        .collect()
}

fn line_ranges(ranges: &[(usize, usize)]) -> Vec<LineRange> {
    ranges
        .iter()
        .map(|(start, end)| LineRange::new(*start, *end))
        .collect()
}

#[test]
fn shows_how_deep_each_row_is_as_monaco_does() {
    for case in load(FOLDER, "guides") {
        let text = Text::new(&case.argument::<String>(0));
        // Plain text is a language whose blocks end with their last line of text.
        let off_side = case.argument::<String>(1) == "plaintext";
        let mut rows = Rows::new(breaks_of(&text, case.argument(2), &[]));
        rows.hide(&line_ranges(&case.argument::<Vec<(usize, usize)>>(3)));
        let windows: Vec<(usize, usize)> = case.argument(4);
        let read = windows.into_iter().map(|(first, last)| {
            let (first, last) = (first.min(rows.count()), last.min(rows.count()));
            let active = (1..=rows.count()).map(|row| {
                let guide = active_guide_of_rows(&text, &rows, off_side, row, first, last);
                [guide.first, guide.last, guide.level]
            });
            json!({
                "levels": guides_of_rows(&text, &rows, off_side, first, last),
                "active": active.collect::<Vec<_>>(),
            })
        });
        case.assert_returns(&read.collect::<Vec<_>>());
    }
}

fn read_rows(text: &Text, rows: &Rows, changed: bool) -> Value {
    let all = 1..=rows.count();
    let lines = 1..=text.count();
    let in_row = |row: usize| {
        (1..=rows.last_column(text, row)).map(move |column| Position::new(row, column))
    };
    let in_line =
        |line: usize| (1..=text.last_column(line)).map(move |column| Position::new(line, column));
    let sides = [Side::Left, Side::Right, Side::Either];
    let end = |line: usize| Position::new((line + 2).min(text.count()), 3);
    json!({
        "changed": changed,
        "count": rows.count(),
        "hidden": rows.hidden().iter().map(|range| [range.start, range.end]).collect::<Vec<_>>(),
        "columns": all.clone().map(|row| [rows.first_column(row), rows.last_column(text, row)]).collect::<Vec<_>>(),
        "shown": lines.clone().map(|line| json!([rows.is_shown(line), rows.rows_of(line)])).collect::<Vec<_>>(),
        "toText": all.clone().map(|row| {
            in_row(row).map(|place| numbers(rows.to_text(text, place))).collect::<Vec<_>>()
        }).collect::<Vec<_>>(),
        "toRows": lines.clone().map(|line| {
            in_line(line)
                .map(|place| sides.map(|side| numbers(rows.to_rows(text, place, side))))
                .collect::<Vec<_>>()
        }).collect::<Vec<_>>(),
        "found": lines.clone().map(|line| {
            rows.find(text, Position::new(line, 1), Side::Either).map_or(0, |place| place.line)
        }).collect::<Vec<_>>(),
        "ranges": lines.map(|line| {
            let range = Range::new(Position::new(line, 1), end(line));
            range_numbers(rows.range_to_rows(text, range, Side::Left))
        }).collect::<Vec<_>>(),
        "settled": all.map(|row| {
            in_row(row)
                .map(|place| [Side::Left, Side::Right].map(|side| numbers(rows.settled(place, side))))
                .collect::<Vec<_>>()
        }).collect::<Vec<_>>(),
    })
}

#[test]
fn maps_rows_as_monaco_does() {
    for case in load(FOLDER, "rows") {
        let text = Text::new(&case.argument::<String>(0));
        let authored: Vec<usize> = case.argument(2);
        let mut rows = Rows::new(breaks_of(&text, case.argument(1), &authored));
        let steps: Vec<Vec<(usize, usize)>> = case.argument(3);
        let answers = steps.iter().map(|hidden| {
            let changed = rows.hide(&line_ranges(hidden));
            read_rows(&text, &rows, changed)
        });
        case.assert_returns(&answers.collect::<Vec<_>>());
    }
}

#[test]
fn stands_rows_and_zones_where_monaco_does() {
    for case in load(FOLDER, "heights") {
        let row_count: usize = case.argument(0);
        let mut layout = Layout::new(row_count, case.argument(1));
        let zones: Vec<(usize, usize, usize, usize)> = case.argument(2);
        let zones =
            zones
                .into_iter()
                .enumerate()
                .map(|(id, (after, ordinal, height, min_width))| Zone {
                    id,
                    after,
                    ordinal,
                    height,
                    min_width,
                });
        layout.set_zones(zones.collect());
        let placed = |zone: PlacedZone| [zone.zone.after, zone.zone.height, zone.top];
        let rows = [1, 2, 3, 5, 9, row_count.wrapping_sub(1), row_count]
            .into_iter()
            .filter(|row| (1..=row_count).contains(row))
            .map(|row| {
                [
                    row,
                    layout.top(row),
                    layout.top_with_zones(row),
                    layout.bottom(row),
                ]
            });
        let at = case.argument::<Vec<usize>>(3).into_iter().map(|height| {
            json!([
                height,
                layout.row_at(height),
                layout.zone_at(height).map(placed)
            ])
        });
        let parts = case
            .argument::<Vec<(usize, usize)>>(4)
            .into_iter()
            .map(|(from, to)| {
                let part = layout.rows_between(from, to);
                let zones = layout.zones_between(from, to).into_iter().map(placed);
                json!({
                    "rows": [part.first, part.last, part.middle, part.first_whole, part.last_whole],
                    "shift": part.shift,
                    "tops": part.tops,
                    "zones": zones.collect::<Vec<_>>(),
                })
            });
        case.assert_returns(&json!({
            "height": layout.height(),
            "minWidth": layout.min_width(),
            "rows": rows.collect::<Vec<_>>(),
            "at": at.collect::<Vec<_>>(),
            "parts": parts.collect::<Vec<_>>(),
        }));
    }
}

type PlainChange = (usize, usize, usize, usize, Option<Vec<[usize; 8]>>);

fn changes_from(changes: Vec<PlainChange>) -> Vec<Change> {
    let range = |numbers: &[usize]| {
        Range::new(
            Position::new(numbers[0], numbers[1]),
            Position::new(numbers[2], numbers[3]),
        )
    };
    let inner = |numbers: [usize; 8]| InnerChange {
        original: range(&numbers[..4]),
        modified: range(&numbers[4..]),
    };
    changes
        .into_iter()
        .map(
            |(start, end, modified_start, modified_end, inners)| Change {
                original: LineRange::new(start, end),
                modified: LineRange::new(modified_start, modified_end),
                inner: inners.map(|inners| inners.into_iter().map(inner).collect()),
            },
        )
        .collect()
}

fn plain(changes: &[Change]) -> Vec<Value> {
    let inner = |inner: &InnerChange| {
        [range_numbers(inner.original), range_numbers(inner.modified)].concat()
    };
    changes
        .iter()
        .map(|change| {
            json!([
                change.original.start,
                change.original.end,
                change.modified.start,
                change.modified.end,
                change
                    .inner
                    .as_ref()
                    .map(|inners| inners.iter().map(inner).collect::<Vec<_>>()),
            ])
        })
        .collect()
}

#[expect(
    clippy::unwrap_used,
    reason = "a recording of another shape fails the test"
)]
fn read<T: serde::de::DeserializeOwned>(value: &Value) -> T {
    serde_json::from_value(value.clone()).unwrap()
}

/// Everything a comparison keeps.
struct Compared {
    original: Text,
    modified: Text,
    changes: Vec<Change>,
    folds: Folds,
    options: FoldOptions,
    saved: Option<Vec<LineRange>>,
    /// How many steps ours answered better.
    better: usize,
}

impl Compared {
    /// Better than the original: a hidden line of the original text is shown itself, with those up to the closer end of
    /// the hidden lines, as one of the changed text is. Monaco counts from the ends of the whole fold and shows as many
    /// lines as one is further away than the other. So the line can stay hidden, or far more than it can come.
    ///
    /// The steps after that go on from what monaco shows.
    fn show_original(&mut self, line: usize) {
        let mut ours = self.folds.clone();
        ours.show_original(line);
        let mut folds = self.folds.all().iter();
        let index = folds.position(|fold| fold.hidden_original().contains(line));
        let Some(index) = index.filter(|_| !self.changes.is_empty()) else {
            assert_eq!(ours, self.folds);
            return;
        };
        let fold = self.folds.all()[index];
        let mut right = self.folds.clone();
        right.show_modified(line - fold.original + fold.modified, From::CloserEnd);
        assert_eq!(ours, right);
        let shown = ours.all()[index];
        assert!(!shown.hidden_original().contains(line));
        let (above, below) = (line - fold.original, fold.original + fold.count - line);
        self.folds.change(index, |fold| {
            if above < below {
                fold.show_more(End::Top, below - above);
            } else {
                fold.show_more(End::Bottom, above - below);
            }
        });
        self.better += usize::from(self.folds != ours);
    }

    fn compare(&mut self, changes: &Value) {
        self.changes = normalized(changes_from(read(changes)), &self.original, &self.modified);
        let counts = (self.original.count(), self.modified.count());
        self.folds
            .update(&self.changes, counts.0, counts.1, self.options);
    }

    fn step(&mut self, step: &[Value]) {
        let count = |index: usize| read::<usize>(&step[index]);
        match read::<String>(&step[0]).as_str() {
            "compare" => self.compare(&step[1]),
            "collapse" => self.folds.hide_all(),
            "save" => self.saved = self.folds.saved(),
            "restore" => self
                .folds
                .restore(self.saved.as_deref().unwrap_or_default()),
            "modified" => {
                let from = if count(2) == 0 {
                    From::CloserEnd
                } else {
                    From::Bottom
                };
                self.folds.show_modified(count(1), from);
            }
            "original" => self.show_original(count(1)),
            name => {
                if let Some(fold) = self.folds.get_mut(count(1)) {
                    match name {
                        "above" => fold.show_more(End::Top, count(2)),
                        "below" => fold.show_more(End::Bottom, count(2)),
                        "all" => fold.show_all(),
                        "drop" => fold.dragged = None,
                        "dragTop" => {
                            fold.dragged = Some(End::Top);
                            fold.show_at(End::Top, count(2));
                        }
                        _ => {
                            fold.dragged = Some(End::Bottom);
                            fold.show_at(End::Bottom, count(2));
                        }
                    }
                }
            }
        }
        self.folds.join_touching();
    }
}

#[test]
fn folds_unchanged_lines_as_monaco_does() {
    let mut better = 0;
    for case in load(FOLDER, "folds") {
        let mut compared = Compared {
            original: Text::new(&case.argument::<String>(0)),
            modified: Text::new(&case.argument::<String>(1)),
            changes: Vec::new(),
            folds: Folds::default(),
            options: FoldOptions {
                context: case.argument(2),
                fewest: case.argument(3),
            },
            saved: None,
            better: 0,
        };
        let answers = case.argument::<Vec<Vec<Value>>>(4).into_iter().map(|step| {
            compared.step(&step);
            let fold = |fold: &Fold| {
                let lines = [
                    fold.original,
                    fold.modified,
                    fold.count,
                    fold.top,
                    fold.bottom,
                ];
                json!([
                    lines[0],
                    lines[1],
                    lines[2],
                    lines[3],
                    lines[4],
                    fold.is_open()
                ])
            };
            json!({
                "folds": compared.folds.all().iter().map(fold).collect::<Vec<_>>(),
                "changes": plain(&compared.changes),
            })
        });
        case.assert_returns(&answers.collect::<Vec<_>>());
        better += compared.better;
    }
    assert_eq!(better, 9);
}

/// One text of a pair, as it is laid out before the comparison adds its zones.
struct Laid {
    text: Text,
    rows: Rows,
    others: Vec<Zone>,
}

impl Laid {
    fn new(case: &Case, index: usize, column: Option<usize>) -> Self {
        let text = Text::new(&case.argument::<String>(index));
        let mut rows = Rows::new(breaks_of(&text, column, &[]));
        let hidden: [Vec<(usize, usize)>; 2] = case.argument(5);
        rows.hide(&line_ranges(&hidden[index]));
        let others: [Vec<(usize, usize)>; 2] = case.argument(6);
        let others = others[index].iter().map(|(after, height)| Zone {
            id: 0,
            after: *after,
            ordinal: 0,
            height: *height,
            min_width: 0,
        });
        Self {
            text,
            rows,
            others: others.collect(),
        }
    }

    fn added(&self) -> Vec<kangentic_diff_editor::view::diff::align::Added> {
        added_heights(&self.rows, self.text.count(), &self.others, ROW_HEIGHT)
    }
}

fn draw_deleted(
    original: &Laid,
    modified: &Laid,
    change: &Change,
    column: Option<usize>,
) -> DrawnDeletedLines {
    let deleted: Vec<Range> = change
        .inner
        .iter()
        .flatten()
        .map(|inner| inner.original)
        .collect();
    let input = DeletedLines {
        original: &original.text,
        lines: change.original,
        tokens: &|line| vec![(original.text.line(line).len(), TokenStyle::PLAIN)],
        breaks: &|line| {
            let tab_size = modified.text.tab_size();
            Breaks::new(
                original.text.line(line),
                Vec::new(),
                tab_size,
                column,
                WIDTHS,
            )
        },
        deleted: &deleted,
        tab_size: modified.text.tab_size(),
        row_height: ROW_HEIGHT,
        longest: Some(10_000),
        shows_control_characters: true,
        space_signs: Some(SpaceSigns {
            dot: 0xB7,
            half_arrow: true,
            each_by_itself: false,
            space_width: None,
        }),
    };
    let drawn = draw_deleted_lines(&input);
    assert_eq!(
        measure_deleted_lines(&input),
        size_of(&drawn, change.original)
    );
    drawn
}

fn size_of(drawn: &DrawnDeletedLines, lines: LineRange) -> DeletedSize {
    let rows_of = |line| drawn.rows.iter().filter(|row| row.line == line).count();
    DeletedSize {
        rows: (lines.start..lines.end).map(rows_of).collect(),
        columns: drawn.columns,
    }
}

proptest! {
    #[test]
    fn deleted_lines_are_measured_as_they_are_drawn(
        lines in prop::collection::vec("[a-z<& \t\u{1}\u{7f}\u{e9}\u{200e}\u{202e}\u{5d0}\u{65e5}\u{ff01}\u{1f600}\u{feff}]{0,40}", 1..5),
        column in prop::option::of(5..30_usize),
        tab_size in 1..9_usize,
        longest in prop::option::of(1..50_usize),
        shows_control_characters: bool,
        shows_blanks: bool,
    ) {
        let text = Text::new(&lines.join("\n"));
        let range = LineRange { start: 1, end: text.count() + 1 };
        let input = DeletedLines {
            original: &text,
            lines: range,
            tokens: &|line| vec![(text.line(line).len(), TokenStyle::PLAIN)],
            breaks: &|line| Breaks::new(text.line(line), Vec::new(), tab_size, column, WIDTHS),
            deleted: &[],
            tab_size,
            row_height: ROW_HEIGHT,
            longest,
            shows_control_characters,
            space_signs: shows_blanks.then_some(SpaceSigns { dot: 0xB7, half_arrow: true, each_by_itself: false, space_width: None }),
        };
        prop_assert_eq!(measure_deleted_lines(&input), size_of(&draw_deleted_lines(&input), range));
    }

    /// Against a look at every zone from the first on, which is what monaco does.
    #[test]
    fn zones_are_found_without_a_look_at_those_above(
        zones in prop::collection::vec((0..30_usize, 0..3_usize, 0..60_usize), 0..40),
        from in 0..1500_usize,
        height in 0..300_usize,
    ) {
        let mut layout = Layout::new(30, ROW_HEIGHT);
        let zones = zones.into_iter().enumerate();
        layout.set_zones(zones.map(|(id, (after, ordinal, height))| Zone {
            id, after, ordinal, height, min_width: 0,
        }).collect());
        let all = layout.zones_between(0, usize::MAX);
        let first = all.first().map_or(0, |placed| layout.zones().iter().position(|zone| zone.id == placed.zone.id).unwrap());
        // The ones before it are at the very top and have no height.
        prop_assert!(layout.zones()[..first].iter().all(|zone| zone.height == 0 && zone.after == 0));
        let to = from + height;
        let seen: Vec<PlacedZone> = all.iter().copied()
            .skip_while(|placed| from >= placed.top + placed.zone.height)
            .take_while(|placed| placed.top < to)
            .collect();
        prop_assert_eq!(layout.zones_between(from, to), seen);
        let at = all.iter().copied()
            .find(|placed| from < placed.top + placed.zone.height)
            .filter(|placed| placed.top <= from);
        prop_assert_eq!(layout.zone_at(from), at);
    }
}

#[test]
fn aligns_two_texts_as_monaco_does() {
    for case in load(FOLDER, "aligned-texts") {
        let changes = changes_from(case.argument(2));
        let side_by_side: bool = case.argument(3);
        let column: Option<usize> = case.argument(4);
        let original = Laid::new(&case, 0, column.filter(|_| side_by_side));
        let modified = Laid::new(&case, 1, column);
        let alignments = align(
            &changes,
            &original.text,
            original.added(),
            modified.added(),
            ROW_HEIGHT,
            side_by_side,
        );
        let drawn: Vec<DrawnDeletedLines> = changes
            .iter()
            .map(|change| draw_deleted(&original, &modified, change, column))
            .collect();
        let rows_of = |line: usize| {
            let rows = drawn.iter().flat_map(|drawn| &drawn.rows);
            rows.filter(|row| row.line == line).count()
        };
        let found = zones(
            &alignments,
            ROW_HEIGHT,
            (!side_by_side).then_some(&rows_of as &dyn Fn(usize) -> usize),
        );
        let read = |zone: &LineZone| {
            let (width, class, margin, html) = match zone.filling {
                Filling::Nothing => (None, "diagonal-fill", None, ""),
                Filling::Deleted => (None, "diagonal-fill", Some("gutter-delete"), ""),
                Filling::DeletedLines(change) => (
                    Some((drawn[change].columns + 4) * 7),
                    "view-lines line-delete line-delete-selectable monaco-mouse-cursor-text",
                    Some("inline-deleted-margin-view-zone"),
                    &*drawn[change].html,
                ),
            };
            json!([zone.after, zone.height, width, class, margin, html])
        };
        case.assert_returns(&json!({
            "original": found.original.iter().map(read).collect::<Vec<_>>(),
            "modified": found.modified.iter().map(read).collect::<Vec<_>>(),
        }));
    }
}

/// The zones of a side in order, as after which line and whose.
type OwnedZones = Vec<(usize, Maker)>;

/// What is added to a side of two texts, and what is asked of the find widget there.
#[derive(Default)]
struct Asked {
    changes: Vec<Change>,
    folds: Vec<usize>,
    finds: [Option<usize>; 2],
}

impl Asked {
    fn play(&mut self, step: &[Value]) {
        let side = step[1]
            .as_u64()
            .map_or(0, |side| usize::try_from(side).unwrap());
        match step[0].as_str().unwrap() {
            "open" => self.finds[side] = Some(33),
            "higher" => self.finds[side] = self.finds[side].map(|height| height + 20),
            "close" => self.finds[side] = None,
            "compare" => {
                self.changes = changes_from(serde_json::from_value(step[1].clone()).unwrap())
            }
            _ => self.folds = serde_json::from_value(step[1].clone()).unwrap(),
        }
    }

    fn zones(&self, texts: &[Text; 2], side_by_side: bool) -> [OwnedZones; 2] {
        let added = |side: usize| {
            let find = self.finds[side].map(|height| Zone {
                id: 0,
                after: 0,
                ordinal: 0,
                height,
                min_width: 0,
            });
            let rows = Rows::new(breaks_of(&texts[side], None, &[]));
            added_heights(&rows, texts[side].count(), find.as_slice(), ROW_HEIGHT)
        };
        let alignments = align(
            &self.changes,
            &texts[0],
            added(0),
            added(1),
            ROW_HEIGHT,
            side_by_side,
        );
        let one_row = |_: usize| 1_usize;
        let rows_of = (!side_by_side).then_some(&one_row as &dyn Fn(usize) -> usize);
        let found = zones(&alignments, ROW_HEIGHT, rows_of);
        [(found.original, 0), (found.modified, 1)].map(|(changes, side)| {
            let folds = self.folds.iter().map(|after| (*after, Maker::Folds));
            let changes = changes.iter().map(|zone| (zone.after, Maker::Changes));
            let find = self.finds[side].map(|_| (0, Maker::Find));
            let mut all: OwnedZones = folds.chain(changes).chain(find).collect();
            all.sort_by_key(|(after, maker)| (*after, *maker));
            all
        })
    }
}

#[test]
fn zones_after_one_line_stand_in_the_order_of_monaco() {
    for case in load(FOLDER, "ordered-zones") {
        let texts = [0, 1].map(|index| Text::new(&case.argument::<String>(index)));
        let mut asked = Asked::default();
        let steps: Vec<Vec<Value>> = case.argument(3);
        let answers = steps.iter().map(|step| {
            asked.play(step);
            asked.zones(&texts, case.argument(2)).map(|zones| {
                let named = zones
                    .iter()
                    .map(|(after, maker)| json!([after, format!("{maker:?}")]));
                named.collect::<Vec<_>>()
            })
        });
        case.assert_returns(&answers.collect::<Vec<_>>());
    }
}

#[test]
fn draws_the_signs_for_blanks_as_monaco_does() {
    for case in load(FOLDER, "drawn-spaces") {
        let line = ShownLine {
            text: case.argument::<String>(0).encode_utf16().collect(),
            tokens: Vec::new(),
            first_column: case.argument(1),
            start_visible_column: 0.0,
            goes_on: case.argument(2),
            decorations: Vec::new(),
        };
        let drawing = SpaceDrawing {
            row_height: case.argument(5),
            space_width: case.argument(4),
            longest: Some(case.argument(3)),
            color: "rgba(227, 228, 226, 0.16)",
        };
        let lefts: Vec<Option<f64>> = case.argument(6);
        case.assert_returns(&draw_spaces(&line, &drawing, |offset| lefts[offset]));
    }
}
