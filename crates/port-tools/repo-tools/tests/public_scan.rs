use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use kangentic_repo_tools::public_scan::line::{Kind, LineReader, List};
use kangentic_repo_tools::public_scan::log::{Finding, LogReader};
use kangentic_repo_tools::public_scan::{COPY, FIRST_UNCLEANED, may_go_there};
use serde_json::json;

use crate::{Ended, PROGRAM, checkout, ended, without_own_settings};

fn list() -> List {
    List {
        names: vec!["Blue-Heron-App".into()],
        weak_spots: vec![r"\bthe back door is open\b".into()],
    }
}
fn reader() -> LineReader {
    LineReader::new(&list(), "casey").unwrap()
}

// Put together here, so that no file of the repo holds one whole.
fn token() -> String {
    format!("ghp_{}", "a1B2c3D4e5F6".repeat(3))
}
fn address() -> String {
    ["pat", "somewhere.com"].join("@")
}
fn random() -> String {
    ["q8Zr2Lw9Xc4V", "b7Nm1Kj5Hg3F"].concat()
}
fn key_file() -> [String; 3] {
    [
        ["-----BEGIN", "PRIVATE KEY-----"].join(" "),
        random().repeat(3),
        ["-----END", "PRIVATE KEY-----"].join(" "),
    ]
}
fn notes() -> String {
    ["por", "t/results"].concat()
}

mod what_a_line_may_not_show {
    use super::*;

    #[track_caller]
    fn at(file: &str, line: &str, kinds: &[Kind]) {
        assert_eq!(reader().read(line, Some(file)), kinds, "{line}");
    }
    #[track_caller]
    fn is(line: &str, kinds: &[Kind]) {
        at("crates/app/src/main.rs", line, kinds);
    }

    #[test]
    fn a_home_folder_of_a_person() {
        for line in [
            r"C:\Users\casey\code",
            r#""C:\\Users\\pat\\code""#,
            "/home/pat/code",
            "/mnt/c/Users/pat/code",
            r"c:\users\pat",
            r"PS C:\Users\pat>",
            "/c/users/pat/code",
            "projects/C--Users-pat-Documents",
        ] {
            is(line, &[Kind::Home]);
        }
        is("it lies in /home/dev. projects/C--Users-dev-code", &[]);
        is(r"C:\Users\dev\code and /home/dev and /Users/<name>/x", &[]);
        is(
            "https://api.example.com/users/pat and docs/home/pat and /home/.ssh",
            &[],
        );
    }

    #[test]
    fn only_the_home_folder_of_this_computer_in_a_test_which_makes_up_names() {
        at("crates/app/fixtures/paths.json", "/home/pat/code", &[]);
        at("crates/main/git/src/queue/tests.rs", "/home/pat/code", &[]);
        at(
            "crates/main/git/src/queue/tests.rs",
            "/home/casey/code",
            &[Kind::Home],
        );
        at(
            "crates/main/git/src/contests.rs",
            "/home/pat/code",
            &[Kind::Home],
        );
        // A tool for tests, and no test.
        at("scripts/port-page/test.ts", "/home/pat/code", &[Kind::Home]);
        at(
            "crates/app/fixtures/paths.json",
            "/home/Casey/code",
            &[Kind::Home],
        );
    }

    #[test]
    fn an_address_somebody_could_have() {
        let address = address();
        is(&format!("write to {address}"), &[Kind::Address]);
        is(&format!("mailto:{address}"), &[Kind::Address]);
        is(&format!("\"one\\n{address}\""), &[Kind::Address]);
        is("the picture tray@2x.png", &[]);
        is(
            "dev@example.com git@github.com:a/b.git support@kangentic.com pat@build.test",
            &[],
        );
        is("https://user:secret@raw.somewhere.com/x", &[]);
        at(
            "THIRD_PARTY_NOTICES",
            &format!("Copyright Pat <{address}>"),
            &[],
        );
        at(
            "fonts/LICENSE-sans.txt",
            &format!("Copyright Pat <{address}>"),
            &[],
        );
        at(
            "crates/app/src/notice_store.rs",
            &format!("// {address}"),
            &[Kind::Address],
        );
    }

    #[test]
    fn a_key_and_not_a_stand_in_for_one() {
        is(&format!("token: {}", token()), &[Kind::Key]);
        is(&format!("{} xxxxxxxx", token()), &[Kind::Key]);
        for name in ["api_key", "access_token", "clientSecret"] {
            is(&format!("{name} = \"{}\"", random()), &[Kind::Key]);
        }
        is(&format!("token\u{feff}:\u{a0}'{}'", random()), &[Kind::Key]);
        is("api_key = \"0123456789abcdef0123456789\"", &[]);
        is("token = \"a-name-made-of-plain-words\"", &[]);
    }

