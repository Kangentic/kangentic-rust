//! Which color and font style a theme gives each kind of token.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::sync::LazyLock;

use serde::Deserialize;

use super::Token;

/// The two themes of monaco the app asks for, under forced colors too. When the system's contrast is switched while a
/// diff is open, monaco takes one of high contrast until the next diff, which the port does not have.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Theme {
    /// `vs`
    Light,
    /// `vs-dark`
    Dark,
}

/// What a token is to the parts of the editor that look for brackets.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TokenType {
    #[default]
    Other,
    Comment,
    String,
    Regex,
}

/// How a run of characters looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TokenStyle {
    pub token_type: TokenType,
    pub italic: bool,
    pub bold: bool,
    pub underline: bool,
    /// The number in the class `mtk<n>`.
    pub foreground: u16,
}

impl TokenStyle {
    /// Text of no kind in the theme's own color.
    pub const PLAIN: Self = Self {
        token_type: TokenType::Other,
        italic: false,
        bold: false,
        underline: false,
        foreground: 1,
    };

    /// The classes monaco gives a span of this style.
    #[must_use]
    pub fn class_name(self) -> String {
        let mut classes = format!("mtk{}", self.foreground);
        for (is_set, class) in [
            (self.italic, " mtki"),
            (self.bold, " mtkb"),
            (self.underline, " mtku"),
        ] {
            if is_set {
                classes.push_str(class);
            }
        }
        classes
    }
}

/// A token as it is drawn. It ends where the next one starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StyledToken {
    pub offset: u32,
    pub style: TokenStyle,
    pub language: super::LanguageId,
    /// Whether its brackets take part in the colors of bracket pairs.
    pub brackets_count: bool,
}

#[derive(Deserialize)]
struct RawRule {
    token: String,
    foreground: Option<String>,
    #[serde(rename = "fontStyle")]
    font_style: Option<String>,
    background: Option<String>,
}

#[derive(Deserialize)]
struct RawThemes {
    vs: Vec<RawRule>,
    #[serde(rename = "vs-dark")]
    vs_dark: Vec<RawRule>,
}

#[derive(Deserialize)]
struct Recorded<Output> {
    cases: Vec<RecordedCase<Output>>,
}

#[derive(Deserialize)]
struct RecordedCase<Output> {
    output: Output,
}

/// The one answer of a recording that takes no argument.
pub(super) fn recorded<Output: for<'json> Deserialize<'json>>(text: &str) -> Option<Output> {
    let recorded: Recorded<Output> = serde_json::from_str(text).ok()?;
    recorded.cases.into_iter().next().map(|case| case.output)
}

#[derive(Clone, Copy, Default)]
struct Look {
    italic: bool,
    bold: bool,
    underline: bool,
    foreground: u16,
}

#[derive(Default)]
struct Branch {
    look: Look,
    children: HashMap<String, Branch>,
}

impl Branch {
    fn find(&self, token: &str) -> Look {
        if token.is_empty() {
            return self.look;
        }
        let (head, tail) = token.split_once('.').unwrap_or((token, ""));
        self.children
            .get(head)
            .map_or(self.look, |child| child.find(tail))
    }

    fn insert(&mut self, token: &str, font_style: Option<&str>, foreground: u16) {
        if token.is_empty() {
            self.look = changed(self.look, font_style, foreground);
            return;
        }
        let (head, tail) = token.split_once('.').unwrap_or((token, ""));
        let look = self.look;
        let child = self
            .children
            .entry(head.to_owned())
            .or_insert_with(|| Branch {
                look,
                children: HashMap::new(),
            });
        child.insert(tail, font_style, foreground);
    }
}

fn changed(mut look: Look, font_style: Option<&str>, foreground: u16) -> Look {
    if let Some(style) = font_style {
        let has = |name: &str| style.split(' ').any(|part| part == name);
        (look.italic, look.bold, look.underline) = (has("italic"), has("bold"), has("underline"));
    }
    if foreground != 0 {
        look.foreground = foreground;
    }
    look
}

/// The colors of a theme by their number. The first is number 1.
#[derive(Default)]
struct Colors(Vec<String>);

