//! Wrapped and drawn lines against recordings of monaco's own.

use std::rc::Rc;

use kangentic_diff_editor::tokens::{Known, LanguageId, Theme, TokenStyle};
use kangentic_diff_editor::view::draw::colorize::colorize;
use kangentic_diff_editor::view::draw::line::{
    DecorationKind, DrawnLine, LineDecoration, LineInput, Place, SpaceSigns, draw_line,
};
use kangentic_diff_editor::view::text::wrap::{
    Breaks, CharacterWidths, Injected, ShownPlace, Side,
};
use kangentic_port_fixtures::{Case, load};
use serde_json::{Value, json};

const FOLDER: &str = env!("CARGO_MANIFEST_DIR");

fn units(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

fn styled(tokens: Vec<(usize, u16)>) -> Vec<(usize, TokenStyle)> {
    let style = |foreground| TokenStyle {
        foreground,
        ..TokenStyle::PLAIN
    };
    tokens
        .into_iter()
        .map(|(end, color)| (end, style(color)))
        .collect()
}

/// Monaco's numbers for the kinds, in their order.
const KINDS: [DecorationKind; 4] = [
    DecorationKind::Regular,
    DecorationKind::Before,
    DecorationKind::After,
    DecorationKind::AffectingLetterSpacing,
];

fn space_signs(case: &Case) -> Option<SpaceSigns> {
    let signs: Vec<Value> = case.argument::<Option<_>>(8)?;
    let is_true = |index: usize| signs.get(index).and_then(Value::as_bool).unwrap_or(true);
    Some(SpaceSigns {
        dot: signs[0].as_u64().and_then(|dot| dot.try_into().ok())?,
        half_arrow: is_true(1),
        each_by_itself: is_true(2),
        space_width: (!is_true(3)).then_some(7.0),
    })
}

fn draw(case: &Case) -> DrawnLine {
    let decorations: Vec<(usize, usize, String, usize)> = case.argument(2);
    let decorations = decorations
        .into_iter()
        .map(|(start, end, class, kind)| LineDecoration {
            start,
            end,
            kind: KINDS[kind],
            class: class.into(),
        });
    draw_line(LineInput {
        text: &units(&case.argument::<String>(0)),
        tokens: &styled(case.argument(1)),
        decorations: decorations.collect(),
        indent: case.argument(3),
        tab_size: case.argument(4),
        start_visible_column: case.argument(5),
        longest: case.argument(6),
        shows_control_characters: case.argument(7),
        keeps_words: case.argument::<Option<bool>>(9).unwrap_or(false),
        space_signs: space_signs(case),
    })
}

#[test]
fn draws_a_line_as_monaco_does() {
    for case in load(FOLDER, "drawn-lines") {
        let drawn = draw(&case);
        let (places, columns) = drawn.places.all();
        let mut offsets = Vec::new();
        for part in (0..3).filter(|_| !places.is_empty()) {
            for character in [0, 1, 2, 5, 9] {
                let offset = drawn.places.offset_of(Place { part, character }, 7);
                offsets.push([part, character, offset]);
            }
        }
        let places: Vec<_> = places
            .iter()
            .map(|place| [place.part, place.character])
            .collect();
        case.assert_returns(&json!({
            "html": drawn.html,
            "foreign": u8::from(drawn.foreign.before) | u8::from(drawn.foreign.after) << 1,
            "places": places,
            "columns": columns,
            "offsets": offsets,
        }));
    }
}

#[test]
fn says_how_much_of_a_line_is_not_drawn() {
    for case in load(FOLDER, "cut-lines") {
        let mut text = units(&case.argument::<String>(0));
        let longest = text.len();
        text.extend(std::iter::repeat_n(
            u16::from(b'x'),
            case.argument::<usize>(1),
        ));
        let drawn = draw_line(LineInput {
            text: &text,
            tokens: &styled(vec![(text.len(), 2)]),
            decorations: Vec::new(),
            indent: 0,
            tab_size: 4,
            start_visible_column: 0.0,
            longest: Some(longest),
            shows_control_characters: true,
            space_signs: None,
            keeps_words: false,
        });
        case.assert_returns(&drawn.html);
    }
}

#[expect(
    clippy::unwrap_used,
    reason = "a recording that cannot be read fails the test"
)]
fn given(injected: &Value) -> (usize, String, String, bool) {
    let first: Vec<Value> = injected.as_array().unwrap()[..4].to_vec();
    serde_json::from_value(Value::Array(first)).unwrap()
}

