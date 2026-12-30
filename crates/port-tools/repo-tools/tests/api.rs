use std::fs;
use std::process::Command;

use kangentic_repo_tools::api::items::File;

use crate::{PROGRAM, checkout, ended, run, without_own_settings};

fn show(source: &str, name: &str) -> String {
    let file = File::read(source);
    let item = file.items.iter().find(|item| item.name == name).unwrap();
    file.definition(item)
}

fn names(source: &str) -> Vec<String> {
    let of = |owner: &Option<String>| {
        owner
            .as_ref()
            .map(|owner| format!("{owner}::"))
            .unwrap_or_default()
    };
    let file = File::read(source);
    let name = |item: &kangentic_repo_tools::api::items::Item| {
        format!("{:?} {}{}", item.kind, of(&item.owner), item.name)
    };
    file.items.iter().map(name).collect()
}

#[test]
fn prints_a_type_without_its_comments_and_attributes() {
    let source = r#"
/// Why.
#[derive(Debug, Clone)]
pub struct Task {
    /// The id.
    #[serde(rename = "a]b")]
    pub id: String, // text

    pub count: u32,
}
"#;
    assert_eq!(
        show(source, "Task"),
        "pub struct Task {\n    pub id: String,\n    pub count: u32,\n}"
    );
}

#[test]
fn finds_a_type_that_a_macro_declares_with_its_texts() {
    let source = r#"
string_enum! {
    /// A state.
    pub enum State {
        On = "on",
        /// Off.
        Off = "off",
    }
}
private! { enum Hidden { One } }
pub struct After;
"#;
    assert_eq!(
        show(source, "State"),
        "pub enum State {\n    On = \"on\",\n    Off = \"off\",\n}"
    );
    assert_eq!(names(source), ["Enum State", "Struct After"]);
}

#[test]
fn prints_a_function_without_its_body_over_several_lines() {
    let source = r#"
pub fn join<T: AsRef<str>>(
    items: &[T],
    by: char,
) -> String
where
    T: Clone,
{
    let x = "}";
    x.into()
}
pub const fn next() -> u8 { 1 }
pub const unsafe fn last() -> u8 { 1 }
pub unsafe extern "C" fn outside() {}
"#;
    let join = "pub fn join<T: AsRef<str>>(\n    items: &[T],\n    by: char,\n) -> String\nwhere\n    T: Clone,";
    assert_eq!(show(source, "join"), join);
    assert_eq!(show(source, "next"), "pub const fn next() -> u8");
    assert_eq!(
        names(source),
        ["Fn join", "Fn next", "Fn last", "Fn outside"]
    );
}

#[test]
fn is_not_misled_by_brackets_in_text_characters_lifetimes_and_comments() {
    let source = r##"
pub const OPEN: char = '{';
pub const QUOTE: char = '\'';
pub const FAR: char = '\u{65e5}';
pub const RAW: &str = r#"a "quoted" { "#;
pub const BYTES: &[u8] = br"\";
pub const ESCAPED: &str = "\"{";
pub const LETTERS: &str = "日本{";
/* pub struct Gone { /* nested } */ */
// pub struct AlsoGone {
pub fn first<'a>(text: &'a str) -> &'a str { if text.starts_with('}') { text } else { "{" } }
pub struct Last;
"##;
    let constants = ["OPEN", "QUOTE", "FAR", "RAW", "BYTES", "ESCAPED", "LETTERS"];
    let mut expected: Vec<String> = constants.map(|name| format!("Const {name}")).to_vec();
    expected.extend(["Fn first".to_owned(), "Struct Last".to_owned()]);
    assert_eq!(names(source), expected);
    assert_eq!(
        show(source, "LETTERS"),
        "pub const LETTERS: &str = \"日本{\";"
    );
}