impl Colors {
    fn number(&mut self, color: Option<&str>) -> u16 {
        let Some(color) = color else { return 0 };
        let color = color.to_ascii_lowercase();
        let index = self
            .0
            .iter()
            .position(|known| *known == color)
            .unwrap_or_else(|| {
                self.0.push(color);
                self.0.len() - 1
            });
        u16::try_from(index + 1).unwrap_or(0)
    }
}

struct TokenTheme {
    root: Branch,
    colors: Colors,
}

impl TokenTheme {
    fn new(mut rules: Vec<RawRule>) -> Self {
        rules.sort_by(|left, right| left.token.cmp(&right.token));
        let mut colors = Colors::default();
        let mut root = Branch::default();
        for rule in &rules {
            let foreground = colors.number(rule.foreground.as_deref());
            colors.number(rule.background.as_deref());
            root.insert(&rule.token, rule.font_style.as_deref(), foreground);
        }
        Self { root, colors }
    }
}

static THEMES: LazyLock<(TokenTheme, TokenTheme)> = LazyLock::new(|| {
    let raw = recorded(include_str!("../../fixtures/token-themes.json")).unwrap_or(RawThemes {
        vs: Vec::new(),
        vs_dark: Vec::new(),
    });
    (TokenTheme::new(raw.vs), TokenTheme::new(raw.vs_dark))
});

impl Theme {
    fn tokens(self) -> &'static TokenTheme {
        match self {
            Self::Light => &THEMES.0,
            Self::Dark => &THEMES.1,
        }
    }

    /// The class monaco puts on an editor in this theme, next to `monaco-editor`.
    #[must_use]
    pub fn class_name(self) -> &'static str {
        match self {
            Self::Light => "vs",
            Self::Dark => "vs-dark",
        }
    }

    /// The colors of text, by the number in `mtk<n>` less one.
    #[must_use]
    pub fn colors(self) -> &'static [String] {
        &self.tokens().colors.0
    }

    #[must_use]
    pub fn style_of(self, kind: &str) -> TokenStyle {
        let look = self.tokens().root.find(kind);
        TokenStyle {
            token_type: type_of(kind),
            italic: look.italic,
            bold: look.bold,
            underline: look.underline,
            foreground: look.foreground,
        }
    }

    /// The tokens of a line as this theme draws them. Two in a row that look the same are one.
    #[must_use]
    pub fn styled(self, tokens: &[Token]) -> Vec<StyledToken> {
        let mut styled: Vec<StyledToken> = Vec::with_capacity(tokens.len());
        for token in tokens {
            let next = StyledToken {
                offset: token.offset,
                style: self.style_of(&token.kind),
                language: token.language,
                brackets_count: token.brackets_count,
            };
            let joins = !token.starts_run
                && styled.last().is_some_and(|last| {
                    (last.style, last.language, last.brackets_count)
                        == (next.style, next.language, next.brackets_count)
                });
            if !joins {
                styled.push(next);
            }
        }
        styled
    }

    /// The rules for the classes of [`TokenStyle::class_name`]. Monaco has one theme at a time for the whole page.
    #[must_use]
    pub fn style_sheet(self) -> String {
        let mut rules = String::new();
        for (index, color) in self.colors().iter().enumerate() {
            let _ = writeln!(rules, ".mtk{} {{ color: #{color}; }}", index + 1);
        }
        rules.push_str(
            ".mtki { font-style: italic; }\n.mtkb { font-weight: bold; }\n\
             .mtku { text-decoration: underline; text-underline-position: under; }\n\
             .mtks { text-decoration: line-through; }\n\
             .mtks.mtku { text-decoration: underline line-through; text-underline-position: under; }",
        );
        rules
    }
}

/// `/\b(comment|string|regex|regexp)\b/`
fn type_of(kind: &str) -> TokenType {
    kind.split(|character: char| !(character.is_ascii_alphanumeric() || character == '_'))
        .find_map(|word| match word {
            "comment" => Some(TokenType::Comment),
            "string" => Some(TokenType::String),
            "regex" | "regexp" => Some(TokenType::Regex),
            _ => None,
        })
        .unwrap_or_default()
}
