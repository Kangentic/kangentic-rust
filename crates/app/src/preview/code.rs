//! What of a Rust file the compiler makes something of: all but its comments, its layout and the tests inside it.
//!
//! A changed comment gives another program all the same, because each panic names its line in it. Nobody has to start the app again
//! for that. Where this is in doubt it says that the code is another one, and somebody restarts for nothing.

/// Written before a module of tests.
const FOR_TESTS: &[u8] = b"#[cfg(test)]";

/// The code of a file, with one space wherever something was left out.
pub fn code_of(text: &[u8]) -> Vec<u8> {
    let mut reader = Reader {
        text,
        at: 0,
        code: Vec::with_capacity(text.len()),
        is_apart: false,
        inside_tests: 0,
    };
    while reader.at < text.len() {
        reader.step();
    }
    reader.code
}

struct Reader<'a> {
    text: &'a [u8],
    at: usize,
    code: Vec<u8>,
    /// Something was left out before the next part.
    is_apart: bool,
    /// How many braces are open since the module of tests began.
    inside_tests: usize,
}

impl Reader<'_> {
    fn step(&mut self) {
        let rest = self.text.get(self.at..).unwrap_or_default();
        let Some(&first) = rest.first() else { return };
        if first.is_ascii_whitespace() {
            self.leave_out(1);
        } else if rest.starts_with(b"//") {
            self.leave_out(line(rest));
        } else if rest.starts_with(b"/*") {
            self.leave_out(comment(rest));
        } else if let Some(length) = self.starts_word().then(|| raw_text(rest)).flatten() {
            self.take(length);
        } else if first == b'"' {
            self.take(quoted(rest, b'"'));
        } else if first == b'\'' {
            self.take(letter(rest));
        } else {
            self.brace(first);
        }
    }

    fn leave_out(&mut self, length: usize) {
        self.at += length;
        self.is_apart = true;
    }

    fn take(&mut self, length: usize) {
        let part = self.text.get(self.at..self.at + length);
        self.at += length;
        if self.inside_tests > 0 {
            return;
        }
        if std::mem::take(&mut self.is_apart) && !self.code.is_empty() {
            self.code.push(b' ');
        }
        self.code.extend_from_slice(part.unwrap_or_default());
    }

    /// One byte that is no text and no comment. A module of tests begins and ends with a brace.
    fn brace(&mut self, byte: u8) {
        match byte {
            b'{' if self.inside_tests > 0 => self.inside_tests += 1,
            b'{' if self.begins_tests() => {
                self.inside_tests = 1;
                self.at += 1;
                return;
            }
            b'}' if self.inside_tests > 0 => {
                self.inside_tests -= 1;
                self.at += 1;
                return;
            }
            _ => {}
        }
        self.take(1);
    }

    /// Whether `#[cfg(test)] mod name` was the last thing. What is between the two can only be another attribute.
    fn begins_tests(&mut self) -> bool {
        let Some(named) = self.code.iter().rposition(|&byte| byte == b']') else {
            return false;
        };
        let module = self.code.get(named + 1..).unwrap_or_default();
        let is_module = module
            .strip_prefix(b" mod ")
            .is_some_and(|name| name.iter().all(|&byte| is_of_a_word(byte)));
        if !is_module {
            return false;
        }
        let before = self.code.get(..=named).unwrap_or_default();
        let Some(begins) = before
            .windows(FOR_TESTS.len())
            .rposition(|part| part == FOR_TESTS)
        else {
            return false;
        };
        let between = before.get(begins..).unwrap_or_default();
        // Nothing that ends an item, or the attribute was of another one.
        if between.iter().any(|byte| b";{}".contains(byte)) {
            return false;
        }
        self.code.truncate(begins);
        self.is_apart = self.code.pop_if(|last| *last == b' ').is_some();
        true
    }

    /// Whether a word can begin here, so an `r` is the mark of a raw text and not the end of a name.
    fn starts_word(&self) -> bool {
        let before = self.at.checked_sub(1).and_then(|at| self.text.get(at));
        before.is_none_or(|&before| !is_of_a_word(before))
    }
}

fn is_of_a_word(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || !byte.is_ascii()
}

fn line(rest: &[u8]) -> usize {
    let end = rest.iter().position(|&byte| byte == b'\n');
    end.unwrap_or(rest.len())
}

/// One comment can hold another.
fn comment(rest: &[u8]) -> usize {
    let (mut at, mut open) = (0, 0_usize);
    while at < rest.len() {
        let here = rest.get(at..).unwrap_or_default();
        if here.starts_with(b"/*") {
            open += 1;
            at += 2;
        } else if here.starts_with(b"*/") {
            open -= 1;
            at += 2;
            if open == 0 {
                return at;
            }
        } else {
            at += 1;
        }
    }
    rest.len()
}

