//! A language's grammar, made ready to run. A port of `monarchCompile.js` and `monarchCommon.js`.
//!
//! The grammars are monaco's own, as `fixtures/tokens.ts` reads them. A regular expression in one is its source.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use serde_json::Value;

use super::js_regex::{JsRegex, escape};

/// A grammar monaco would refuse. None of its own is one.
#[derive(Debug, thiserror::Error)]
#[error("{language}: {problem}")]
pub(crate) struct GrammarError {
    language: String,
    problem: String,
}

pub(crate) struct Bracket {
    pub(crate) token: String,
    pub(crate) open: String,
    pub(crate) close: String,
}

pub(crate) struct Grammar {
    pub(crate) include_line_feed: bool,
    pub(crate) ignore_case: bool,
    pub(crate) postfix: String,
    pub(crate) default_action: Action,
    pub(crate) start: String,
    pub(crate) brackets: Vec<Bracket>,
    states: HashMap<String, usize>,
    rules: Vec<Vec<Rule>>,
}

pub(crate) struct Rule {
    pub(crate) pattern: Pattern,
    pub(crate) only_at_line_start: bool,
    pub(crate) action: Action,
}

pub(crate) enum Action {
    Give(Outcome),
    Do(Box<Step>),
    /// One action for each group of the match.
    Groups(Vec<Action>),
    Choose(Choice),
}

/// What an action says a piece of text is.
pub(crate) enum Outcome {
    /// `@rematch`: the text is looked at again in the next state.
    Again,
    /// `@brackets`, and what follows it.
    Brackets(String),
    Kind(Arc<str>),
    /// With parts of the match in it.
    Template(String),
}

pub(crate) struct Step {
    pub(crate) outcome: Outcome,
    pub(crate) next: Option<Next>,
    pub(crate) switch_to: Option<String>,
    pub(crate) go_back: usize,
    pub(crate) embedded: Option<Embedded>,
}

pub(crate) enum Next {
    Push,
    Pop,
    PopAll,
    To(String),
}

pub(crate) enum Embedded {
    Leave,
    Enter(String),
}

pub(crate) struct Choice {
    cases: Vec<Case>,
    pub(crate) ends_embedded: bool,
}

struct Case {
    test: Option<Test>,
    value: Action,
}

enum Test {
    AtEnd,
    Guard(Subject, Tester),
}

/// What a guard looks at.
enum Subject {
    Whole,
    Group(usize),
    /// A part of the state's name, or all of it for 0.
    State(usize),
}

enum Tester {
    Words(HashSet<String>, bool),
    Matches(Pattern, bool),
    /// The original forgets the `!` of a `!~` here.
    MatchesTemplate(String),
    Is(String, bool),
    IsTemplate(String, bool),
}

/// What was matched, for the actions that look at it.
pub(crate) struct Matched<'text> {
    pub(crate) whole: &'text str,
    /// The whole match and its groups. A group that took no part is `None`.
    pub(crate) groups: Vec<Option<&'text str>>,
}

/// A state's name, and the regular expression a pattern is there.
type ForState = (String, Arc<JsRegex>);

/// A regular expression that is made when it is first needed. One that names `$S1` depends on the state.
pub(crate) struct Pattern {
    source: String,
    ignore_case: bool,
    by_state: bool,
    fixed: [OnceLock<Option<Arc<JsRegex>>>; 2],
    last: [Mutex<Option<ForState>>; 2],
}

/// Where a pattern has to match.
#[derive(Clone, Copy)]
pub(crate) enum Place {
    AtStart,
    Anywhere,
}

impl Pattern {
    fn new(source: String, ignore_case: bool, may_depend_on_state: bool) -> Self {
        Self {
            by_state: may_depend_on_state && state_part(&source).is_some(),
            source,
            ignore_case,
            fixed: [OnceLock::new(), OnceLock::new()],
            last: [Mutex::new(None), Mutex::new(None)],
        }
    }