    /// Each with its last character and without it, which is one too few.
    #[test]
    fn a_key_of_every_service() {
        let mixed = "a1B2c3D4e5F6".repeat(6);
        let upper = "Q8ZR2LW9XC4VB7NM";
        for (start, rest) in [
            ("gho_", &mixed[..36]),
            ("github_pat_", &mixed[..60]),
            ("glpat-", &mixed[..20]),
            ("sk-ant-", &mixed[..24]),
            ("AKIA", upper),
            ("xoxb-", &mixed[..20]),
            ("AIza", &mixed[..35]),
            ("lin_api_", &mixed[..32]),
            ("npm_", &mixed[..36]),
            ("ATATT3x", &mixed[..40]),
            ("cio", &mixed[..32]),
        ] {
            is(&format!("x {start}{rest} y"), &[Kind::Key]);
            is(&format!("x {start}{} y", &rest[..rest.len() - 1]), &[]);
        }
        let signed = |last: usize| {
            let part = format!("eyJ{}", &mixed[..16]);
            format!("x {part}.{part}.{} y", &mixed[..last])
        };
        is(&signed(24), &[Kind::Key]);
        is(&signed(23), &[]);
        let [head, ..] = key_file();
        is(&format!("\"{head}\\n{}\"", &mixed[..60]), &[Kind::Key]);
        is(&format!("\"{head}\\n{}\"", &mixed[..59]), &[]);
        for name in ["password", "passwd", "passphrase"] {
            is(&format!("{name}: '{}'", random()), &[Kind::Key]);
        }
    }

    #[test]
    fn a_key_behind_a_stand_in_on_the_same_line() {
        let stand_in = format!("ghp_{}", "x".repeat(36));
        is(&stand_in, &[]);
        is(&format!("{stand_in} {}", token()), &[Kind::Key]);
    }

    /// A pattern that looks around counts its steps, and a line of a JSON file can have millions.
    #[test]
    fn what_stands_at_the_end_of_a_very_long_line() {
        let list = List {
            names: Vec::new(),
            weak_spots: vec!["(?<!no )open gate".into()],
        };
        let reader = LineReader::new(&list, "casey").unwrap();
        let long = "a ".repeat(600_000);
        for (end, kind) in [
            ("/home/pat/x".to_owned(), Kind::Home),
            ("C--Users-pat-x".to_owned(), Kind::Home),
            (address(), Kind::Address),
            (format!("{}/a.md", notes()), Kind::Notes),
            ("open gate".to_owned(), Kind::WeakSpot),
        ] {
            let kinds = reader.read(&format!("{long}{end}"), Some("a.json"));
            assert_eq!(kinds, [kind], "{end}");
        }
    }

    #[test]
    fn a_pattern_of_the_list_means_what_it_means_in_javascript() {
        let finds = |words: &str, line: &str| {
            let list = List {
                names: Vec::new(),
                weak_spots: vec![words.into()],
            };
            let reader = LineReader::new(&list, "casey").unwrap();
            !reader.read(line, Some("a.md")).is_empty()
        };
        // Letters and digits are those of ASCII alone, with a look around and without one.
        for around in ["", "(?<!no )"] {
            let finds = |words: &str, line: &str| finds(&format!("{around}{words}"), line);
            assert!(finds(r"gate\W", "gate\u{65e5}"));
            assert!(!finds(r"gate\W", "gates"));
            assert!(finds(r"gate\D", "gate\u{663}"));
            assert!(finds(r"gate\B", "gates"));
            assert!(!finds(r"gate\B", "gate\u{e9}"));
            assert!(finds(r"a \<gate\>", "a <gate>"));
        }
    }

    #[test]
    fn the_name_of_another_project_however_it_is_written() {
        for name in [
            "Blue-Heron-App",
            "blue heron app",
            "BlueHeronApp",
            "blue_heron_app",
        ] {
            is(&format!("in {name}."), &[Kind::Name]);
        }
        is("BlueHeronApplication", &[]);
    }

    #[test]
    fn a_path_in_the_private_notes_and_not_a_name_that_only_looks_like_one() {
        is(&format!("see {}/start.md", notes()), &[Kind::Notes]);
        is(&format!("import '../{}/hand.mjs'", notes()), &[Kind::Notes]);
        is(
            &format!("path.join(root, '{}')", notes().replace('/', "', '")),
            &[Kind::Notes],
        );
        is(
            "crates/port-tools/results kangentic-port/tools refs/port/tools transport/results",
            &[],
        );
    }

    #[test]
    fn a_word_about_a_weak_spot_from_the_list_everywhere_and_from_here_only_in_the_text_of_a_commit()
     {
        is("// the back door is open", &[Kind::WeakSpot]);
        is("// an attacker can read it", &[]);
        assert_eq!(
            reader().read("an attacker can read it", None),
            [Kind::WeakSpot]
        );
    }

