//! One part of a glob, between two slashes, as the regular expression minimatch makes of it. [`match_glob`] says
//! more.
//!
//! [`match_glob`]: super::match_glob

/// `startNoTraversal`
const NO_DOTS_ALONE: &str = r"(?!(?:^|/)\.\.?(?:$|/))";
/// `startNoDot`
const NO_DOT: &str = r"(?!\.)";
/// `star2`
const STAR: &str = "[^/]*?";
/// `starNoEmpty`
const STAR_NOT_EMPTY: &str = "[^/]+?";
/// `maxExtglobRecursion`
const MAX_DEPTH: usize = 2;
/// How often `#flatten` goes over one group.
const FLATTEN_PASSES: usize = 10;

/// What a part becomes.
pub(super) enum PartPattern {
    /// A name.
    Text(String),
    Expression {
        /// The source, without the `^` and `$` around it.
        source: String,
        /// Whether it has the flag `u`.
        unicode: bool,
    },
}

impl PartPattern {
    /// `AST.fromGlob(pattern).toMMPattern()`
    pub fn of(part: &str) -> Self {
        let characters: Vec<char> = part.chars().collect();
        let mut tree = Tree::default();
        let root = tree.add(None, None);
        tree.parse(&characters, root, 0, 0);
        tree.flatten(root);
        tree.fill_negations();
        let written = tree.write(root, false);
        if written.has_magic {
            Self::Expression {
                source: written.source,
                unicode: written.unicode,
            }
        } else {
            Self::Text(written.text)
        }
    }
}

#[derive(Clone)]
enum Piece {
    Text(String),
    Group(usize),
}

/// Text with groups in it when it has no kind, and else the choices of `?(a|b)`.
struct Node {
    kind: Option<char>,
    has_magic: bool,
    unicode: bool,
    pieces: Vec<Piece>,
    parent: Option<usize>,
    /// Where it was put at first, which a flattened tree no longer agrees with.
    parent_index: usize,
    /// `#emptyExt`: whether its last choice ended without a text.
    ends_empty: bool,
}

#[derive(Default)]
struct Tree {
    nodes: Vec<Node>,
    negations: Vec<usize>,
    negations_filled: bool,
}

struct Written {
    source: String,
    /// It without the escapes, for a part that is only a name.
    text: String,
    has_magic: bool,
    unicode: bool,
}

/// `adoptionMap`: `+(+(a))` is `+(a)`.
fn may_adopt(kind: char, inner: char) -> bool {
    match kind {
        '!' | '@' => inner == '@',
        '?' => "?@".contains(inner),
        '*' => "*+?@".contains(inner),
        _ => "+@".contains(inner),
    }
}

/// `adoptionWithSpaceMap`: `@(?(a))` is `@(a|)`.
fn may_adopt_with_empty(kind: char, inner: char) -> bool {
    match kind {
        '!' | '@' => inner == '?',
        '+' => "?*".contains(inner),
        _ => false,
    }
}

/// `usurpMap`: what a group becomes that holds only this one.
fn usurped(kind: char, inner: char) -> Option<char> {
    match (kind, inner) {
        ('!', '!') => Some('@'),
        ('?', '*' | '+') | ('+', '?' | '*') => Some('*'),
        ('@', _) => Some(inner),
        _ => None,
    }
}

impl Tree {
    fn add(&mut self, kind: Option<char>, parent: Option<usize>) -> usize {
        let id = self.nodes.len();
        self.nodes.push(Node {
            kind,
            has_magic: kind.is_some(),
            unicode: false,
            pieces: Vec::new(),
            parent,
            parent_index: parent.map_or(0, |parent| self.nodes[parent].pieces.len()),
            ends_empty: false,
        });
        if kind == Some('!') && !self.negations_filled {
            self.negations.push(id);
        }
        id
    }

    fn push_text(&mut self, node: usize, text: &mut String) {
        if !text.is_empty() {
            self.nodes[node]
                .pieces
                .push(Piece::Text(std::mem::take(text)));
        }
    }