    fn compile(&self, source: &str, place: Place) -> Option<Arc<JsRegex>> {
        let regex = match place {
            Place::AtStart => JsRegex::new(&format!("^(?:{source})"), self.ignore_case),
            Place::Anywhere => JsRegex::new(source, self.ignore_case),
        };
        regex.map(Arc::new)
    }

    /// The regular expression, or nothing where the source is no pattern.
    pub(crate) fn regex(&self, state: &str, place: Place) -> Option<Arc<JsRegex>> {
        let index = match place {
            Place::AtStart => 0,
            Place::Anywhere => 1,
        };
        if !self.by_state {
            return self.fixed[index]
                .get_or_init(|| self.compile(&self.source, place))
                .clone();
        }
        let mut last = self.last[index]
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some((known, regex)) = last.as_ref()
            && known == state
        {
            return Some(Arc::clone(regex));
        }
        let regex = self.compile(&with_state(&self.source, state, self.ignore_case), place)?;
        *last = Some((state.to_owned(), Arc::clone(&regex)));
        Some(regex)
    }
}

impl Choice {
    /// The first action whose test holds.
    pub(crate) fn choose(
        &self,
        grammar: &Grammar,
        matched: &Matched<'_>,
        state: &str,
        at_end: bool,
    ) -> Option<&Action> {
        self.cases
            .iter()
            .find(|case| match &case.test {
                None => true,
                Some(Test::AtEnd) => at_end,
                Some(Test::Guard(subject, tester)) => {
                    let subject = match subject {
                        Subject::Whole => Some(matched.whole),
                        Subject::Group(index) => matched.groups.get(*index).copied().flatten(),
                        Subject::State(index) => state_parts(state, *index),
                    };
                    tester.holds(grammar, subject.unwrap_or(""), matched, state)
                }
            })
            .map(|case| &case.value)
    }
}

impl Tester {
    fn holds(&self, grammar: &Grammar, subject: &str, matched: &Matched<'_>, state: &str) -> bool {
        match self {
            Self::Words(words, wanted) => {
                let found = if grammar.ignore_case {
                    words.contains(&subject.to_lowercase())
                } else {
                    words.contains(subject)
                };
                found == *wanted
            }
            Self::Matches(pattern, wanted) => {
                let regex = pattern.regex(state, Place::Anywhere);
                regex.is_some_and(|regex| regex.find(subject).is_some()) == *wanted
            }
            Self::MatchesTemplate(template) => {
                let source = grammar.filled(template, matched, state);
                JsRegex::new(&format!("^{source}$"), grammar.ignore_case)
                    .is_some_and(|regex| regex.find(subject).is_some())
            }
            Self::Is(text, wanted) => (subject == text) == *wanted,
            Self::IsTemplate(template, wanted) => {
                (subject == grammar.filled(template, matched, state)) == *wanted
            }
        }
    }
}

/// `$S0` is a state's whole name, and `$S1` its first part.
fn state_parts(state: &str, index: usize) -> Option<&str> {
    match index {
        0 => Some(state),
        _ => state.split('.').nth(index - 1),
    }
}

/// Where the first `$S1` of a text is, and what number it has.
fn state_part(text: &str) -> Option<(std::ops::Range<usize>, usize)> {
    text.match_indices('$').find_map(|(start, _)| {
        let rest = text[start + 1..].strip_prefix(['s', 'S'])?;
        let digits = leading_digits(rest)?;
        Some((start..start + 2 + digits.len(), digits.parse().ok()?))
    })
}

/// `\d\d?`
fn leading_digits(text: &str) -> Option<&str> {
    let count = text.bytes().take(2).take_while(u8::is_ascii_digit).count();
    (count > 0).then(|| &text[..count])
}