    #[test]
    fn a_pattern_of_the_list_that_looks_around_and_whose_words_end_at_other_alphabets() {
        let weak_spots = [r"\bgate\b", r"(?<!un)locked\d"]
            .map(str::to_owned)
            .to_vec();
        let list = List {
            names: Vec::new(),
            weak_spots,
        };
        let read = LineReader::new(&list, "casey").unwrap();
        for line in ["the gate", "\u{65e5}gate\u{672c}", "locked1"] {
            assert_eq!(read.read(line, Some("a.rs")), [Kind::WeakSpot], "{line}");
        }
        for line in ["gates", "unlocked1", "locked\u{0661}"] {
            assert_eq!(read.read(line, Some("a.rs")), [], "{line}");
        }
    }

    #[test]
    fn the_owner_only_in_the_text_of_a_commit_because_the_app_has_an_owner_too() {
        assert_eq!(reader().read("The owner wants it so", None), [Kind::Owner]);
        is("// the owner's yes", &[]);
    }
}

mod what_is_read_of_a_log {
    use super::*;

    fn findings(log: &str, is_before: bool) -> Vec<Finding> {
        let read = reader();
        let mut log_reader = LogReader::new(&read, is_before);
        for line in log.split('\n') {
            log_reader.take(line);
        }
        log_reader.found
    }
    fn of(log: &str) -> Vec<(Option<String>, usize, Kind)> {
        findings(log, false)
            .into_iter()
            .map(|one| {
                assert_eq!(one.commit, "abc");
                (one.file, one.line, one.kind)
            })
            .collect()
    }
    fn text(lines: &[&str]) -> String {
        format!("\u{1}abc\n{}\n\u{2}", lines.join("\n"))
    }
    fn added(file: &str, at: usize, lines: &[&str]) -> String {
        let count = lines.len();
        format!(
            "diff --git a/{file} b/{file}\n--- a/{file}\n+++ b/{file}\n@@ -1,0 +{at},{count} @@\n+{}",
            lines.join("\n+")
        )
    }

    #[test]
    fn names_the_commit_the_file_and_the_line() {
        let log = [
            text(&["a title", "", "The owner asked"]),
            added("a.rs", 7, &["fine", "/home/pat/x"]),
        ]
        .join("\n");
        assert_eq!(
            of(&log),
            [(None, 3, Kind::Owner), (Some("a.rs".into()), 8, Kind::Home)]
        );
    }

    #[test]
    fn leaves_out_what_a_commit_takes_away() {
        let log = format!(
            "{}\n+++ b/a.rs\n@@ -3,1 +3,1 @@\n-/home/pat/x\n+/home/dev/x",
            text(&["a title"])
        );
        assert_eq!(of(&log), []);
    }

    #[test]
    fn takes_an_added_line_that_looks_like_a_header_for_what_it_is() {
        let log = format!(
            "{}\n{}",
            text(&["a title"]),
            added("a.patch", 1, &["++ b/other.rs", "/home/pat/x"])
        );
        assert_eq!(of(&log), [(Some("a.patch".into()), 2, Kind::Home)]);
    }

    #[test]
    fn finds_a_key_on_the_lines_below_its_head_and_no_head_alone() {
        let key = key_file();
        let lines: Vec<&str> = key.iter().map(String::as_str).collect();
        assert_eq!(
            of(&format!(
                "{}\n{}",
                text(&["a title"]),
                added("a.pem", 1, &lines)
            )),
            [(Some("a.pem".into()), 2, Kind::Key)]
        );
        assert_eq!(
            of(&format!(
                "{}\n{}",
                text(&["a title"]),
                added("a.rs", 1, &[lines[0], "is what it begins with"])
            )),
            []
        );
    }

    #[test]
    fn knows_the_people_of_a_commit_and_lets_their_addresses_be() {
        assert_eq!(
            of(&format!("\u{1}abc\u{1f}Pat {}\na title\n\u{2}", address())),
            []
        );
        let named = ["pat", "blue-heron-app.com"].join("@");
        assert_eq!(
            of(&format!("\u{1}abc\u{1f}Pat {named}\na title\n\u{2}")),
            [(None, 0, Kind::Name)]
        );
    }

    #[test]
    fn leaves_the_private_notes_alone_while_they_are_still_in_the_repo_and_stops_them_afterwards() {
        let log = format!(
            "{}\n{}",
            text(&["a title"]),
            added(
                &format!("{}/a.md", notes()),
                1,
                &["The owner asked", "/home/pat/x"]
            )
        );
        assert_eq!(findings(&log, true), []);
        assert_eq!(
            of(&log)
                .into_iter()
                .map(|(_, _, kind)| kind)
                .collect::<Vec<_>>(),
            [Kind::NotesFile, Kind::Home]
        );
    }
}

