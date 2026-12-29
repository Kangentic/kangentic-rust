//! The colors of code against recordings of monaco's own.

use kangentic_diff_editor::tokens::{
    Bracket, Brackets, Known, LanguageId, LineState, StyledToken, Theme, Token, TokenType,
    try_tokenize_line,
};
use kangentic_port_fixtures::load;
use serde_json::{Value, json};

const FOLDER: &str = env!("CARGO_MANIFEST_DIR");
const OPENED: Known = Known { json: true };

/// The tokens as `fixtures/tokens.ts` writes them down.
fn written(language: LanguageId, tokens: &[Token]) -> String {
    let written = tokens.iter().map(|token| {
        let other = (token.language != language).then(|| format!("@{}", token.language.name()));
        format!(
            "{}:{}{}",
            token.offset,
            token.kind,
            other.unwrap_or_default()
        )
    });
    written.collect::<Vec<_>>().join(" ")
}

/// Each line of a text with what `read` makes of it, or `stuck`.
fn each_line<'text, T>(
    known: Known,
    language: LanguageId,
    lines: impl IntoIterator<Item = &'text str>,
    read: impl Fn(Vec<Token>) -> T,
) -> Vec<(&'text str, Option<T>)> {
    let mut state = LineState::start(known, language);
    let mut found = Vec::new();
    for line in lines {
        let tokens = try_tokenize_line(known, language, line, &state).ok();
        found.push((
            line,
            tokens.map(|(tokens, next)| {
                state = next;
                read(tokens)
            }),
        ));
    }
    found
}

/// The recording holds the lines beside their tokens, and a `Case` does not hand out what was returned.
fn recorded_lines() -> Vec<([String; 1], Texts)> {
    let recording: Value =
        serde_json::from_str(include_str!("../../fixtures/tokens.json")).unwrap_or_default();
    let cases = recording["cases"].as_array().cloned().unwrap_or_default();
    let read = cases.into_iter().map(|mut case| {
        let input = serde_json::from_value(case["input"].take());
        Ok((input?, serde_json::from_value(case["output"].take())?))
    });
    read.collect::<serde_json::Result<_>>().unwrap_or_default()
}

/// The lines of each text, with the tokens monaco found.
type Texts = Vec<Vec<(String, String)>>;

#[test]
fn reads_every_language_as_monaco_does() {
    let mut different = Vec::new();
    let mut lines_read = 0;
    for ([name], texts) in recorded_lines() {
        let language = LanguageId::new(&name);
        for text in texts {
            let lines = text.iter().map(|(line, _)| line.as_str());
            let read = each_line(OPENED, language, lines, |tokens| written(language, &tokens));
            for ((line, found), (_, expected)) in read.into_iter().zip(&text) {
                lines_read += 1;
                let found = found.unwrap_or_else(|| "stuck".to_owned());
                if found != *expected {
                    different.push(format!(
                        "{name}: {line}\n  monaco {expected}\n  here   {found}"
                    ));
                }
            }
        }
    }
    assert_eq!(lines_read, 13_803, "the recording was not read whole");
    assert!(
        different.is_empty(),
        "{} of {lines_read} lines differ:\n{}",
        different.len(),
        different[..different.len().min(40)].join("\n")
    );
}

/// One of a length is still read, and one character more is not. The line after it goes on where it can.
#[test]
fn leaves_a_very_long_line_without_colors() {
    for case in load(FOLDER, "long-lines") {
        let language = LanguageId::new(&case.argument::<String>(0));
        let more = case.argument::<String>(2).repeat(case.argument(3));
        let line = format!("{}{more}", case.argument::<String>(1));
        let read = each_line(OPENED, language, [&*line, "const b = 1;"], |tokens| {
            written(language, &tokens)
        });
        case.assert_returns(
            &read
                .into_iter()
                .map(|(_, tokens)| tokens)
                .collect::<Vec<_>>(),
        );
    }
}

#[test]
fn reads_texts_that_end_too_soon_as_monaco_does() {
    for case in load(FOLDER, "odd-lines") {
        let language = LanguageId::new(&case.argument::<String>(0));
        let lines: Vec<String> = case.argument(1);
        let lines = lines.iter().map(String::as_str);
        let read = each_line(OPENED, language, lines, |tokens| written(language, &tokens));
        let read = read
            .into_iter()
            .map(|(line, found)| (line, found.unwrap_or_else(|| "stuck".to_owned())));
        case.assert_returns(&read.collect::<Vec<_>>());
    }
}