    /// `#parseAST(str, ast, pos, opt, extDepth)`: where it stopped.
    fn parse(&mut self, all: &[char], node: usize, start: usize, depth: usize) -> usize {
        let kind = self.nodes[node].kind;
        // A group starts at its `(`.
        let mut at = if kind.is_some() { start + 1 } else { start };
        let mut choice = if kind.is_some() {
            self.add(None, Some(node))
        } else {
            node
        };
        let mut choices = Vec::new();
        let mut text = String::new();
        // Where a class began, and whether it is one of what it does not name.
        let mut class: Option<(usize, bool)> = None;
        while let Some(&character) = all.get(at) {
            at += 1;
            if let Some((began, negated)) = &mut class {
                if at == *began + 1 {
                    *negated |= matches!(character, '^' | '!');
                } else if character == ']' && !(at == *began + 2 && *negated) {
                    class = None;
                }
                text.push(character);
                continue;
            }
            if character == '[' {
                class = Some((at, false));
                text.push(character);
                continue;
            }
            let opens = "!?+*@".contains(character) && all.get(at) == Some(&'(');
            let joins = kind.is_some_and(|kind| {
                may_adopt(kind, character) || may_adopt_with_empty(kind, character)
            });
            if opens && (depth <= MAX_DEPTH || joins) {
                self.push_text(choice, &mut text);
                let group = self.add(Some(character), Some(choice));
                self.nodes[choice].pieces.push(Piece::Group(group));
                at = self.parse(all, group, at, if joins { depth } else { depth + 1 });
                continue;
            }
            if kind.is_some() && character == '|' {
                self.push_text(choice, &mut text);
                choices.push(Piece::Group(choice));
                choice = self.add(None, Some(node));
                continue;
            }
            if kind.is_some() && character == ')' {
                self.nodes[node].ends_empty = text.is_empty();
                self.push_text(choice, &mut text);
                choices.push(Piece::Group(choice));
                self.nodes[node].pieces = choices;
                return at;
            }
            text.push(character);
        }
        if kind.is_none() {
            self.push_text(node, &mut text);
            return at;
        }
        // It never closed, so it is text from its first character on.
        let unread: String = all[start - 1..].iter().collect();
        let failed = &mut self.nodes[node];
        failed.kind = None;
        failed.has_magic = false;
        failed.pieces = vec![Piece::Text(unread)];
        at
    }

    /// The groups right inside a node.
    fn groups_of(&self, node: usize) -> Vec<usize> {
        let pieces = self.nodes[node].pieces.iter();
        pieces
            .filter_map(|piece| match piece {
                Piece::Group(group) => Some(*group),
                Piece::Text(_) => None,
            })
            .collect()
    }

    /// The group that is all a choice has, with its kind.
    fn only_group_of(&self, choice: usize) -> Option<(usize, char)> {
        let choice = &self.nodes[choice];
        match (choice.kind, choice.pieces.as_slice()) {
            (None, [Piece::Group(group)]) => Some((*group, self.nodes[*group].kind?)),
            _ => None,
        }
    }

    /// `#flatten()`
    fn flatten(&mut self, node: usize) {
        if self.nodes[node].kind.is_none() {
            for group in self.groups_of(node) {
                self.flatten(group);
            }
            return;
        }
        for _ in 0..FLATTEN_PASSES {
            let mut is_done = true;
            let mut index = 0;
            while index < self.nodes[node].pieces.len() {
                if let Piece::Group(choice) = self.nodes[node].pieces[index] {
                    self.flatten(choice);
                    is_done &= !self.flatten_choice(node, index, choice);
                }
                index += 1;
            }
            if is_done {
                break;
            }
        }
    }

    /// Whether the group took over what its choice holds.
    fn flatten_choice(&mut self, node: usize, index: usize, choice: usize) -> bool {
        let Some(kind) = self.nodes[node].kind else {
            return false;
        };
        let Some((inner, inner_kind)) = self.only_group_of(choice) else {
            return false;
        };
        let takes_all = self.nodes[node].pieces.len() == 1;
        if may_adopt(kind, inner_kind) || may_adopt_with_empty(kind, inner_kind) {
            if !may_adopt(kind, inner_kind) {
                let empty = self.add(None, Some(inner));
                self.nodes[inner].pieces.push(Piece::Group(empty));
            }
            let pieces = self.nodes[inner].pieces.clone();
            self.nodes[node].pieces.splice(index..=index, pieces);
        } else if let Some(kind) = usurped(kind, inner_kind).filter(|_| takes_all) {
            let pieces = self.nodes[inner].pieces.clone();
            let taken = &mut self.nodes[node];
            taken.pieces = pieces;
            taken.kind = Some(kind);
            taken.ends_empty = false;
        } else {
            return false;
        }
        for group in self.groups_of(inner) {
            self.nodes[group].parent = Some(node);
        }
        true
    }