#[test]
fn lists_the_methods_and_traits_of_a_type_under_it_and_nothing_private() {
    let source = r"
pub struct Number(f64);
impl Number {
    pub fn get(self) -> f64 { self.0 }
    fn hidden(self) {}
    pub(crate) fn inside(self) {}
}
impl<T: Into<f64>> From<T> for Number { fn from(value: T) -> Self { Self(value.into()) } }
impl From<u16> for Port {}
impl<'a> Iterator for &'a mut parts::Number<'a> where for<'b> &'b str: Sized { type Item = u8; }
impl Run<dyn for<'a> Fn(&'a str)> { pub fn run(&self) {} }
pub trait Clock { fn now(&self) -> u64; }
pub(crate) struct Inside;
pub use other::Thing;
pub use crate::nowhere::Else;
pub use all::*;
macro_rules! made { () => { pub struct Never; } }
fn private() {}
#[cfg(test)]
mod tests { pub fn helper() {} }
pub mod inner { pub struct Deep; }
";
    assert_eq!(
        names(source),
        [
            "Struct Number",
            "Fn Number::get",
            "Impl Number::From<T>",
            "Impl Port::From<u16>",
            "Impl Number::Iterator",
            "Fn Run::run",
            "Trait Clock",
            "Fn Clock::now",
            "Use other::Thing",
            "Struct Deep",
        ]
    );
}

#[test]
fn prints_all_of_a_value_with_braces_and_of_a_type_that_is_never_closed() {
    for (source, name) in [
        ("pub const ORIGIN: Point = Point { x: 0 };", "ORIGIN"),
        ("pub struct Open {", "Open"),
    ] {
        assert_eq!(show(source, name), source);
    }
}

#[test]
fn a_member_with_no_semicolon_takes_nothing_past_the_end_of_its_block() {
    for (source, shown) in [
        (
            "impl A { pub const B: u8 = 1 }\npub struct C;",
            "pub const B: u8 = 1",
        ),
        (
            "pub mod a { pub const B: u8 = 1 }\npub struct C;",
            "pub const B: u8 = 1",
        ),
        (
            "pub trait A { const B: u8 = 1 }\npub struct C;",
            "const B: u8 = 1",
        ),
    ] {
        assert_eq!(show(source, "B"), shown, "{source}");
    }
}

#[test]
fn an_item_behind_something_else_on_its_line_is_still_listed() {
    let source = "extern \"C\" { fn hidden(); } pub struct Kept;\nnoted!(one); pub struct Next;";
    assert_eq!(names(source), ["Struct Kept", "Struct Next"]);
}

#[test]
fn a_macro_in_parentheses_declares_no_item() {
    let source = "quiet!(\n    pub struct Hidden;\n);\npub struct After;";
    assert_eq!(names(source), ["Struct After"]);
}

#[test]
fn says_in_which_line_an_item_is() {
    let file = File::read("pub struct First;\n\npub struct Third;");
    let lines: Vec<usize> = file.items.iter().map(|item| file.line_of(item)).collect();
    assert_eq!(lines, [1, 3]);
}

#[test]
fn cuts_a_long_constant_and_no_long_type() {
    let long = "x".repeat(500);
    let source = format!("pub const LONG: &str = \"{long}\";\npub struct Wide {{ {long}: u8 }}\n");
    let shown = show(&source, "LONG");
    assert!(shown.ends_with("xx\n... (526 characters)"), "{shown}");
    assert_eq!(shown.lines().next().unwrap().len(), 400);
    assert!(show(&source, "Wide").ends_with(": u8 }"));
}

#[test]
fn a_file_that_ends_in_the_middle_of_something_is_read_too() {
    for source in [
        "pub fn open(",
        "pub struct A { x: \"",
        "/* a",
        "#[",
        "#",
        "pub",
        "impl",
        "r#\"a",
        "'",
        "pub use a::\u{e9}",
        "pub mod a { \u{e9}",
        "impl A { \u{e9}",
        "made! { pub \u{e9}",
    ] {
        File::read(source)
            .items
            .iter()
            .for_each(|item| assert!(!item.name.is_empty()));
    }
}

