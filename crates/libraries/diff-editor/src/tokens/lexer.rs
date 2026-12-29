//! Runs a grammar over a line. A port of `monarchLexer.js`.

use std::sync::Arc;

use super::grammar::{Action, Embedded, Grammar, Matched, Next, Outcome, Place, Rule};
use super::{Known, LanguageId, LineState, Token, tokenize_part};

/// A lexer that has gone deeper than this gives up on the line.
const MAX_STACK: usize = 100;

/// Why the lexer gave up on a line. Monaco throws there, and the caller goes on as if the line had no tokens.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("the grammar has no way on from here")]
pub struct Stuck;

/// The states a line is in, the outermost first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stack {
    states: Vec<Arc<str>>,
    embedded: Option<Box<EmbeddedState>>,
}

/// The language inside this one, and where it is itself.
#[derive(Clone, Debug, PartialEq, Eq)]
struct EmbeddedState {
    language: LanguageId,
    state: LineState,
}

/// Collects the tokens of a line, the ones of languages inside it included.
#[derive(Default)]
pub(super) struct Collector {
    pub(super) tokens: Vec<Token>,
    language: LanguageId,
    /// Whether the next token joins the last one when it is the same.
    joins: bool,
}

impl Collector {
    fn emit(&mut self, offset: u32, kind: &Arc<str>) {
        if self.joins
            && self
                .tokens
                .last()
                .is_some_and(|last| last.language == self.language && last.kind == *kind)
        {
            return;
        }
        self.tokens.push(Token {
            offset,
            kind: Arc::clone(kind),
            language: self.language,
            brackets_count: true,
            starts_run: !self.joins,
        });
        self.joins = true;
    }
}

impl Stack {
    pub(super) fn start(grammar: &Grammar) -> Self {
        Self {
            states: vec![Arc::from(grammar.start.as_str())],
            embedded: None,
        }
    }

    fn state(&self) -> Arc<str> {
        self.states.last().map_or_else(|| Arc::from(""), Arc::clone)
    }

    fn replace(&mut self, state: String) {
        self.states.pop();
        self.states.push(Arc::from(state));
    }
}

/// What a line is read with.
pub(super) struct Lexer<'line> {
    pub(super) known: Known,
    pub(super) language: LanguageId,
    pub(super) grammar: &'static Grammar,
    pub(super) offsets: &'line super::Offsets,
    pub(super) collector: &'line mut Collector,
}