/// `old` and `older` are of the history that was never cleaned.
#[test]
fn a_push_of_the_old_history_goes_to_the_archive_alone_and_the_clean_one_anywhere() {
    let contains = |tip: &str, _: &str| tip.starts_with("old");
    assert!(may_go_there("old", Some("older"), contains));
    assert!(!may_go_there("old", Some("clean"), contains));
    assert!(!may_go_there("old", None, contains));
    assert!(may_go_there("clean", None, contains));
    assert!(may_go_there("clean", Some("clean"), contains));
}

/// The shell that git runs a hook with. On Windows it lies beside git, and often not on the path.
fn shell() -> PathBuf {
    if !cfg!(windows) {
        return "sh".into();
    }
    let asked = Command::new("git").arg("--exec-path").output().unwrap();
    let place = PathBuf::from(String::from_utf8(asked.stdout).unwrap().trim());
    place.ancestors().nth(3).unwrap().join("bin/sh.exe")
}

/// A repo of its own for each test, so they run side by side.
struct Repo {
    root: tempfile::TempDir,
}

impl Repo {
    fn new() -> Self {
        let repo = Self {
            root: tempfile::tempdir().unwrap(),
        };
        repo.git(&["init", "-q", "-b", "main"]);
        repo.write(
            ".git/list.json",
            json!({ "names": list().names, "weakSpots": list().weak_spots }).to_string(),
        );
        repo.use_list(".git/list.json");
        repo.git(&["commit", "-q", "--allow-empty", "-m", "first"]);
        repo
    }
    fn path(&self) -> &Path {
        self.root.path()
    }
    fn text_of(&self, file: &str) -> String {
        self.path().join(file).to_str().unwrap().to_owned()
    }
    fn git(&self, words: &[&str]) -> String {
        let fixed = [
            "-c",
            "user.name=Dev",
            "-c",
            "user.email=dev@example.com",
            "-c",
            "core.hooksPath=none",
            "-c",
            "core.autocrlf=false",
        ];
        let output = without_own_settings(&mut Command::new("git"))
            .arg("-C")
            .arg(self.path())
            .args(fixed)
            .args(words)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "git {words:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    }
    fn write(&self, file: &str, content: impl AsRef<[u8]>) {
        let path = self.path().join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }
    fn use_list(&self, file: &str) {
        self.git(&["config", "kangentic.publicScanList", &self.text_of(file)]);
    }
    fn commit(&self, file: &str, content: impl AsRef<[u8]>) {
        self.write(file, content);
        self.git(&["add", file]);
        self.git(&["commit", "-q", "-m", "feat: a thing"]);
    }
    fn scan(&self, words: &[&str]) -> Ended {
        self.scan_with(words, "")
    }
    fn scan_with(&self, words: &[&str], input: &str) -> Ended {
        let mut command = Command::new(PROGRAM);
        command.arg("public-scan").args(words);
        ended(
            without_own_settings(command.current_dir(self.path())),
            input,
        )
    }
    /// Runs .husky/pre-push as git does. A stand-in for Cargo starts the program that is built already.
    fn hook(&self, address: &str, input: &str) -> Ended {
        let stand_in =
            "#!/bin/sh\n[ \"$1\" = tools ] || exit 9\nshift\nexec \"$REPO_TOOLS\" \"$@\"\n";
        self.write(".git/stand-in/cargo", stand_in);
        let mut paths = vec![self.path().join(".git/stand-in")];
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(paths[0].join("cargo"), fs::Permissions::from_mode(0o755)).unwrap();
        }
        paths.extend(env::split_paths(&env::var_os("PATH").unwrap()));
        let hook = checkout()
            .join(".husky/pre-push")
            .to_str()
            .unwrap()
            .replace('\\', "/");
        ended(
            without_own_settings(&mut Command::new(shell()))
                .args([&hook, "origin", address])
                .current_dir(self.path())
                .env("PATH", env::join_paths(paths).unwrap())
                .env("REPO_TOOLS", PROGRAM),
            input,
        )
    }
    /// What a commit of this one file shows.
    fn scan_of(&self, file: &str, content: impl AsRef<[u8]>) -> String {
        self.commit(file, content);
        self.scan(&["HEAD~1..HEAD"]).stdout.trim().to_owned()
    }
}

/// `STOP`, a commit, `about`, and nothing else but the last line.
#[track_caller]
fn is_one_stop(text: &str, about: &str) {
    let lines: Vec<&str> = text.lines().collect();
    assert!(
        lines.len() == 2 && lines[0].starts_with("STOP  ") && lines[1] == "Public scan: failed",
        "{text}"
    );
    assert!(lines[0][16..].starts_with(&format!(" {about}")), "{text}");
}

