//! What the check of the tests finds, and what it leaves alone. The made-up crates here are only text.

use std::fs;

use kangentic_repo_tools::safety::crates::{Dependency, RustCrate, RustFile, dependencies_of};
use kangentic_repo_tools::safety::reach::{Unsafe, unsafe_tests};

use crate::run;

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
fn follows_a_name_through_every_crate_between_and_says_the_line() {
    let top = "\n\nfn a() {}\n#[test]\nfn drawn() { draws(); }";
    let found = unsafe_tests(&[
        made_up("top", top, &[("middle", false)]),
        made_up("middle", "pub fn draws() { opens(); }", &[("low", false)]),
        made_up("low", "pub fn opens() { open(); }", &[("pty", false)]),
        made_up("pty", "pub fn open() { CommandBuilder::new(shell); }", &[]),
    ]);
    let found: Vec<_> = found
        .iter()
        .map(|one| (one.test.as_str(), one.line, one.via.as_str()))
        .collect();
    assert_eq!(found, [("drawn", 5, "draws")]);
}

#[test]
fn knows_every_way_to_start_or_end_a_process() {
    for code in [
        "CreateProcessW(a);",
        "CreateProcessAsUserW(a);",
        "ShellExecuteW(a);",
        "ShellExecuteExW(a);",
        "pair.slave.spawn_command(a);",
        "posix_spawn(a);",
        "posix_spawnp(a);",
        "execvp(a);",
        "execve(a);",
        "TerminateJobObject(a, 1);",
        "GenerateConsoleCtrlEvent(0, a);",
        "nix::sys::signal::kill(a, b);",
        "signal::killpg(a, b);",
        "Fence::here().end_held(a);",
        "Fence::here().signal(a, b);",
        "portable_pty::x(); child.kill();",
        "OpenProcess(a); child.start_kill();",
        "sysinfo::x(); child.kill_with(a);",
        // Git may start, and what comes after it may not.
        r#"Command::new("git"); Command::new("claude");"#,
        r#"Command::new("git-shell");"#,
    ] {
        let test = format!("#[test] fn does() {{ {code} }}");
        assert_eq!(caught(&test), ["does"], "{code}");
    }
    for code in [r#"Command::new("git.exe");"#, "child.kill();", "a.stop();"] {
        let test = format!("fn stop() {{ execve(a); }} #[test] fn does() {{ {code} }}");
        assert_eq!(caught(&test), NONE, "{code}");
    }
}

#[test]
fn knows_a_test_by_its_attributes_and_reads_past_its_signature() {
    let body = "{ Command::new(x); }";
    for attribute in ["#[rstest]", "#[test_case(1)]", "#[tokio::test]"] {
        assert_eq!(caught(&format!("{attribute} fn a() {body}")), ["a"]);
    }
    let on_windows = "#[test] #[cfg_attr(windows, ignore = \"needs the VM\")]";
    assert_eq!(caught(&format!("{on_windows} fn a() {body}")), NONE);
    assert_eq!(caught(&format!("#[test] fn a() -> [u8; 4] {body}")), ["a"]);
}