    /// `#fillNegs()`: what follows a `!(a)` belongs to what must not follow.
    fn fill_negations(&mut self) {
        self.negations_filled = true;
        while let Some(negation) = self.negations.pop() {
            if self.nodes[negation].kind != Some('!') {
                continue;
            }
            let mut at = negation;
            while let Some(parent) = self.nodes[at].parent {
                if self.nodes[parent].kind.is_none() {
                    let mut index = self.nodes[at].parent_index + 1;
                    while let Some(piece) = self.nodes[parent].pieces.get(index).cloned() {
                        for choice in self.groups_of(negation) {
                            self.copy_in(choice, &piece);
                        }
                        index += 1;
                    }
                }
                at = parent;
            }
        }
    }

    /// `copyIn(part)`
    fn copy_in(&mut self, node: usize, piece: &Piece) {
        let copied = match piece {
            Piece::Text(text) => Piece::Text(text.clone()),
            Piece::Group(group) => {
                let copy = self.add(self.nodes[*group].kind, Some(node));
                for piece in self.nodes[*group].pieces.clone() {
                    self.copy_in(copy, &piece);
                }
                Piece::Group(copy)
            }
        };
        if !matches!(&copied, Piece::Text(text) if text.is_empty()) {
            self.nodes[node].pieces.push(copied);
        }
    }

    /// `isStart()`: whether nothing comes before it, or only what must not be there.
    fn is_start(&self, node: usize) -> bool {
        let Some(parent) = self.nodes[node].parent else {
            return true;
        };
        let before = self.nodes[parent].pieces.iter();
        self.is_start(parent)
            && before
                .take(self.nodes[node].parent_index)
                .all(|piece| matches!(piece, Piece::Group(group) if self.nodes[*group].kind == Some('!')))
    }

    /// `isEnd()`
    fn is_end(&self, node: usize) -> bool {
        let Some(parent) = self.nodes[node].parent else {
            return true;
        };
        if self.nodes[parent].kind == Some('!') {
            return true;
        }
        let is_last = self.nodes[node].parent_index + 1 == self.nodes[parent].pieces.len();
        self.is_end(parent) && (self.nodes[node].kind.is_none() || is_last)
    }

    /// `toString()`
    fn text_of(&self, node: usize) -> String {
        let pieces: Vec<String> = self.nodes[node]
            .pieces
            .iter()
            .map(|piece| match piece {
                Piece::Text(text) => text.clone(),
                Piece::Group(group) => self.text_of(*group),
            })
            .collect();
        match self.nodes[node].kind {
            Some(kind) => format!("{kind}({})", pieces.join("|")),
            None => pieces.concat(),
        }
    }

    /// `toRegExpSource(allowDot)`
    fn write(&mut self, node: usize, allows_dot: bool) -> Written {
        match self.nodes[node].kind {
            Some(kind) => self.write_group(node, kind, allows_dot),
            None => self.write_text(node, allows_dot),
        }
    }

    fn write_text(&mut self, node: usize, allows_dot: bool) -> Written {
        let (is_start, is_end) = (self.is_start(node), self.is_end(node));
        let not_empty = is_start && is_end && self.groups_of(node).is_empty();
        let mut source = String::new();
        for piece in self.nodes[node].pieces.clone() {
            let (written, has_magic, unicode) = match piece {
                Piece::Text(text) => write_glob(&text, not_empty),
                Piece::Group(group) => {
                    let written = self.write(group, allows_dot);
                    (written.source, written.has_magic, written.unicode)
                }
            };
            source.push_str(&written);
            self.nodes[node].has_magic |= has_magic;
            self.nodes[node].unicode |= unicode;
        }
        let written = &self.nodes[node];
        let is_open = |at: usize| matches!(source.as_bytes().get(at), Some(b'[' | b'.'));
        let start = match written.pieces.as_slice() {
            [Piece::Text(text)] if text == "." || text == ".." => "",
            [Piece::Text(_), ..] if is_start => {
                if (allows_dot && is_open(0))
                    || (source.starts_with(r"\.") && is_open(2))
                    || (source.starts_with(r"\.\.") && is_open(4))
                {
                    NO_DOTS_ALONE
                } else if !allows_dot && is_open(0) {
                    NO_DOT
                } else {
                    ""
                }
            }
            _ => "",
        };
        let in_negation = written
            .parent
            .is_some_and(|parent| self.nodes[parent].kind == Some('!'));
        let end = if is_end && in_negation {
            r"(?:$|\/)"
        } else {
            ""
        };
        Written {
            text: without_escapes(&source),
            source: format!("{start}{source}{end}"),
            has_magic: written.has_magic,
            unicode: written.unicode,
        }
    }