// runs-here: it starts only git and this scan, in a repository of its own.
#[test]
fn stops_a_commit_before_it_is_made_and_does_not_repeat_what_it_found() {
    let repo = Repo::new();
    repo.write("notes.md", format!("one\n{}\n", token()));
    repo.write(
        ".git/message.tmp",
        "feat: a thing\n\nLike in Blue Heron App.\n",
    );
    repo.git(&["add", "notes.md"]);
    let ended = repo.scan(&["--staged", "--message", &repo.text_of(".git/message.tmp")]);
    assert_eq!(ended.code, 1);
    assert!(
        ended
            .stdout
            .contains("text, line 3  the name of another project")
    );
    assert!(
        ended
            .stdout
            .contains("notes.md:2  what looks like a key or a token")
    );
    assert!(!ended.stdout.contains("ghp_") && !ended.stdout.to_lowercase().contains("heron"));
    assert!(ended.stdout.trim_end().ends_with("Public scan: failed"));
}

// runs-here: it starts only git and this scan, in a repository of its own.
#[test]
fn reads_the_name_of_a_picture_and_of_an_empty_file_and_does_not_repeat_it() {
    for content in [&[137, 80, 0, 1][..], &[]] {
        let shown = Repo::new().scan_of("docs/blue-heron-app.png", content);
        is_one_stop(&shown, "docs/***, its name  the name of another project");
    }
}

// runs-here: it starts only git and this scan, in a repository of its own.
#[test]
fn reads_on_after_a_carriage_return_in_the_middle_of_a_line() {
    assert!(
        Repo::new()
            .scan_of("log.txt", "one\r/home/pat/x\ntwo\n")
            .contains("log.txt:1  a home folder")
    );
}

// runs-here: it starts only git and this scan, in a repository of its own.
#[test]
fn reads_a_file_that_only_moved_because_its_old_place_may_not_have_been_looked_at() {
    let repo = Repo::new();
    repo.commit("tests/a.md", "/home/pat/x\n");
    repo.git(&["mv", "tests/a.md", "a.md"]);
    repo.git(&["commit", "-q", "-m", "refactor: move it"]);
    assert!(
        repo.scan(&["HEAD~1..HEAD"])
            .stdout
            .contains("a.md:1  a home folder")
    );
}

// runs-here: it starts only git and this scan, in a repository of its own.
#[test]
fn takes_back_nothing_about_a_large_file() {
    let shown = Repo::new().scan_of(
        "large.md",
        format!("see {}/start.md\n{}", notes(), "a line\n".repeat(200_000)),
    );
    assert!(shown.contains("large.md:1  a path in the private notes"));
}

// runs-here: it starts only git and this scan, in a repository of its own.
#[test]
fn does_not_repeat_what_a_list_that_cannot_be_read_has_in_it() {
    let repo = Repo::new();
    repo.use_list(".git/broken.json");
    for broken in [
        r#"{ "names": ["Blue-Heron-App",] }"#,
        r#"{ "names": [], "weakSpots": ["heron("] }"#,
        r#"{ "names": [["Blue-Heron-App"]], "weakSpots": [] }"#,
        r#"{ "names": [], "weakSpots": [{ "words": "heron" }] }"#,
    ] {
        repo.write(".git/broken.json", broken);
        let ended = repo.scan(&["HEAD..HEAD"]);
        assert_eq!(ended.code, 2);
        assert!(
            !(ended.stdout + &ended.stderr)
                .to_lowercase()
                .contains("heron")
        );
    }
}

// runs-here: it starts only git and this scan, in a repository of its own.
#[test]
fn passes_a_commit_that_shows_nothing() {
    let repo = Repo::new();
    repo.commit("notes.md", "one\n");
    let ended = repo.scan(&["HEAD~1..HEAD"]);
    assert_eq!(
        (ended.stdout.trim(), ended.code),
        ("Public scan: passed", 0)
    );
}

// runs-here: it starts only git and this scan, in a repository of its own.
#[test]
fn does_not_pass_when_it_could_not_look() {
    let repo = Repo::new();
    repo.commit("notes.md", "one\n");
    assert_eq!(repo.scan(&[]).code, 2);
    assert_eq!(repo.scan(&["nothing..HEAD"]).code, 2);
    // Words that are not understood end it, and do not leave out the text of the commit.
    repo.write(".git/message.tmp", "feat: a thing\n");
    let message = repo.text_of(".git/message.tmp");
    assert_eq!(repo.scan(&["--staged", "--message", &message]).code, 0);
    for words in [
        &["--staged", "--message"][..],
        &["--staged", "--mesage", &message],
    ] {
        assert_eq!(repo.scan(words).code, 2, "{words:?}");
    }
    // So does a text of the commit that is not there.
    assert_eq!(repo.scan(&["--staged", "--message", "nowhere.tmp"]).code, 2);
    // A list that is there and cannot be read, such as a folder, is not a list that is missing.
    repo.use_list(".git");
    let ended = repo.scan(&["HEAD~1..HEAD"]);
    assert_eq!(ended.code, 2, "{ended:?}");
    repo.write(".git/broken.json", "{}");
    repo.use_list(".git/broken.json");
    // Without a word it says what the list has to hold, also when the list is broken.
    assert!(repo.scan(&[]).stderr.contains("\"weakSpots\": ["));
    let ended = repo.scan(&["HEAD~1..HEAD"]);
    assert_eq!(ended.code, 2);
    assert!(ended.stderr.contains("cannot be read"));
}