fn wrapped(case: &Case) -> Option<Value> {
    let line = units(&case.argument::<String>(0));
    let tokens = styled(case.argument(1));
    let injected: Vec<Value> = case.argument(2);
    let injected = injected.into_iter().map(|injected| {
        // The fifth is in ems of 12 pixels.
        let width = injected[4].as_f64().map(|width| width * 12.0);
        let (offset, text, class, affects_letter_spacing) = given(&injected);
        Injected {
            offset,
            text: Rc::from(units(&text)),
            class: class.into(),
            affects_letter_spacing,
            width,
        }
    });
    let widths = CharacterWidths {
        half: case.argument(5),
        full: case.argument(6),
    };
    let breaks = Breaks::new(
        &line,
        injected.collect(),
        case.argument(3),
        case.argument(4),
        widths,
    )?;
    let place = |place: ShownPlace| [place.index, place.offset];
    // Every place in every shown line, its end included.
    let everywhere = |read: &dyn Fn(ShownPlace) -> Value| -> Vec<Vec<Value>> {
        (0..breaks.count())
            .map(|index| {
                let offsets = 0..=breaks.length(index);
                offsets
                    .map(|offset| read(ShownPlace { index, offset }))
                    .collect()
            })
            .collect()
    };
    let lines = (0..breaks.count()).map(|index| {
        let shown = breaks.shown_line(&line, &tokens, index);
        let kind = |decoration: &LineDecoration| {
            KINDS
                .iter()
                .position(|kind| *kind == decoration.kind)
        };
        json!({
            "text": String::from_utf16_lossy(&shown.text),
            "tokens": shown.tokens.iter().map(|(end, style)| json!([end, style.foreground])).collect::<Vec<_>>(),
            "firstColumn": shown.first_column,
            "startVisibleColumn": shown.start_visible_column,
            "goesOn": shown.goes_on,
            "decorations": shown.decorations.iter().map(|decoration| {
                json!([decoration.start, decoration.end, &*decoration.class, kind(decoration)])
            }).collect::<Vec<_>>(),
        })
    });
    let sides = [Side::Left, Side::Right, Side::Either];
    Some(json!({
        "lines": lines.collect::<Vec<_>>(),
        "toLine": everywhere(&|shown| json!(breaks.to_line(shown))),
        "toShown": sides.map(|side| {
            (0..=line.len()).map(|offset| place(breaks.to_shown(offset, side))).collect::<Vec<_>>()
        }),
        "settled": sides.map(|side| everywhere(&|shown| json!(place(breaks.settled(shown, side))))),
        "injected": everywhere(&|shown| json!(breaks.is_injected(shown))),
    }))
}

#[test]
fn wraps_a_line_where_monaco_does() {
    for case in load(FOLDER, "wrapped-lines") {
        case.assert_returns(&wrapped(&case));
    }
}

#[test]
fn json_outside_an_editor_has_no_colors_before_a_json_file_was_opened() {
    for case in load(FOLDER, "fence-without-json") {
        let text: String = case.argument(0);
        let colored = colorize(
            Known::default(),
            Theme::Dark,
            LanguageId::new("json"),
            &text,
        );
        case.assert_returns(&colored.unwrap_or_default());
    }
}

#[test]
fn colors_a_text_outside_an_editor_as_monaco_does() {
    for case in load(FOLDER, "colored-fences") {
        let text: String = case.argument(0);
        let language = LanguageId::new(&case.argument::<String>(1));
        let known = Known { json: true };
        case.assert_returns(&colorize(known, Theme::Dark, language, &text).unwrap_or_default());
    }
}