/// `substituteMatchesRe`
fn with_state(source: &str, state: &str, ignore_case: bool) -> String {
    let mut filled = String::new();
    let mut rest = source;
    while let Some((place, index)) = state_part(rest) {
        filled.push_str(&rest[..place.start]);
        filled.push_str(&escape(&fix_case(
            state_parts(state, index).unwrap_or(""),
            ignore_case,
        )));
        rest = &rest[place.end..];
    }
    filled + rest
}

fn fix_case(text: &str, ignore_case: bool) -> String {
    if ignore_case {
        text.to_lowercase()
    } else {
        text.to_owned()
    }
}

/// `sanitize`: what may stand in the name of a class.
fn sanitized(kind: &str) -> String {
    kind.replace(['&', '<', '>', '\'', '"', '_'], "-")
}

/// What a finished text of an action stands for.
fn settled(text: &str, postfix: &str) -> Outcome {
    if text == "@rematch" {
        return Outcome::Again;
    }
    if let Some(ending) = text.strip_prefix("@brackets") {
        return Outcome::Brackets(ending.to_owned());
    }
    let postfix = if text.is_empty() { "" } else { postfix };
    Outcome::Kind(Arc::from(sanitized(&format!("{text}{postfix}"))))
}

impl Grammar {
    /// `substituteMatches`: `$0` to `$99` are groups, `$#` the whole match, `$S0` to `$S99` parts of the state.
    pub(crate) fn filled(&self, template: &str, matched: &Matched<'_>, state: &str) -> String {
        let mut filled = String::with_capacity(template.len());
        let mut rest = template;
        while let Some(start) = rest.find('$') {
            filled.push_str(&rest[..start]);
            let after = &rest[start + 1..];
            let taken = if after.starts_with('$') {
                filled.push('$');
                1
            } else if after.starts_with('#') {
                filled.push_str(&fix_case(matched.whole, self.ignore_case));
                1
            } else if let Some(digits) = leading_digits(after) {
                match matched.groups.get(digits.parse().unwrap_or(usize::MAX)) {
                    Some(Some(group)) => filled.push_str(&fix_case(group, self.ignore_case)),
                    // A group that took no part in the match is spelled out in JavaScript.
                    Some(None) => filled.push_str("undefined"),
                    None => {}
                }
                digits.len()
            } else if let Some(digits) = after.strip_prefix(['s', 'S']).and_then(leading_digits) {
                let part = state_parts(state, digits.parse().unwrap_or(usize::MAX));
                filled.push_str(&fix_case(part.unwrap_or(""), self.ignore_case));
                1 + digits.len()
            } else {
                filled.push('$');
                0
            };
            rest = &after[taken..];
        }
        filled + rest
    }

    pub(crate) fn settled(&self, text: &str) -> Outcome {
        settled(text, &self.postfix)
    }

    /// The class of a bracket, or nothing where the text is none.
    pub(crate) fn bracket_kind(&self, text: &str, ending: &str) -> Option<Arc<str>> {
        let text = fix_case(text, self.ignore_case);
        let bracket = self
            .brackets
            .iter()
            .find(|bracket| !text.is_empty() && (bracket.open == text || bracket.close == text))?;
        Some(Arc::from(sanitized(&format!("{}{ending}", bracket.token))))
    }

    /// `findRules`: the rules of a state, or those of the state its name starts with.
    pub(crate) fn rules_of(&self, state: &str) -> Option<usize> {
        let mut name = state;
        while !name.is_empty() {
            if let Some(rules) = self.states.get(name) {
                return Some(*rules);
            }
            name = &name[..name.rfind('.')?];
        }
        None
    }

    pub(crate) fn rules(&self, index: usize) -> &[Rule] {
        self.rules.get(index).map_or(&[], Vec::as_slice)
    }