// runs-here: it starts only git and this scan, in a repository of its own.
#[test]
fn looks_for_everything_else_where_there_are_no_names_to_give_away() {
    let repo = Repo::new();
    repo.commit("notes.md", "one\n");
    repo.use_list("nowhere.json");
    let ended = repo.scan(&["HEAD~1..HEAD"]);
    assert_eq!(ended.code, 0);
    assert!(ended.stdout.contains("there is no list of names here"));
}

// runs-here: it starts only git and this scan, in a repository of its own.
#[test]
fn reads_the_text_and_the_people_of_a_commit_as_git_prints_them() {
    let repo = Repo::new();
    let commit = |words: &[&str]| {
        repo.git(&[&["commit", "-q", "--allow-empty"], words].concat());
        repo.scan(&["HEAD~1..HEAD"]).stdout.trim().to_owned()
    };
    is_one_stop(
        &commit(&["-m", "feat: a thing", "-m", "Like in Blue Heron App."]),
        "text, line 3  the name of another project",
    );
    is_one_stop(
        &commit(&["-m", "one", "--author", "Blue Heron App <dev@example.com>"]),
        "author or committer  the name of another project",
    );
    let of_them = format!("Dev <dev@{}>", "blue-heron-app.com");
    is_one_stop(
        &commit(&["-m", "two", "--author", &of_them]),
        "author or committer  the name of another project",
    );
    assert_eq!(commit(&["-m", "three"]), "Public scan: passed");
}

// runs-here: it starts only git and this scan, in a repository of its own.
#[test]
fn finds_the_same_whatever_a_person_has_set_in_git() {
    let repo = Repo::new();
    repo.commit("tests/a.md", "one\ntwo\nthree\n");
    repo.commit("z\u{e9} z.md", "one\n");
    repo.write("tests/a.md", "1\ntwo\n3\n");
    repo.write("z\u{e9} z.md", "one\n/home/pat/x\n");
    repo.git(&["add", "-A"]);
    repo.git(&["commit", "-q", "-m", "feat: a thing"]);
    let scan = || repo.scan(&["HEAD~1..HEAD"]).stdout.trim().to_owned();
    is_one_stop(&scan(), "z\u{e9} z.md:2  a home folder");
    // Only with the setting below does it name a program that shows another text than the file has.
    repo.write(".git/info/attributes", "*.md diff=shown\n");
    for (key, value) in [
        ("diff.shown.textconv", "echo"),
        ("core.quotepath", "true"),
        ("diff.noprefix", "true"),
        ("diff.mnemonicPrefix", "true"),
        ("diff.srcPrefix", "x/"),
        ("diff.dstPrefix", "y/"),
        ("diff.interHunkContext", "9"),
        ("diff.context", "9"),
        ("color.ui", "always"),
        ("diff.external", "echo"),
    ] {
        repo.git(&["config", key, value]);
        is_one_stop(&scan(), "z\u{e9} z.md:2  a home folder");
        repo.git(&["config", "--unset", key]);
    }
}

const NONE: &str = "0000000000000000000000000000000000000000";

/// An empty repo to push to, inside the first one.
fn remote_of(repo: &Repo) -> String {
    let remote = repo.text_of(".git/remote.git");
    repo.git(&["init", "-q", "--bare", "-b", "main", &remote]);
    remote
}

// runs-here: it starts only git and this scan, in a repository of its own.
#[test]
fn reads_only_what_the_remote_does_not_have_for_a_branch_that_left_main_a_while_ago_too() {
    let repo = Repo::new();
    let remote = remote_of(&repo);
    repo.commit("there.md", format!("{}\n", token()));
    repo.git(&["branch", "aside"]);
    repo.commit("later.md", "on main only\n");
    repo.git(&["push", "-q", &remote, "main"]);
    repo.git(&["checkout", "-q", "aside"]);
    repo.commit("mine.md", "clean\n");
    let push = |to: &str| {
        let line = format!(
            "refs/heads/aside {} {to} {NONE}\n",
            repo.git(&["rev-parse", "HEAD"])
        );
        repo.scan_with(&["--pre-push", &remote], &line)
            .stdout
            .trim()
            .to_owned()
    };
    assert_eq!(push("refs/heads/aside"), "Public scan: passed");
    repo.commit("mine.md", format!("clean\n{}\n", token()));
    is_one_stop(&push("refs/heads/aside"), "mine.md:2 ");
    // Only the old history goes to the archive unread.
    is_one_stop(&push("refs/archive/heads/aside"), "mine.md:2 ");
}