#[test]
fn accepts_a_written_reason_and_not_an_empty_one() {
    let own = "#[test]\nfn own() { Command::new(exe).spawn(); }";
    let with_reason = format!("// runs-here: starts only this test program\n{own}");
    assert_eq!(caught(&with_reason), NONE);
    assert_eq!(caught(&format!("// runs-here:\n{own}")), ["own"]);
    // The words of the code below are no reason.
    let more = "// runs-here:\n#[test]\n#[cfg(unix)]\nasync fn own() { Command::new(exe); }";
    assert_eq!(caught(more), ["own"]);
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
    for address in [r#""[::]""#, r#""0.0.0.0:80""#, "INADDR_ANY"] {
        let test = format!("#[test] fn all() {{ bind({address}); }}");
        assert_eq!(caught(&test), ["all"], "{address}");
    }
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

// runs-here: it starts only this program, which reads the files of a made-up checkout.
#[test]
fn reads_every_crate_of_a_checkout_and_every_file_of_a_crate() {
    let root = tempfile::tempdir().unwrap();
    let write = |file: &str, text: &str| {
        let path = root.path().join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    };
    let check = || {
        let ended = run(root.path(), &["safety", root.path().to_str().unwrap()], "");
        (ended.code, ended.stdout, ended.stderr)
    };
    // One in the folder of all crates is no crate, and hides none.
    write("crates/Cargo.toml", "[workspace]\n");
    write(
        "crates/main/pty/host/Cargo.toml",
        "name = \"kangentic-pty\"\n",
    );
    write(
        "crates/main/pty/host/src/deep/open.rs",
        "pub fn open() { CommandBuilder::new(shell); }",
    );
    let user = "autotests = false\nname = \"user\"\n[dependencies]\ndioxus.workspace = true\nkangentic-pty.workspace = true\n[[test]]\npath = \"tests/main.rs\"\n";
    write("crates/user/Cargo.toml", user);
    write("crates/user/tests/main.rs", "mod deep;");
    write("crates/user/tests/deep/mod.rs", "mod opens;");
    write("crates/user/tests/deep/opens.rs", "#[test] fn is_fine() {}");
    let (code, says, errors) = check();
    assert_eq!((code, errors.as_str()), (0, ""));
    assert!(says.starts_with("safety: no test that runs here"));
    write(
        "crates/user/tests/deep/opens.rs",
        "#[test] fn opens() { open(); }",
    );
    let (code, says, errors) = check();
    assert_eq!((code, says.as_str()), (1, ""));
    let wanted = "safety: crates/user/tests/deep/opens.rs:1: opens can start or end a process, through open\n";
    assert!(errors.starts_with(wanted), "{errors}");
    write(
        "crates/user/tests/deep/opens.rs",
        "fn Row() -> Element { assert!(a); }",
    );
    let (code, says, errors) = check();
    assert_eq!((code, says.as_str()), (1, ""));
    assert!(errors.starts_with("safety: crates/user/tests/deep/opens.rs:1: this claim runs"));
    write("crates/user/tests/deep/opens.rs", "");
    write("crates/user/tests/lost.rs", "");
    let (code, _, errors) = check();
    assert_eq!(code, 1);
    assert!(errors.starts_with("safety: crates/user/tests/lost.rs: no test program has it"));
}

// runs-here: it starts only this program, which finds nothing to read.
#[test]
fn does_not_pass_a_folder_that_has_no_crates_to_read() {
    let root = tempfile::tempdir().unwrap();
    let ended = run(root.path(), &["safety", root.path().to_str().unwrap()], "");
    assert_eq!((ended.code, ended.stdout.as_str()), (1, ""));
    assert!(ended.stderr.starts_with("safety: "), "{}", ended.stderr);
}

mod claims {
    use super::{RustCrate, made_up};
    use kangentic_repo_tools::safety::claims::swallowed_claims;

    /// A crate that draws, with this code.
    fn drawing(text: &str) -> RustCrate {
        RustCrate {
            manifest: "[dependencies]\ndioxus.workspace = true\n".to_owned(),
            ..made_up("one", text, &[])
        }
    }

    /// The lines of the claims that are found in it.
    fn lines(text: &str) -> Vec<usize> {
        let found = swallowed_claims(&[drawing(text)]);
        let line = |claim: &String| {
            let rest = claim.strip_prefix("crates/one/src/lib.rs:")?;
            rest.split(':').next()?.parse().ok()
        };
        found
            .iter()
            .map(|claim| line(claim).unwrap_or_else(|| panic!("{claim}")))
            .collect()
    }

    #[test]
    fn finds_a_claim_where_something_is_drawn() {
        for drawn in [
            "#[component]\nfn Row(at: usize) -> Element {\n    assert!(at > 0);\n}",
            "\nfn row<T>(at: T) -> dioxus::prelude::Element where T: Clone {\n    debug_assert_eq!(at, 1);\n}",
            "impl Screens for Fake {\n    fn row(&self) -> Element {\n        case.assert_returns(&1); }\n}",
            "\nfn use_row() {\n    assert_ne!(at, 0);\n}",
            "fn on() {\n    let row = use_hook(|| (made(),\n        assert_matches!(at, 1)));\n}",
            "fn on() {\n    use_hook_with_cleanup(|| {\n        assert!(at); }, drop);\n}",
            "fn on() {\n    use_hook::<Rc<Row>>(|| {\n        assert!(at); made() });\n}",
            // A page whose component has no name.
            "#[test] fn row() {\n    let page = VirtualDom::new(|| {\n        assert!(at); rsx! {} });\n}",
            "#[test] fn row() {\n    VirtualDom::new_with_props(|at| {\n        assert!(at); rsx! {} }, 1);\n}",
        ] {
            assert_eq!(lines(drawn), [3], "{drawn}");
        }
        let two = "fn row() -> Element { use_hook(|| assert!(a)); }\nfn more() -> Element { assert!(a);\nassert!(b) }";
        assert_eq!(lines(two), [1, 2, 3]);
    }

    #[test]
    fn leaves_a_claim_alone_that_fails_its_test() {
        for counts in [
            // Beside the component and behind the hook.
            "fn Row() -> Element { rsx! {} }\n#[test] fn row() { assert!(drawn()); }",
            "#[test] fn row() { draw(|| { use_hook(|| made()); }); assert!(drawn()); }",
            // It takes something that draws, and draws nothing itself.
            "fn compare(draw: impl Fn() -> Element) { assert_eq!(drawn(draw), 1); }",
            "fn made() -> impl Fn() -> Element { assert!(ready()); || rsx! {} }",
            // A test, whatever its name begins with, and what is done with a page.
            "#[test]\nfn use_of_a_key_is_noted() { assert!(a); }",
            "#[test] fn row() { VirtualDom::new(Row).in_scope(ScopeId::ROOT, || assert!(a)); }",
            "trait Screens { fn row(&self) -> Element; }\nfn check() { assert!(a); }",
            // A panic on purpose, a comment and a text.
            "fn Row() -> Element { panic!(\"on purpose\") }",
            "fn Row() -> Element { /* assert!(a) */ say(\"assert!(a)\") }",
        ] {
            assert_eq!(lines(counts), [0; 0], "{counts}");
        }
        // This crate draws nothing, so its `use_` is no hook.
        let plain = made_up("one", "fn use_link() { assert!(a); }", &[]);
        assert_eq!(swallowed_claims(&[plain]), [""; 0]);
    }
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