/// The length of `r"..."`, `br#"..."#` and the like, when one begins here.
fn raw_text(rest: &[u8]) -> Option<usize> {
    let marked = [&b"br"[..], b"cr", b"r"];
    let mark = marked.into_iter().find(|mark| rest.starts_with(mark))?;
    let after = rest.get(mark.len()..)?;
    let hashes = after.iter().take_while(|&&byte| byte == b'#').count();
    if after.get(hashes) != Some(&b'"') {
        return None;
    }
    let begins = mark.len() + hashes + 1;
    let mut end = vec![b'#'; hashes + 1];
    if let Some(quote) = end.first_mut() {
        *quote = b'"';
    }
    let inside = rest.get(begins..)?;
    let ends = inside.windows(end.len()).position(|part| part == end);
    Some(ends.map_or(rest.len(), |ends| begins + ends + end.len()))
}

/// From one quote to the next that has no backslash before it.
fn quoted(rest: &[u8], quote: u8) -> usize {
    let mut at = 1;
    while let Some(&byte) = rest.get(at) {
        if byte == b'\\' {
            at += 2;
        } else if byte == quote {
            return at + 1;
        } else {
            at += 1;
        }
    }
    rest.len()
}

/// A letter such as `'"'`, or only the quote of a lifetime.
fn letter(rest: &[u8]) -> usize {
    let Some(&next) = rest.get(1) else { return 1 };
    if next == b'\\' {
        return quoted(rest, b'\'');
    }
    let length = match next {
        0..=0x7f => 1,
        0x80..=0xdf => 2,
        0xe0..=0xef => 3,
        _ => 4,
    };
    if rest.get(1 + length) == Some(&b'\'') {
        length + 2
    } else {
        1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn code(text: &str) -> String {
        String::from_utf8(code_of(text.as_bytes())).unwrap()
    }

    #[test]
    fn comments_and_layout_are_no_code() {
        let bare = "fn one() { two(); }";
        for text in [
            "fn one() { two(); }",
            "//! About it.\nfn one() { two(); }\n",
            "/// What it does.\nfn one() {\r\n    two(); // now\n}",
            "fn one() { /* a /* b */ c */ two(); }",
        ] {
            assert_eq!(code(text), bare, "{text:?}");
        }
    }

    #[test]
    fn what_looks_like_a_comment_in_a_text_is_code() {
        for (one, other) in [
            (r#"a("// one");"#, r#"a("// two");"#),
            (r#"a("\" // one");"#, r#"a("\" // two");"#),
            (r##"a(r#"" /* one"#);"##, r##"a(r#"" /* two"#);"##),
            (r#"a(br"\", b"// one");"#, r#"a(br"\", b"// two");"#),
            (r#"a('"', "// one");"#, r#"a('"', "// two");"#),
            (r"a('\'', '/', 1);", r"a('\'', '/', 2);"),
            ("fn a<'a>(b: &'a str) { 1 }", "fn a<'a>(b: &'a str) { 2 }"),
            ("a('é', 1)", "a('é', 2)"),
            ("let r#type = 1;", "let r#type = 2;"),
            ("let bar = \"  a\";", "let bar = \" a\";"),
        ] {
            assert_ne!(code(one), code(other));
            assert_eq!(code(&format!("{one} // more")), code(one));
        }
    }

    #[test]
    fn tests_inside_a_file_are_not_in_the_program() {
        let with = |tests: &str| format!("fn one() {{}}\n{tests}\nfn two() {{}}");
        let bare = code(&with(""));
        for tests in [
            "#[cfg(test)]\nmod tests { fn a() { if b { \"}\"; '}' } } }",
            "#[cfg(test)]\n#[path = \"b.rs\"]\nmod tests { /* } */ }",
        ] {
            assert_eq!(code(&with(tests)), bare, "{tests}");
        }
        // These are.
        for code_of_it in [
            "mod tests { fn a() {} }",
            "#[cfg(test)]\nuse a::b;\nmod inner { fn a() {} }",
            "#[cfg(test)]\nfn a() {}\n#[path = \"b.rs\"]\nmod inner { fn a() {} }",
            "#[cfg(windows)]\nmod inner { fn a() {} }",
        ] {
            assert!(code(&with(code_of_it)).contains("{ fn a() {} }"));
        }
    }

    /// Half a file is there while somebody saves it.
    #[test]
    fn a_file_that_ends_early_is_read_to_its_end() {
        for text in [
            "/* a",
            "\"a\\",
            "r#\"a",
            "'",
            "'\\",
            "#[cfg(test)] mod a {",
            "a /",
        ] {
            assert!(code_of(text.as_bytes()).len() <= text.len(), "{text}");
        }
    }

    /// It has everything in it that the reader knows.
    #[test]
    fn this_file_without_its_tests_ends_with_its_last_function() {
        let code = code(include_str!("code.rs"));
        assert!(code.starts_with("const FOR_TESTS"));
        assert!(code.ends_with("length + 2 } else { 1 } }"), "{code}");
    }
}