    /// Every pattern has to be one Rust can read. For the test, since each is made only when it is needed.
    #[cfg(test)]
    pub(super) fn unreadable(&self) -> Vec<String> {
        let patterns = self.rules.iter().flatten().map(|rule| &rule.pattern);
        patterns
            .filter(|pattern| {
                pattern.regex("a.b.c", Place::AtStart).is_none()
                    || pattern.regex("a.b.c", Place::Anywhere).is_none()
            })
            .map(|pattern| pattern.source.clone())
            .collect()
    }

    pub(crate) fn compile(language: &str, json: &Value) -> Result<Self, GrammarError> {
        Compiler::new(language, json).compile()
    }
}

struct Compiler<'json> {
    language: &'json str,
    json: &'json Value,
    ignore_case: bool,
    postfix: String,
    default_token: String,
}

impl<'json> Compiler<'json> {
    fn new(language: &'json str, json: &'json Value) -> Self {
        let text = |name: &str| json[name].as_str().map(str::to_owned);
        Self {
            language,
            json,
            ignore_case: json["ignoreCase"].as_bool().unwrap_or(false),
            postfix: text("tokenPostfix").unwrap_or_else(|| format!(".{language}")),
            default_token: text("defaultToken").unwrap_or_else(|| "source".to_owned()),
        }
    }

    fn error(&self, problem: impl Into<String>) -> GrammarError {
        GrammarError {
            language: self.language.to_owned(),
            problem: problem.into(),
        }
    }

    fn compile(self) -> Result<Grammar, GrammarError> {
        let tokenizer = self.json["tokenizer"]
            .as_object()
            .ok_or_else(|| self.error("no tokenizer"))?;
        let mut states = HashMap::new();
        let mut rules = Vec::with_capacity(tokenizer.len());
        for (name, raw) in tokenizer {
            let mut own = Vec::new();
            self.add_rules(&mut own, raw)?;
            states.insert(name.clone(), rules.len());
            rules.push(own);
        }
        let start = self.json["start"]
            .as_str()
            .or_else(|| tokenizer.keys().next().map(String::as_str));
        Ok(Grammar {
            include_line_feed: self.json["includeLF"].as_bool().unwrap_or(false),
            ignore_case: self.ignore_case,
            default_action: Action::Give(self.outcome(&self.default_token, false)),
            start: start
                .ok_or_else(|| self.error("no first state"))?
                .to_owned(),
            brackets: self.brackets()?,
            states,
            rules,
            postfix: self.postfix,
        })
    }

    fn brackets(&self) -> Result<Vec<Bracket>, GrammarError> {
        let bracket = |token: &str, open: &str, close: &str| Bracket {
            token: format!("{token}{}", self.postfix),
            open: fix_case(open, self.ignore_case),
            close: fix_case(close, self.ignore_case),
        };
        let Some(raw) = self.json["brackets"].as_array() else {
            return Ok(vec![
                bracket("delimiter.curly", "{", "}"),
                bracket("delimiter.square", "[", "]"),
                bracket("delimiter.parenthesis", "(", ")"),
                bracket("delimiter.angle", "<", ">"),
            ]);
        };
        raw.iter()
            .map(|raw| {
                let parts = if raw.is_array() {
                    [&raw[2], &raw[0], &raw[1]]
                } else {
                    [&raw["token"], &raw["open"], &raw["close"]]
                };
                match parts.map(Value::as_str) {
                    [Some(token), Some(open), Some(close)] => Ok(bracket(token, open, close)),
                    _ => Err(self.error("a bracket with a part missing")),
                }
            })
            .collect()
    }