    fn write_group(&mut self, node: usize, kind: char, allows_dot: bool) -> Written {
        let mut body = self.write_choices(node, allows_dot);
        let (is_start, is_end) = (self.is_start(node), self.is_end(node));
        if is_start && is_end && body.is_empty() && kind != '!' {
            let text = self.text_of(node);
            let emptied = &mut self.nodes[node];
            emptied.pieces = vec![Piece::Text(text.clone())];
            emptied.kind = None;
            emptied.has_magic = false;
            return Written {
                source: text.clone(),
                text,
                has_magic: false,
                unicode: false,
            };
        }
        let repeats = matches!(kind, '*' | '+');
        // What comes after the first may start with a dot.
        let mut rest = if repeats && !allows_dot {
            self.write_choices(node, true)
        } else {
            String::new()
        };
        if rest == body {
            rest.clear();
        }
        if !rest.is_empty() {
            body = format!("(?:{body})(?:{rest})*?");
        }
        let no_dot = if is_start && !allows_dot { NO_DOT } else { "" };
        let source = match kind {
            '!' if self.nodes[node].ends_empty => format!("{no_dot}{STAR_NOT_EMPTY}"),
            '!' => format!("(?:(?!(?:{body})){no_dot}{STAR})"),
            '@' => format!("(?:{body})"),
            '+' if !rest.is_empty() => format!("(?:{body})"),
            '*' if !rest.is_empty() => format!("(?:{body})?"),
            kind => format!("(?:{body}){kind}"),
        };
        Written {
            source,
            text: without_escapes(&body),
            has_magic: self.nodes[node].has_magic,
            unicode: self.nodes[node].unicode,
        }
    }

    /// `#partsToRegExp(dot)`
    fn write_choices(&mut self, node: usize, allows_dot: bool) -> String {
        let mut written = Vec::new();
        for choice in self.groups_of(node) {
            let choice = self.write(choice, allows_dot);
            self.nodes[node].unicode |= choice.unicode;
            written.push(choice.source);
        }
        if self.is_start(node) && self.is_end(node) {
            written.retain(|choice| !choice.is_empty());
        }
        written.join("|")
    }
}

/// `regExpEscape(text)`
fn escaped(character: char) -> String {
    let is_special = "-[]{}()*+?.,\\^$|#".contains(character)
        || kangentic_shared_domain::js::is_space(character);
    if is_special {
        format!("\\{character}")
    } else {
        character.to_string()
    }
}

/// `unescape(text)`
fn without_escapes(source: &str) -> String {
    let mut text = String::with_capacity(source.len());
    let mut characters = source.chars();
    while let Some(character) = characters.next() {
        match character {
            '\\' => text.extend(characters.next()),
            _ => text.push(character),
        }
    }
    text
}

/// `#parseGlob(glob, hasMagic, noEmpty)`: the source, whether it is more than a name, and whether it has the
/// flag `u`.
fn write_glob(glob: &str, not_empty: bool) -> (String, bool, bool) {
    let characters: Vec<char> = glob.chars().collect();
    let only_stars = characters.iter().all(|character| *character == '*');
    let mut source = String::new();
    let (mut has_magic, mut unicode) = (false, false);
    let mut at = 0;
    while let Some(&character) = characters.get(at) {
        match character {
            '*' => {
                has_magic = true;
                if at == 0 || characters[at - 1] != '*' {
                    let star = if not_empty && only_stars {
                        STAR_NOT_EMPTY
                    } else {
                        STAR
                    };
                    source.push_str(star);
                }
            }
            '?' => {
                source.push_str("[^/]");
                has_magic = true;
            }
            '[' => {
                if let Some(class) = Class::read(&characters[at..]) {
                    source.push_str(&class.source);
                    unicode |= class.unicode;
                    has_magic |= class.has_magic;
                    at += class.length;
                    continue;
                }
                source.push_str(r"\[");
            }
            other => source.push_str(&escaped(other)),
        }
        at += 1;
    }
    (source, has_magic, unicode)
}