// runs-here: it starts only this program, which reads the source of this crate.
#[test]
fn shows_a_crate_of_this_repo() {
    let api = |words: &[&str]| {
        run(
            &checkout(),
            &[&["api", "port-tools/repo-tools"], words].concat(),
            "",
        )
    };
    let all = api(&[]);
    assert_eq!(all.code, 0, "{}", all.stderr);
    let line = "api/items.rs: Kind, Item, File\n";
    assert!(all.stdout.contains(line), "{}", all.stdout);
    assert!(
        all.stdout
            .ends_with("\nDefinitions: cargo tools api port-tools/repo-tools <Name>...\n")
    );

    let file = api(&["File", "File::line_of", "answer()"]).stdout;
    for part in [
        "(File)\npub fn line_of(&self, item: &Item) -> usize\n\n",
        "// members of File\n  pub fn read(text: &str) -> Self\n",
        "/src/bash_guard.rs:",
        "\npub fn answer(input: &str) -> Option<String>\n",
    ] {
        assert!(file.contains(part), "{part} is not in {file}");
    }

    let half = api(&["File", "Nothing"]);
    assert_eq!(half.code, 0);
    assert!(
        half.stderr
            .starts_with("api: found no public Nothing in port-tools/repo-tools.")
    );
    let nothing = api(&["Nothing", "File::nothing"]);
    assert_eq!((nothing.code, nothing.stdout.as_str()), (1, ""));
    assert!(
        nothing
            .stderr
            .starts_with("api: found no public Nothing, File::nothing in ")
    );

    let nowhere = run(&checkout(), &["api", "port-tools/nowhere"], "");
    let says = (nowhere.code, nowhere.stderr.as_str());
    assert_eq!(says, (1, "api: no crates/port-tools/nowhere/src\n"));
    let usage = run(&checkout(), &["api"], "");
    assert!(usage.code == 1 && usage.stderr.contains("usage: cargo tools api"));
}

// runs-here: it starts only git and this program, in a repository of its own.
#[test]
fn shows_the_crate_as_a_branch_has_it_and_not_as_it_is_now() {
    let root = tempfile::tempdir().unwrap();
    let put = |place: &str, text: &str| {
        let path = root.path().join(place);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    };
    let git = |words: &[&str]| {
        let status = without_own_settings(&mut Command::new("git"))
            .args(["-c", "user.name=Dev", "-c", "user.email=dev@example.com"])
            .args(["-c", "core.hooksPath=none"])
            .args(words)
            .current_dir(root.path())
            .status()
            .unwrap();
        assert!(status.success(), "git {words:?}");
    };
    fs::create_dir_all(root.path().join("crates/port-tools/repo-tools")).unwrap();
    put("crates/one/src/lib.rs", "pub fn before() {}\n");
    git(&["init", "-q"]);
    git(&["add", "-A"]);
    git(&["commit", "-q", "-m", "first"]);
    put("crates/one/src/lib.rs", "pub fn now() {}\n");
    let api = |words: &[&str]| {
        let mut command = Command::new(PROGRAM);
        command.arg("api").args(words).current_dir(root.path());
        ended(without_own_settings(&mut command), "")
    };

    let now = api(&["one"]);
    assert!(now.stdout.starts_with("lib.rs: now()\n"), "{}", now.stderr);
    let of_the_branch = api(&["--from", "HEAD", "one"]);
    assert_eq!(
        of_the_branch.stdout,
        "lib.rs: before()\n\nDefinitions: cargo tools api --from HEAD one <Name>...\n",
        "{}",
        of_the_branch.stderr
    );
    assert_eq!(api(&["--from", "nothing", "one"]).code, 1);
}

#[test]
fn the_mark_at_the_start_of_a_file_hides_no_item() {
    let source = "\u{feff}pub struct First { a: u8 }\npub struct Second;";
    assert_eq!(names(source), ["Struct First", "Struct Second"]);
}