    fn add_rules(&self, rules: &mut Vec<Rule>, raw: &Value) -> Result<(), GrammarError> {
        for raw in raw.as_array().into_iter().flatten() {
            if let Some(include) = raw["include"].as_str() {
                let name = include.strip_prefix('@').unwrap_or(include);
                let included = &self.json["tokenizer"][name];
                if included.is_null() {
                    return Err(self.error(format!("no state {include} to include")));
                }
                self.add_rules(rules, included)?;
                continue;
            }
            let (regex, action, next) = if raw.is_array() {
                (&raw[0], &raw[1], raw[2].as_str())
            } else {
                (&raw["regex"], &raw["action"], None)
            };
            let regex = regex
                .as_str()
                .ok_or_else(|| self.error("a rule with no pattern"))?;
            let at_line_start = regex.strip_prefix('^');
            rules.push(Rule {
                pattern: Pattern::new(
                    self.expanded(at_line_start.unwrap_or(regex))?,
                    self.ignore_case,
                    true,
                ),
                only_at_line_start: at_line_start.is_some(),
                action: self.action(action, next)?,
            });
        }
        Ok(())
    }

    /// Puts the grammar's own patterns in the place of their names: `@digits`.
    fn expanded(&self, source: &str) -> Result<String, GrammarError> {
        const LITERAL: &str = "\u{1}";
        let mut source = source.replace("@@", LITERAL);
        for _ in 0..5 {
            let mut expanded = String::with_capacity(source.len());
            let mut rest = source.as_str();
            let mut had_name = false;
            while let Some(start) = rest.find('@') {
                expanded.push_str(&rest[..start]);
                rest = &rest[start + 1..];
                let length = rest
                    .find(|character: char| {
                        !(character.is_ascii_alphanumeric() || character == '_')
                    })
                    .unwrap_or(rest.len());
                if length == 0 {
                    expanded.push('@');
                    continue;
                }
                had_name = true;
                let part = self.json[&rest[..length]]
                    .as_str()
                    .ok_or_else(|| self.error(format!("no pattern {}", &rest[..length])))?;
                if !part.is_empty() {
                    expanded.extend(["(?:", part, ")"]);
                }
                rest = &rest[length..];
            }
            expanded.push_str(rest);
            source = expanded;
            if !had_name {
                break;
            }
        }
        Ok(source.replace(LITERAL, "@"))
    }

    fn outcome(&self, text: &str, may_have_parts: bool) -> Outcome {
        if may_have_parts && text.contains('$') {
            return Outcome::Template(text.to_owned());
        }
        settled(text, &self.postfix)
    }

    fn action(&self, raw: &Value, next: Option<&str>) -> Result<Action, GrammarError> {
        if raw.is_null() || raw == "" && next.is_none() {
            return Ok(Action::Give(Outcome::Kind(Arc::from(""))));
        }
        if let Some(token) = raw.as_str() {
            // Only an object's token can name parts of the match, and a rule with a next state makes one.
            return match next {
                None => Ok(Action::Give(self.outcome(token, false))),
                Some(_) => self.step(token, next, &Value::Null),
            };
        }
        if let Some(actions) = raw.as_array() {
            let actions = actions.iter().map(|action| self.action(action, None));
            return Ok(Action::Groups(actions.collect::<Result<_, _>>()?));
        }
        if let Some(token) = raw["token"].as_str() {
            return self.step(token, next.or_else(|| raw["next"].as_str()), raw);
        }
        let cases = raw["cases"]
            .as_object()
            .ok_or_else(|| self.error("an action that does nothing"))?;
        self.choice(cases)
    }

    fn step(&self, token: &str, next: Option<&str>, raw: &Value) -> Result<Action, GrammarError> {
        let next = next.filter(|next| !next.is_empty()).map(|next| match next {
            "@push" => Next::Push,
            "@pop" => Next::Pop,
            "@popall" => Next::PopAll,
            _ => Next::To(next.strip_prefix('@').unwrap_or(next).to_owned()),
        });
        let go_back = raw["goBack"].as_u64().unwrap_or(0);
        Ok(Action::Do(Box::new(Step {
            outcome: self.outcome(token, true),
            next,
            switch_to: raw["switchTo"]
                .as_str()
                .filter(|state| !state.is_empty())
                .map(str::to_owned),
            go_back: usize::try_from(go_back)
                .map_err(|_| self.error("a step back that is too long"))?,
            embedded: raw["nextEmbedded"]
                .as_str()
                .filter(|language| !language.is_empty())
                .map(|language| match language {
                    "@pop" => Embedded::Leave,
                    other => Embedded::Enter(other.to_owned()),
                }),
        })))
    }