impl Lexer<'_> {
    /// Reads a line, or the part of it from `base` on. `text` is that part.
    pub(super) fn read(
        &mut self,
        text: &str,
        base: usize,
        has_end_of_line: bool,
        stack: Stack,
    ) -> Result<Stack, Stuck> {
        if stack.embedded.is_some() {
            self.read_embedded(text, base, has_end_of_line, stack)
        } else {
            self.read_own(text, base, has_end_of_line, stack)
        }
    }

    /// Where the language inside this one ends on this line.
    fn end_of_embedded(&self, text: &str, state: &str) -> Result<Option<usize>, Stuck> {
        let rules = self.grammar.rules_of(state).ok_or(Stuck)?;
        let mut end: Option<usize> = None;
        let mut can_end = false;
        for rule in self.grammar.rules(rules) {
            let ends = match &rule.action {
                Action::Do(step) => matches!(step.embedded, Some(Embedded::Leave)),
                Action::Choose(choice) => choice.ends_embedded,
                Action::Give(_) | Action::Groups(_) => false,
            };
            if !ends {
                continue;
            }
            can_end = true;
            let regex = rule.pattern.regex(state, Place::Anywhere);
            let Some(found) = regex.and_then(|regex| regex.find(text)) else {
                continue;
            };
            if (found.start == 0 || !rule.only_at_line_start)
                && end.is_none_or(|end| found.start < end)
            {
                end = Some(found.start);
            }
        }
        if can_end { Ok(end) } else { Err(Stuck) }
    }

    fn read_embedded(
        &mut self,
        text: &str,
        base: usize,
        has_end_of_line: bool,
        mut stack: Stack,
    ) -> Result<Stack, Stuck> {
        let end = self.end_of_embedded(text, &stack.state())?;
        let Some(end) = end else {
            let embedded = stack.embedded.as_mut().ok_or(Stuck)?;
            embedded.state = self.hand_over(text, base, has_end_of_line, embedded)?;
            return Ok(stack);
        };
        if end > 0
            && let Some(embedded) = &stack.embedded
        {
            self.hand_over(&text[..end], base, false, embedded)?;
        }
        self.read_own(&text[end..], base + end, has_end_of_line, stack)
    }

    /// Lets the language inside this one read a part of the line.
    fn hand_over(
        &mut self,
        text: &str,
        base: usize,
        has_end_of_line: bool,
        embedded: &EmbeddedState,
    ) -> Result<LineState, Stuck> {
        let mut inner = Collector {
            language: embedded.language,
            ..Collector::default()
        };
        let state = tokenize_part(
            self.known,
            embedded.language,
            text,
            base,
            has_end_of_line,
            &embedded.state,
            self.offsets,
            &mut inner,
        )?;
        if embedded.state == LineState::Plain {
            // Monaco leaves the brackets out only where the whole text has no colors.
            for token in &mut inner.tokens {
                token.brackets_count = true;
            }
        }
        self.collector.tokens.append(&mut inner.tokens);
        self.collector.joins = false;
        Ok(state)
    }

    fn enter_embedded(
        &mut self,
        name: &str,
        rest: Option<(&str, usize)>,
        has_end_of_line: bool,
        mut stack: Stack,
    ) -> Result<Stack, Stuck> {
        let language = LanguageId::named(name);
        stack.embedded = Some(Box::new(EmbeddedState {
            language,
            state: LineState::start(self.known, language),
        }));
        match rest {
            Some((text, base)) => self.read_embedded(text, base, has_end_of_line, stack),
            None => Ok(stack),
        }
    }

    fn read_own(
        &mut self,
        text: &str,
        base: usize,
        has_end_of_line: bool,
        mut stack: Stack,
    ) -> Result<Stack, Stuck> {
        self.collector.language = self.language;
        let with_line_feed;
        let line = if has_end_of_line && self.grammar.include_line_feed {
            with_line_feed = format!("{text}\n");
            with_line_feed.as_str()
        } else {
            text
        };
        let mut position = 0;
        // The groups of a match that still have to be looked at, the first one last.
        let mut groups: Vec<(&Action, &str)> = Vec::new();
        let mut groups_of = Matched {
            whole: "",
            groups: vec![Some("")],
        };
        // The rules have to be asked once even on an empty line.
        let mut is_first = true;
        'pieces: while is_first || position < line.len() {
            let start = position;
            let depth = stack.states.len();
            let waiting = groups.len();
            let state = stack.state();
            let mut action: &Action = &self.grammar.default_action;
            let piece;
            if let Some((group_action, text)) = groups.pop() {
                action = group_action;
                piece = text;
            } else {
                is_first = false;
                let rules = self.grammar.rules_of(&state).ok_or(Stuck)?;
                let rest = &line[position..];
                if let Some((rule, matched)) =
                    first_match(self.grammar.rules(rules), rest, position == 0, &state)
                {
                    action = &rule.action;
                    groups_of = matched;
                } else {
                    // One character, so that the line comes to an end.
                    let one = rest
                        .chars()
                        .next()
                        .map_or("", |first| &rest[..first.len_utf8()]);
                    groups_of = Matched {
                        whole: one,
                        groups: vec![Some(one)],
                    };
                }
                piece = groups_of.whole;
            }
            position += piece.len();
            let matched = Matched {
                whole: piece,
                groups: std::mem::take(&mut groups_of.groups),
            };
            let at_end = position == line.len();
            let mut entering = None;
            let outcome = loop {
                break match action {
                    Action::Choose(choice) => {
                        action = choice
                            .choose(self.grammar, &matched, &state, at_end)
                            .unwrap_or(&self.grammar.default_action);
                        continue;
                    }
                    Action::Give(outcome) => outcome,
                    Action::Do(step) => {
                        match &step.embedded {
                            Some(Embedded::Leave) => {
                                stack.embedded.take().ok_or(Stuck)?;
                            }
                            Some(Embedded::Enter(_)) if stack.embedded.is_some() => {
                                return Err(Stuck);
                            }
                            Some(Embedded::Enter(language)) => {
                                entering = Some(self.grammar.filled(language, &matched, &state));
                            }
                            None => {}
                        }
                        if step.go_back > 0 {
                            position = back(line, position, step.go_back);
                        }
                        if let Some(template) = &step.switch_to {
                            let next = self.next_state(template, &matched, &state)?;
                            stack.replace(next);
                        } else {
                            match &step.next {
                                Some(Next::Push) if depth >= MAX_STACK => return Err(Stuck),
                                Some(Next::Push) => stack.states.push(Arc::clone(&state)),
                                Some(Next::Pop) if depth <= 1 => return Err(Stuck),
                                Some(Next::Pop) => {
                                    stack.states.pop();
                                }
                                Some(Next::PopAll) => stack.states.truncate(1),
                                Some(Next::To(template)) => {
                                    let next = self.next_state(template, &matched, &state)?;
                                    stack.states.push(Arc::from(next));
                                }
                                None => {}
                            }
                        }
                        &step.outcome
                    }
                    Action::Groups(actions) => {
                        // Every character has to be in a group, and the groups have to follow each other.
                        let total = matched.groups[1..]
                            .iter()
                            .try_fold(0, |total, group| group.map(|group| total + group.len()));
                        if !groups.is_empty()
                            || matched.groups.len() != actions.len() + 1
                            || total != Some(piece.len())
                        {
                            return Err(Stuck);
                        }
                        let of_actions =
                            matched.groups[1..].iter().map(|group| group.unwrap_or(""));
                        groups.extend(actions.iter().zip(of_actions).rev());
                        position -= piece.len();
                        groups_of = matched;
                        continue 'pieces;
                    }
                };
            };
            let filled;
            let outcome = match outcome {
                Outcome::Template(template) => {
                    filled = self
                        .grammar
                        .settled(&self.grammar.filled(template, &matched, &state));
                    &filled
                }
                settled => settled,
            };

            let mut length = piece.len();
            if matches!(outcome, Outcome::Again) {
                position -= length;
                length = 0;
            }
            // Nothing was read, so something else has to be different.
            if length == 0 && !(matches!(outcome, Outcome::Again) && entering.is_some()) {
                let moved = line.is_empty()
                    || depth != stack.states.len()
                    || *state != *stack.state()
                    || waiting != groups.len();
                if !moved {
                    return Err(Stuck);
                }
                groups_of = matched;
                continue;
            }
            let kind = match outcome {
                Outcome::Kind(kind) => Some(Arc::clone(kind)),
                Outcome::Brackets(ending) => {
                    Some(self.grammar.bracket_kind(piece, ending).ok_or(Stuck)?)
                }
                // Nothing of the line was read, and the language that starts here reads it.
                Outcome::Again | Outcome::Template(_) => None,
            };
            if let Some(kind) = kind
                && start < text.len()
            {
                self.collector.emit(self.offsets.at(base + start), &kind);
            }
            if let Some(name) = entering {
                let rest = (position < line.len())
                    .then(|| (text.get(position..).unwrap_or(""), base + position));
                return self.enter_embedded(&name, rest, has_end_of_line, stack);
            }
            groups_of = matched;
        }
        Ok(stack)
    }

    fn next_state(
        &self,
        template: &str,
        matched: &Matched<'_>,
        state: &str,
    ) -> Result<String, Stuck> {
        let name = self.grammar.filled(template, matched, state);
        let name = name.strip_prefix('@').unwrap_or(&name);
        self.grammar.rules_of(name).ok_or(Stuck)?;
        Ok(name.to_owned())
    }
}

