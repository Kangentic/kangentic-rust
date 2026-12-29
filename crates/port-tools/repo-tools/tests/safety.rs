//! What the check of the tests finds, and what it leaves alone. The made-up crates here are only text.

use kangentic_repo_tools::safety::crates::{Dependency, RustCrate, RustFile, dependencies_of};
use kangentic_repo_tools::safety::reach::{Unsafe, unsafe_tests};

fn made_up(name: &str, text: &str, depends_on: &[(&str, bool)]) -> RustCrate {
    let dependency = |(name, is_only_in_tests): &(&str, bool)| Dependency {
        name: (*name).to_owned(),
        is_only_in_tests: *is_only_in_tests,
    };
    RustCrate {
        name: name.to_owned(),
        depends_on: depends_on.iter().map(dependency).collect(),
        files: vec![RustFile {
            path: format!("crates/{name}/src/lib.rs"),
            text: text.to_owned(),
        }],
        ..RustCrate::default()
    }
}

/// The names of the tests that are found in one crate with this code.
fn caught(text: &str) -> Vec<String> {
    let tests = unsafe_tests(&[made_up("one", text, &[])]);
    tests.into_iter().map(|one| one.test).collect()
}

const NONE: [&str; 0] = [];

#[test]
fn finds_a_test_that_starts_a_program_and_leaves_git_and_ignored_tests_alone() {
    let plain = r#"#[test] fn starts() { Command::new("claude").spawn(); }"#;
    assert_eq!(caught(plain), ["starts"]);
    let whole_path =
        "#[tokio::test]\nasync fn starts() { tokio::process::Command::new(program).spawn(); }";
    assert_eq!(caught(whole_path), ["starts"]);
    assert_eq!(
        caught(r#"#[test] fn git() { Command::new("git").arg("status"); }"#),
        NONE
    );
    let ignored =
        r#"#[test] #[ignore = "needs the VM"] fn starts() { Command::new("claude").spawn(); }"#;
    assert_eq!(caught(ignored), NONE);
}

#[test]
fn finds_a_test_that_ends_a_process() {
    let by_windows = "#[test] fn ends() { unsafe { TerminateProcess(handle, 1) }; }";
    assert_eq!(caught(by_windows), ["ends"]);
    assert_eq!(
        caught("#[test] fn ends() { libc::kill(pid, 9); }"),
        ["ends"]
    );
    let by_a_library = "use sysinfo::System;\n#[test] fn ends() { process.kill(); }";
    assert_eq!(caught(by_a_library), ["ends"]);
}

#[test]
fn knows_the_door_that_every_end_goes_through() {
    assert_eq!(
        caught("#[test] fn ends() { Fence::here().end(pid, None); }"),
        ["ends"]
    );
    let helped = "fn stop() { Fence::here()\n    .hold_tree(pid); }\n#[test] fn ends() { stop(); }";
    assert_eq!(caught(helped), ["ends"]);
    let kept =
        "#[test] fn ends() { let fence = Fence::around(&guard); fence.signal_group(pid, kill); }";
    assert_eq!(caught(kept), ["ends"]);
    assert_eq!(
        caught("#[test] fn asks() { Fence::here().is_of_a_preview(); }"),
        NONE
    );
    assert_eq!(caught("#[test] fn reads() { let at = found.end(); }"), NONE);
}

#[test]
fn follows_a_test_through_a_helper_and_through_the_type_that_does_the_work() {
    let real = r#"struct SystemProcesses;
impl Processes for SystemProcesses { fn end(&self, pid: u32) { Command::new("taskkill"); } }
"#;
    let direct = format!("{real}#[test] fn uses_it() {{ reap(&SystemProcesses); }}");
    assert_eq!(caught(&direct), ["uses_it"]);
    let helped = format!(
        "{real}fn host() -> Host {{ Host::new(SystemProcesses) }}\n#[test] fn uses_helper() {{ host().stop(); }}"
    );
    assert_eq!(caught(&helped), ["uses_helper"]);
}

#[test]
fn lets_a_test_use_a_fake_whatever_its_methods_are_called() {
    let fake = "trait Processes { fn kill(&self); }
impl Processes for Fake { fn kill(&self) { self.log.push(1); } }
fn reap(p: &dyn Processes) { p.kill(); }
#[test] fn fake() { reap(&Fake); }";
    assert_eq!(caught(fake), NONE);
}

#[test]
fn follows_a_type_from_a_crate_it_depends_on_and_from_no_other() {
    let owner = "pub struct SystemPty;
impl<T> SystemPty<T> where T: Fn() -> u8 { pub fn open() { CommandBuilder::new(shell); } }";
    let user = "#[test] fn opens() { SystemPty::open(); }";
    let found = |depends_on: &[(&str, bool)]| {
        unsafe_tests(&[
            made_up("pty", owner, &[]),
            made_up("user", user, depends_on),
        ])
    };
    let wanted = Unsafe {
        file: "crates/user/src/lib.rs".to_owned(),
        line: 1,
        test: "opens".to_owned(),
        does: "start or end a process",
        via: "SystemPty".to_owned(),
    };
    assert_eq!(found(&[("pty", false)]), [wanted]);
    assert_eq!(found(&[]), []);
}

#[test]
fn keeps_what_only_the_tests_of_a_crate_use_away_from_the_crates_above_it() {
    let manifest = "[dependencies]
kangentic-a.workspace = true
serde = \"1\"

[target.'cfg(windows)'.dev-dependencies]
kangentic-b = { workspace = true }

[dev-dependencies]
kangentic-a.workspace = true
kangentic-pty.workspace = true
";
    let named = dependencies_of(manifest);
    let named: Vec<_> = named
        .iter()
        .map(|one| (one.name.as_str(), one.is_only_in_tests))
        .collect();
    let wanted = [
        ("kangentic-a", false),
        ("kangentic-b", true),
        ("kangentic-pty", true),
    ];
    assert_eq!(named, wanted);

    let middle = "pub fn draws() { open(); }\n#[test] fn opens() { open(); }";
    let found = unsafe_tests(&[
        made_up("pty", "pub fn open() { CommandBuilder::new(shell); }", &[]),
        made_up("middle", middle, &[("pty", true)]),
        made_up(
            "above",
            "#[test] fn drawn() { draws(); }",
            &[("middle", false)],
        ),
    ]);
    let names: Vec<&str> = found.iter().map(|one| one.test.as_str()).collect();
    assert_eq!(names, ["opens"]);
}

#[test]
fn accepts_a_written_reason_and_not_an_empty_one() {
    let own = "#[test]\nfn own() { Command::new(exe).spawn(); }";
    let with_reason = format!("// runs-here: starts only this test program\n{own}");
    assert_eq!(caught(&with_reason), NONE);
    assert_eq!(caught(&format!("// runs-here:\n{own}")), ["own"]);
}

// runs-here: the addresses are only text of a made-up test
#[test]
fn finds_a_test_that_listens_on_every_network_address_itself_or_through_a_helper() {
    let itself = r#"#[tokio::test] async fn all() { for address in ["::", "0.0.0.0"] { Session::start(address).await; } }"#;
    assert_eq!(caught(itself), ["all"]);
    let helped = "fn open() { TcpListener::bind((Ipv4Addr::UNSPECIFIED, 0)); }
fn both() { open(); }
#[test] fn helped() { both(); }";
    assert_eq!(caught(helped), ["helped"]);
    let ignored = r#"#[test] #[ignore = "needs the VM"] fn all() { bind("0.0.0.0:80"); }"#;
    assert_eq!(caught(ignored), NONE);
}

// runs-here: the addresses are only text of a made-up test
#[test]
fn leaves_loopback_a_split_path_and_a_server_that_may_listen_everywhere_alone() {
    assert_eq!(
        caught(r#"#[test] fn here() { TcpListener::bind("127.0.0.1:0"); }"#),
        NONE
    );
    let split = r#"fn parts(name: &str) { name.split("::"); }
#[test] fn splits() { parts("a::b"); }"#;
    assert_eq!(caught(split), NONE);
    let server = r#"fn listen() { bind(Ipv6Addr::UNSPECIFIED); }
impl Server { fn start() { listen(); } }
#[test] fn serves() { Server::start("127.0.0.1"); }"#;
    assert_eq!(caught(server), NONE);
}

#[test]
fn does_not_read_comments_strings_or_characters_as_code() {
    let text = r###"#[test] fn text() { let a = "Command::new(x) {"; let b = r#"}"Command::new(y)"#; let c = '{'; /* Command::new(z) /* } */ */ }"###;
    assert_eq!(caught(text), NONE);
    // Behind all these the next function is still read as one.
    let after = format!(
        "{text}\n{}\n#[test] fn starts() {{ Command::new(x); }}",
        r#"fn odd() { let a: &'static str = "\"{"; let b = '\''; let c = b'"'; } // }"#
    );
    assert_eq!(caught(&after), ["starts"]);
}

mod test_programs {
    use super::{RustCrate, RustFile};
    use kangentic_repo_tools::safety::programs::lost_tests;

    const JOINED: &str = "autotests = false\n[[test]]\nname = \"all\"\npath = \"tests/main.rs\"\n";

    fn with_files(name: &str, manifest: &str, files: &[(&str, &str)]) -> RustCrate {
        let file = |(file, text): &(&str, &str)| RustFile {
            path: format!("crates/{name}/{file}"),
            text: (*text).to_owned(),
        };
        RustCrate {
            name: name.to_owned(),
            manifest: manifest.to_owned(),
            files: files.iter().map(file).collect(),
            ..RustCrate::default()
        }
    }

    /// Only these files, or this line about the crate, are named.
    fn names(manifest: &str, files: &[(&str, &str)], wanted: &[&str]) {
        let lost = lost_tests(&[with_files("one", manifest, files)]);
        let is_right = lost.len() == wanted.len()
            && lost
                .iter()
                .zip(wanted)
                .all(|(line, start)| line.starts_with(start));
        assert!(is_right, "{lost:#?} and not {wanted:#?}");
    }

    #[test]
    fn finds_a_file_that_has_no_line_in_the_one_program() {
        let main = "mod common;\nmod reads;\n#[path = \"app/main.rs\"]\nmod app;";
        let files = [
            ("tests/main.rs", main),
            ("tests/common/mod.rs", ""),
            ("tests/reads.rs", ""),
            ("tests/app/main.rs", "mod fakes;"),
            ("tests/app/fakes.rs", ""),
        ];
        names(JOINED, &files, &[]);
        let one_more = [&files[..], &[("tests/writes.rs", "#[test] fn writes() {}")]].concat();
        names(
            JOINED,
            &one_more,
            &["crates/one/tests/writes.rs: no test program has it"],
        );
        let in_a_comment = main.replace("mod reads;", "// mod reads;");
        let without = [&[("tests/main.rs", in_a_comment.as_str())], &files[1..]].concat();
        names(JOINED, &without, &["crates/one/tests/reads.rs"]);
    }

    #[test]
    fn finds_a_file_with_the_name_of_a_module_that_lies_elsewhere() {
        let files = [
            ("tests/main.rs", "mod store;\nmod whole { mod inner; }"),
            ("tests/store.rs", "mod rows;"),
            ("tests/store/rows.rs", ""),
            ("tests/whole/inner.rs", ""),
        ];
        names(JOINED, &files, &[]);
        for (file, text) in [
            ("tests/old/rows.rs", "#[test] fn never_runs() {}"),
            ("tests/inner.rs", ""),
            ("tests/rows.rs", "#[path = \"store/rows.rs\"]\nmod rows;"),
        ] {
            let one_more = [&files[..], &[(file, text)]].concat();
            names(JOINED, &one_more, &[&format!("crates/one/{file}")]);
        }
    }

    #[test]
    fn takes_a_file_that_the_code_of_the_crate_or_a_test_of_another_crate_names() {
        let shared = "#[path = \"../../one/tests/common/clock.rs\"]\nmod clock;";
        let code = "#[cfg(test)]\n#[path = \"../tests/common/folders.rs\"]\nmod folders;";
        let one = || {
            let files = [
                ("src/lib.rs", code),
                ("tests/main.rs", ""),
                ("tests/common/folders.rs", ""),
                ("tests/common/clock.rs", ""),
            ];
            with_files("one", JOINED, &files)
        };
        let two = with_files("two", JOINED, &[("tests/main.rs", shared)]);
        assert_eq!(lost_tests(&[one(), two]), Vec::<String>::new());
        let alone = lost_tests(&[one()]);
        assert_eq!(alone.len(), 1);
        assert!(alone[0].starts_with("crates/one/tests/common/clock.rs"));
    }

    #[test]
    fn takes_a_file_that_a_path_names_and_a_program_of_its_own() {
        let files = [
            (
                "tests/main.rs",
                "#[path = \"common/folders.rs\"]\nmod places;",
            ),
            ("tests/common/folders.rs", ""),
            ("tests/german.rs", ""),
        ];
        let german = "[[test]]\nname = \"german\"\npath = \"tests/german.rs\"\n";
        names(&format!("{JOINED}{german}"), &files, &[]);
    }

    #[test]
    fn asks_for_one_program_when_a_crate_has_three() {
        let files = [
            ("tests/a.rs", ""),
            ("tests/b.rs", ""),
            ("tests/c/main.rs", ""),
        ];
        names("", &files[..2], &[]);
        names("", &files, &["one: 3 test programs"]);
    }
}