    fn choice(&self, raw: &serde_json::Map<String, Value>) -> Result<Action, GrammarError> {
        let mut cases = Vec::with_capacity(raw.len());
        let mut ends_embedded = false;
        for (key, value) in raw {
            let value = self.action(value, None)?;
            ends_embedded |= match &value {
                Action::Do(step) => match &step.embedded {
                    Some(Embedded::Leave) => true,
                    Some(Embedded::Enter(language)) => language == "@popall",
                    None => false,
                },
                Action::Choose(choice) => choice.ends_embedded,
                Action::Give(_) | Action::Groups(_) => false,
            };
            let test = match key.as_str() {
                "@default" | "@" | "" => None,
                "@eos" => Some(Test::AtEnd),
                other => Some(self.guard(other)?),
            };
            cases.push(Case { test, value });
        }
        Ok(Action::Choose(Choice {
            cases,
            ends_embedded,
        }))
    }

    /// `createGuard`: `$1~pattern`, `$S2==name`, `@keywords` and the like.
    fn guard(&self, key: &str) -> Result<Test, GrammarError> {
        let is_word = |text: &str| {
            text.bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
        };
        let (subject, rest) = read_subject(key);
        let (operator, pattern) = if rest.is_empty() {
            ("!=", "")
        } else if is_word(rest) {
            ("==", rest)
        } else {
            ["@", "!@", "~", "!~", "==", "!="]
                .into_iter()
                .find_map(|operator| Some((operator, rest.strip_prefix(operator)?)))
                .unwrap_or(("~", rest))
        };
        let wanted = !operator.starts_with('!');
        let words = |words: Vec<String>| {
            let words = words.iter().map(|word| fix_case(word, self.ignore_case));
            Tester::Words(words.collect(), wanted)
        };
        let is_template = pattern.contains('$');
        let tester = match operator {
            "~" | "!~" if pattern.split('|').all(is_word) => {
                words(pattern.split('|').map(str::to_owned).collect())
            }
            "@" | "!@" => {
                let list: Option<Vec<String>> = self.json[pattern].as_array().and_then(|list| {
                    list.iter()
                        .map(|word| word.as_str().map(str::to_owned))
                        .collect()
                });
                words(list.ok_or_else(|| self.error(format!("no list {pattern}")))?)
            }
            "~" | "!~" if is_template => Tester::MatchesTemplate(pattern.to_owned()),
            "~" | "!~" => {
                let source = self.expanded(&format!("^{pattern}$"))?;
                Tester::Matches(Pattern::new(source, self.ignore_case, false), wanted)
            }
            _ if is_template => Tester::IsTemplate(fix_case(pattern, self.ignore_case), wanted),
            _ => Tester::Is(fix_case(pattern, self.ignore_case), wanted),
        };
        Ok(Test::Guard(subject, tester))
    }
}

/// What the start of a guard says it looks at, and the rest of the guard: `/^\$(([sS]?)(\d\d?)|#)(.*)$/`.
fn read_subject(key: &str) -> (Subject, &str) {
    let Some(after) = key.strip_prefix('$') else {
        return (Subject::Whole, key);
    };
    if let Some(rest) = after.strip_prefix('#') {
        return (Subject::Whole, rest);
    }
    let of_state = after.strip_prefix(['s', 'S']);
    let numbered = of_state.unwrap_or(after);
    let Some(digits) = leading_digits(numbered) else {
        return (Subject::Whole, key);
    };
    let index = digits.parse().unwrap_or(0);
    let subject = if of_state.is_some() {
        Subject::State(index)
    } else {
        Subject::Group(index)
    };
    (subject, &numbered[digits.len()..])
}