/// A name in a class, the characters it stands for, whether they need the flag `u`, and whether it is every
/// character but those.
const NAMED_CLASSES: [(&str, &str, bool, bool); 14] = [
    ("[:alnum:]", r"\p{L}\p{Nl}\p{Nd}", true, false),
    ("[:alpha:]", r"\p{L}\p{Nl}", true, false),
    ("[:ascii:]", r"\x00-\x7f", false, false),
    ("[:blank:]", r"\p{Zs}\t", true, false),
    ("[:cntrl:]", r"\p{Cc}", true, false),
    ("[:digit:]", r"\p{Nd}", true, false),
    ("[:graph:]", r"\p{Z}\p{C}", true, true),
    ("[:lower:]", r"\p{Ll}", true, false),
    ("[:print:]", r"\p{C}", true, false),
    ("[:punct:]", r"\p{P}", true, false),
    ("[:space:]", r"\p{Z}\t\r\n\v\f", true, false),
    ("[:upper:]", r"\p{Lu}", true, false),
    ("[:word:]", r"\p{L}\p{Nl}\p{Nd}\p{Pc}", true, false),
    ("[:xdigit:]", "A-Fa-f0-9", false, false),
];

/// `parseClass(glob, position)`
struct Class {
    source: String,
    unicode: bool,
    length: usize,
    has_magic: bool,
}

/// `braceEscape(text)`. In Rust `&&` and `~~` have a meaning in a class too.
fn escaped_in_class(character: char) -> String {
    if r"[]\-&~".contains(character) {
        format!("\\{character}")
    } else {
        character.to_string()
    }
}

impl Class {
    /// One that nothing fits, which takes the rest of the part.
    fn of_nothing(length: usize) -> Self {
        Self {
            source: "$.".to_owned(),
            unicode: false,
            length,
            has_magic: true,
        }
    }

    /// The class these characters start with, or nothing when it never closes.
    fn read(glob: &[char]) -> Option<Self> {
        let mut named = Vec::new();
        let mut left_out = Vec::new();
        // The one character it stands for, while that is all of it.
        let mut only = None;
        let mut unicode = false;
        let negated = matches!(glob.get(1), Some('!' | '^'));
        let first = if negated { 2 } else { 1 };
        let mut at = first;
        let mut range_start: Option<char> = None;
        'characters: loop {
            let character = *glob.get(at)?;
            if character == ']' && at > first {
                break;
            }
            if character == '[' {
                for (name, characters, needs_unicode, is_rest) in NAMED_CLASSES {
                    let length = name.len();
                    let is_here = glob[at..].iter().take(length).copied().eq(name.chars());
                    if !is_here {
                        continue;
                    }
                    if range_start.is_some() {
                        return Some(Self::of_nothing(glob.len()));
                    }
                    at += length;
                    let list = if is_rest { &mut left_out } else { &mut named };
                    list.push(characters.to_owned());
                    unicode |= needs_unicode;
                    only = None;
                    continue 'characters;
                }
            }
            let single = |character: char| (escaped_in_class(character), Some(character));
            let (written, one) = if let Some(start) = range_start.take() {
                at += 1;
                if character < start {
                    continue;
                }
                if character == start {
                    single(character)
                } else {
                    let (from, to) = (escaped_in_class(start), escaped_in_class(character));
                    (format!("{from}-{to}"), None)
                }
            } else if glob.get(at + 1) == Some(&'-') {
                if glob.get(at + 2) == Some(&']') {
                    at += 2;
                    (format!(r"{}\-", escaped_in_class(character)), None)
                } else {
                    range_start = Some(character);
                    at += 2;
                    continue;
                }
            } else {
                at += 1;
                single(character)
            };
            only = one.filter(|_| named.is_empty());
            named.push(written);
        }
        let length = at + 1;
        if named.is_empty() && left_out.is_empty() {
            return Some(Self::of_nothing(glob.len()));
        }
        if let Some(only) = only.filter(|_| left_out.is_empty() && !negated) {
            return Some(Self {
                source: escaped(only),
                unicode: false,
                length,
                has_magic: false,
            });
        }
        let class = |negated: bool, parts: &[String]| {
            let not = if negated { "^" } else { "" };
            match format!("[{not}{}]", parts.concat()).as_str() {
                // Any character in JavaScript, and no class in Rust.
                "[^]" => r"[\s\S]".to_owned(),
                class => class.to_owned(),
            }
        };
        let source = match (named.is_empty(), left_out.is_empty()) {
            (false, false) => format!(
                "({}|{})",
                class(negated, &named),
                class(!negated, &left_out)
            ),
            (false, true) => class(negated, &named),
            _ => class(!negated, &left_out),
        };
        Some(Self {
            source,
            unicode,
            length,
            has_magic: true,
        })
    }
}