// runs-here: it starts only git and this scan, in a repository of its own.
#[test]
fn reads_what_a_merge_adds_by_itself() {
    let repo = Repo::new();
    repo.git(&["branch", "aside"]);
    repo.commit("on-main.md", "one\n");
    repo.git(&["checkout", "-q", "aside"]);
    repo.commit("aside.md", "one\n");
    repo.git(&["checkout", "-q", "main"]);
    repo.git(&["merge", "-q", "--no-ff", "--no-commit", "aside"]);
    repo.write("both.md", format!("{}\n", token()));
    repo.git(&["add", "both.md"]);
    repo.git(&["commit", "-q", "-m", "merge: aside"]);
    is_one_stop(repo.scan(&["HEAD~1..HEAD"]).stdout.trim(), "both.md:1 ");
}

// runs-here: it starts only git and this scan, in a repository of its own.
#[test]
fn asks_the_address_a_push_goes_to_and_does_not_pass_when_that_is_silent() {
    let repo = Repo::new();
    let remote = remote_of(&repo);
    repo.commit("there.md", format!("{}\n", token()));
    repo.git(&["push", "-q", &remote, "main"]);
    repo.commit("mine.md", format!("{}\n", token()));
    let nowhere = repo.text_of(".git/nowhere.git");
    repo.git(&["remote", "add", "origin", &nowhere]);
    repo.git(&["remote", "set-url", "--push", "origin", &remote]);
    is_one_stop(repo.scan(&["--push"]).stdout.trim(), "mine.md:1 ");
    repo.git(&["remote", "set-url", "--push", "origin", &nowhere]);
    let tip = repo.git(&["rev-parse", "HEAD"]);
    let line = format!("refs/heads/main {tip} refs/heads/main {NONE}\n");
    for ended in [
        repo.scan(&["--push"]),
        repo.scan_with(&["--pre-push", "origin", &nowhere], &line),
    ] {
        assert_eq!(ended.code, 2, "{ended:?}");
        assert!(ended.stderr.contains("origin does not answer"));
        assert!(!ended.stdout.contains("passed"));
    }
}

// runs-here: it starts only git and this scan, in a repository of its own.
#[test]
fn reads_the_name_of_a_pushed_branch_and_the_text_of_a_tag() {
    let repo = Repo::new();
    let remote = remote_of(&repo);
    repo.git(&["push", "-q", &remote, "main"]);
    let answer = |lines: &[&str]| {
        repo.scan_with(&["--pre-push", "origin", &remote], &lines.concat())
            .stdout
            .trim()
            .to_owned()
    };
    let line =
        |from: &str, to: &str| format!("{from} {} {to} {NONE}\n", repo.git(&["rev-parse", from]));
    repo.git(&["tag", "-a", "v1", "-m", "Like in Blue Heron App", "main"]);
    repo.git(&["tag", "-a", "v2", "-m", "the second", "main"]);
    let (first, second) = (
        line("refs/tags/v1", "refs/tags/v1"),
        line("refs/tags/v2", "refs/tags/v2"),
    );
    let about =
        "the name of the branch or tag, or the text of the tag  the name of another project";
    is_one_stop(&answer(&[&first]), about);
    assert_eq!(answer(&[&second]), "Public scan: passed");
    is_one_stop(
        &answer(&[&line("refs/heads/main", "refs/heads/blue-heron-app")]),
        about,
    );
    // A branch that is deleted shows nothing, and does not end the look at those after it.
    let deleted = format!(
        "(delete) {NONE} refs/heads/blue-heron-app {}\n",
        repo.git(&["rev-parse", "main"])
    );
    assert_eq!(answer(&[&deleted]), "Public scan: passed");
    is_one_stop(&answer(&[&deleted, &second, &first]), about);
}

// runs-here: it starts only git and this scan, in a repository of its own.
#[test]
fn lets_a_path_in_the_notes_be_in_an_old_version_of_a_file_and_not_in_the_last() {
    let repo = Repo::new();
    let range = format!("{}..HEAD", repo.git(&["rev-parse", "HEAD"]));
    repo.commit("about.md", format!("see {}/start.md\n", notes()));
    for range in [&range, "HEAD~1...HEAD", "HEAD~1..", "HEAD~1..."] {
        is_one_stop(
            repo.scan(&[range]).stdout.trim(),
            "about.md:1  a path in the private notes",
        );
    }
    repo.commit("about.md", "see above\n");
    assert_eq!(repo.scan(&[&range]).stdout.trim(), "Public scan: passed");
}