fn first_match<'line>(
    rules: &'static [Rule],
    rest: &'line str,
    at_line_start: bool,
    state: &str,
) -> Option<(&'static Rule, Matched<'line>)> {
    rules
        .iter()
        .filter(|rule| at_line_start || !rule.only_at_line_start)
        .find_map(|rule| {
            let regex = rule.pattern.regex(state, Place::AtStart)?;
            let found = regex.find(rest)?;
            let whole = &rest[found];
            let groups = if regex.has_groups() {
                regex.groups(rest)?
            } else {
                vec![Some(whole)]
            };
            Some((rule, Matched { whole, groups }))
        })
}

/// `Math.max(0, position - count)`, where JavaScript counts a character past the first 65,536 as two.
fn back(line: &str, position: usize, count: usize) -> usize {
    let mut left = count;
    let mut characters = line[..position].char_indices().rev();
    let mut reached = position;
    while left > 0 {
        let Some((index, character)) = characters.next() else {
            return 0;
        };
        left = left.saturating_sub(character.len_utf16());
        reached = index;
    }
    reached
}

#[cfg(test)]
mod tests {
    use kangentic_port_fixtures::load;
    use serde_json::Value;

    use super::*;
    use crate::tokens::Offsets;

    fn read(grammar: &'static Grammar, lines: &[String]) -> Vec<(String, String)> {
        let mut stack = Stack::start(grammar);
        let mut found = Vec::new();
        for line in lines {
            let mut collector = Collector::default();
            let mut lexer = Lexer {
                known: Known { json: true },
                language: LanguageId::default(),
                grammar,
                offsets: &Offsets::new(line),
                collector: &mut collector,
            };
            let written = match lexer.read(line, 0, true, stack.clone()) {
                Ok(next) => {
                    stack = next;
                    let written = collector.tokens.iter().map(|token| {
                        let name = token.language.name();
                        let other = if name.is_empty() { "" } else { "@" };
                        format!("{}:{}{other}{name}", token.offset, token.kind)
                    });
                    written.collect::<Vec<_>>().join(" ")
                }
                Err(Stuck) => "stuck".to_owned(),
            };
            found.push((line.clone(), written));
        }
        found
    }

    /// What no language of monaco's asks of a grammar.
    #[test]
    fn reads_with_a_grammar_of_our_own_as_monaco_does() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "made-up-grammars") {
            let lines: Vec<String> = case.argument(1);
            match Grammar::compile("made-up", &case.argument::<Value>(0)) {
                Ok(grammar) => {
                    case.assert_returns(&read(Box::leak(Box::new(grammar)), &lines));
                }
                Err(_) => case.assert_returns(&"refused"),
            }
        }
    }
}