#[test]
fn json_inside_a_text_has_no_colors_before_a_json_file_was_opened() {
    for case in load(FOLDER, "tokens-without-json") {
        let language = LanguageId::new(&case.argument::<String>(0));
        let lines: Vec<String> = case.argument(1);
        let read = each_line(
            Known::default(),
            language,
            lines.iter().map(String::as_str),
            |tokens| written(language, &tokens),
        );
        case.assert_returns(&read);
    }
}

fn number(style: kangentic_diff_editor::tokens::TokenStyle, brackets_count: bool) -> u32 {
    let token_type = match style.token_type {
        TokenType::Other => 0,
        TokenType::Comment => 1,
        TokenType::String => 2,
        TokenType::Regex => 3,
    };
    let font =
        u32::from(style.italic) | u32::from(style.bold) << 1 | u32::from(style.underline) << 2;
    // The second color of each theme is the one behind the text.
    token_type
        | u32::from(brackets_count) << 2
        | font << 3
        | u32::from(style.foreground) << 7
        | 2 << 16
}

fn theme(name: &str) -> Theme {
    if name == "vs" {
        Theme::Light
    } else {
        Theme::Dark
    }
}

#[test]
fn a_theme_colors_each_kind_of_token_as_monaco_does() {
    for case in load(FOLDER, "token-colors") {
        let theme = theme(&case.argument::<String>(0));
        let kinds: Vec<String> = case.argument(1);
        let metadata = kinds.iter().map(|kind| number(theme.style_of(kind), false));
        let classes = kinds.iter().map(|kind| theme.style_of(kind).class_name());
        let colors = theme.colors().iter().map(|color| format!("#{color}"));
        case.assert_returns(&json!({
            "colors": colors.collect::<Vec<_>>(),
            "metadata": metadata.collect::<Vec<_>>(),
            "classes": classes.collect::<Vec<_>>(),
        }));
    }
}

#[test]
fn finds_the_brackets_that_belong_together_as_monaco_does() {
    let place = |bracket: Bracket| [bracket.line, bracket.start + 1, bracket.end + 1];
    for case in load(FOLDER, "brackets") {
        let language = LanguageId::new(&case.argument::<String>(0));
        let texts: Vec<String> = case.argument(1);
        let read = texts.iter().map(|text| {
            let read = each_line(OPENED, language, text.split('\n'), |tokens| {
                Theme::Dark.styled(&tokens)
            });
            let lines: Vec<(Vec<u16>, Vec<StyledToken>)> = read
                .into_iter()
                .map(|(line, tokens)| (line.encode_utf16().collect(), tokens.unwrap_or_default()))
                .collect();
            let brackets =
                Brackets::read(lines.iter().map(|(units, tokens)| (&**units, &**tokens)));
            let colored = (1..=lines.len()).flat_map(|line| brackets.colored(line));
            let colored = colored.map(|(bracket, level)| {
                let [line, start, end] = place(*bracket);
                (line, start, end, level)
            });
            let pairs = brackets
                .pairs()
                .map(|(open, close)| (place(open), close.map(place)));
            json!({ "colored": colored.collect::<Vec<_>>(), "pairs": pairs.collect::<Vec<_>>() })
        });
        case.assert_returns(&read.collect::<Vec<_>>());
    }
}

#[test]
fn draws_the_same_runs_of_a_line_as_monaco() {
    for case in load(FOLDER, "encoded-tokens") {
        let theme = theme(&case.argument::<String>(0));
        let text: String = case.argument(2);
        let numbers =
            |token: &StyledToken| [token.offset, number(token.style, token.brackets_count)];
        let read = each_line(
            OPENED,
            LanguageId::new(&case.argument::<String>(1)),
            text.split('\n'),
            |tokens| {
                let styled = theme.styled(&tokens);
                styled.iter().flat_map(numbers).collect::<Vec<_>>()
            },
        );
        let read: Vec<Value> = read.into_iter().map(|(_, found)| json!(found)).collect();
        case.assert_returns(&read);
    }
}