// runs-here: the shell only starts the program of this crate, which starts git
#[test]
fn the_hook_before_a_push_hands_both_of_its_words_on() {
    let repo = Repo::new();
    let remote = remote_of(&repo);
    let push = || {
        let tip = repo.git(&["rev-parse", "HEAD"]);
        repo.hook(
            &remote,
            &format!("refs/heads/main {tip} refs/heads/main {NONE}\n"),
        )
    };
    repo.git(&["push", "-q", &remote, "main"]);
    repo.commit("mine.md", "clean\n");
    // There is no remote called origin, so only the address can have answered.
    let ended = push();
    assert_eq!(
        (ended.stdout.trim(), ended.code),
        ("Public scan: passed", 0)
    );
    repo.commit("mine.md", format!("{}\n", token()));
    let ended = push();
    is_one_stop(ended.stdout.trim(), "mine.md:1 ");
    assert_eq!(ended.code, 1);
}

// runs-here: the shell only starts the program of this crate, which starts git
#[test]
fn refuses_a_push_of_the_history_that_was_never_cleaned_at_the_address_the_push_goes_to() {
    let ask = |words: &[&str]| {
        Command::new("git")
            .arg("-C")
            .arg(checkout())
            .args(words)
            .output()
            .unwrap()
    };
    if !ask(&["cat-file", "-e", FIRST_UNCLEANED]).status.success() {
        // The public repo does not have that commit, so there is nothing to refuse there.
        return;
    }
    let repo = Repo::new();
    let objects = String::from_utf8(
        ask(&[
            "rev-parse",
            "--path-format=absolute",
            "--git-path",
            "objects",
        ])
        .stdout,
    )
    .unwrap();
    repo.write(".git/objects/info/alternates", &objects);
    let places = ["archive.git", "fresh.git"].map(|name| {
        let place = repo.text_of(&format!(".git/{name}"));
        repo.git(&["init", "-q", "--bare", "-b", "main", &place]);
        repo.write(&format!(".git/{name}/objects/info/alternates"), &objects);
        place
    });
    let [archive, fresh] = &places;
    repo.git(&[
        "-C",
        archive,
        "update-ref",
        "refs/heads/main",
        FIRST_UNCLEANED,
    ]);
    repo.git(&["remote", "add", "origin", archive]);
    repo.git(&["remote", "set-url", "--push", "origin", fresh]);
    let push = |address: &str, to: &str| {
        repo.hook(
            address,
            &format!("refs/heads/old {FIRST_UNCLEANED} {to} {NONE}\n"),
        )
    };
    let refused = push(fresh, "refs/heads/old");
    assert!(refused.stderr.contains("REFUSED"));
    assert_eq!(refused.code, 1);
    let taken = push(archive, "refs/archive/heads/old");
    assert_eq!((taken.code, taken.stderr.as_str()), (0, ""));
    // This repo has names to give away now, so a missing list stops it.
    repo.use_list("nowhere.json");
    let ended = repo.scan(&["HEAD..HEAD"]);
    assert_eq!(ended.code, 2);
    assert!(ended.stderr.contains("it is not there"));
}

#[test]
fn runs_before_a_push_from_a_worktree_where_nothing_was_installed() {
    let checkout = checkout();
    let output = Command::new("git")
        .arg("-C")
        .arg(&checkout)
        .args(["ls-files", "-s", ".husky"])
        .output()
        .unwrap();
    let tracked = String::from_utf8(output.stdout).unwrap();
    // Git runs a hook only when it may be run, which Windows does not show.
    for (mode, file) in [
        ("100755", ".husky/_/h"),
        ("100755", ".husky/_/pre-push"),
        ("100644", ".husky/pre-push"),
    ] {
        assert!(
            tracked
                .lines()
                .any(|line| line.starts_with(mode) && line.ends_with(&format!("\t{file}"))),
            "{file}"
        );
    }
    // As husky writes it, so that an install changes nothing.
    let read = |file: &str| fs::read_to_string(checkout.join(file)).unwrap();
    assert_eq!(
        read(".husky/_/pre-push"),
        "#!/usr/bin/env sh\n. \"$(dirname \"$0\")/h\""
    );
    // A checkout where nothing was installed has nothing to compare with.
    if let Ok(written) = fs::read_to_string(checkout.join("node_modules/husky/husky")) {
        assert_eq!(read(".husky/_/h"), written);
    }
}

#[test]
fn the_script_of_the_clean_start_names_the_same_commits_and_the_same_list() {
    let script = fs::read_to_string(checkout().join("scripts/public-start.mjs")).unwrap();
    for line in [
        format!("const COPY = '{COPY}';"),
        format!("const FIRST_UNCLEANED = '{FIRST_UNCLEANED}';"),
        "'.config', 'kangentic-rust', 'public-scan.json'".to_owned(),
    ] {
        assert!(script.contains(&line), "{line}");
    }
}
