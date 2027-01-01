//! Each rule gets a page that breaks it, so a rule that stops matching fails here and does not pass on every page.

use std::fs;
use std::path::Path;
use std::process::Command;

use indexmap::IndexMap;

use kangentic_repo_tools::docs::are_sections_there;
use kangentic_repo_tools::docs::facts::{
    Facts, Keys, Names, Source, board_keys, camel, keys_below, logos_of, own_tests_of,
    platforms_of, structs_of, tables_of, website_of,
};
use kangentic_repo_tools::docs::page::Page;
use kangentic_repo_tools::docs::rules::{NameReader, RULES, code, news};

use crate::{PROGRAM, checkout, ended, run, without_own_settings};

fn set(names: &[&str]) -> Names {
    names.iter().map(|name| (*name).to_owned()).collect()
}

fn facts() -> Facts {
    let words = ["read_diff", "MAX_LINES", "DiffReader", "spawn"];
    let electron = [
        "readDiff",
        "makeDiff",
        "MAX_LINES",
        "MAX_FILES",
        "DiffReader",
    ];
    let keys = [
        "theme",
        "agent",
        "agent.cliPaths",
        "agent.idle",
        "windowBounds",
        "windowBounds.x",
    ];
    let tools = [
        "kangentic_find_task",
        "kangentic_browser_click",
        "kangentic_browser_eval",
        "kangentic_browser_wait",
    ];
    let tables = [
        ("tasks", set(&["id", "title"])),
        ("row_a", set(&["id"])),
        ("row_b", set(&["at"])),
    ];
    Facts {
        words: words.map(str::to_owned).into(),
        electron_names: electron.map(str::to_owned).into(),
        labels: set(&["pty:drain"]),
        npm_scripts: set(&["build"]),
        app_commands: set(&["live"]),
        app_flags: set(&["--unfocused"]),
        settings: Keys {
            all: set(&keys),
            open: set(&["agent.cliPaths"]),
        },
        board_keys: set(&["columns", "stopScript"]),
        setting_rows: set(&["agent.login"]),
        tabs: set(&["General", "Knowledge Graph"]),
        messages: set(&["task:move", "pty:data"]),
        tools: set(&tools),
        dev_tools: set(&["kangentic_devtools_click"]),
        locks: set(&["kangentic_browser_click", "kangentic_browser_eval"]),
        leaves: set(&["kangentic_browser_wait"]),
        variables: set(&["title", "port"]),
        tables: tables
            .map(|(name, columns)| (name.to_owned(), columns))
            .into(),
        platforms: [("figma", "Figma"), ("bolt", "Bolt"), ("lucid", "Lucid")]
            .map(|(id, name)| (id.to_owned(), name.to_owned()))
            .into(),
        logos: set(&["figma"]),
        website: set(&["https://kangentic.com/", "https://kangentic.com/mobile/"]),
        own_tests: set(&["port-"]),
        ..Facts::of_files(set(&[
            "crates/main/git/src/lib.rs",
            "crates/main/git/src/diff.rs",
            "src/main/git/diff.ts",
            "src/locales/en/board.po",
            "scripts/port-check.mjs",
            "tests/unit/diff.test.ts",
            "tests/unit/port-check.test.ts",
            "tests/app/screens/board.spec.ts",
            "docs/settings/app-config.md",
        ]))
    }
}

fn found_on(page: &str, rule: &str, text: &str) -> Vec<String> {
    let (_, check) = RULES.iter().find(|(name, _)| *name == rule).unwrap();
    check(&[Page::read(page, text, &[])], &facts())
}

fn found(rule: &str, text: &str) -> Vec<String> {
    found_on("docs/architecture/page.md", rule, text)
}

/// The rule finds these things, in this order, and nothing else.
fn finds(found: &[String], wanted: &[&str]) {
    let are_same = found.len() == wanted.len()
        && found
            .iter()
            .zip(wanted)
            .all(|(line, part)| line.contains(part));
    assert!(are_same, "found {found:#?}, and wanted {wanted:#?}");
}

#[test]
fn allows_a_path_that_is_there() {
    for text in [
        "See `crates/main/git/src/diff.rs`.",
        "See `crates/main/git/src/diff.rs:12`.",
        "See `crates/main/git/`.",
        "See `crates/main/git/src/{lib,diff}.rs`.",
        "See `crates/main/*/src/lib.rs`.",
        "See `diff.rs`.",
        "See `src/locales/en/board.po`.",
        "See `tests/unit/port-check.test.ts`.",
        "See `tests/app/screens/board.spec.ts` in `tests/app/screens/` and `tests/app`.",
        // One of the reader, and one of another program.
        "Write `src/app.ts` in your project.",
        "Goose has it in `crates/goose/src/cli.rs`.",
        "Goose has it in `crates/goose-mcp/src/lib.rs`.",
        "OpenCode has it in `packages/opencode/src/tool/read.ts`.",
        // A path inside an address of another site.
        "See https://example.com/crates/gone.rs.",
        "In 0.74.0 this was\n`src/main/git/diff.ts`.",
    ] {
        assert_eq!(found("paths", text), Vec::<String>::new(), "{text}");
    }
}

#[test]
fn refuses_a_path_that_is_gone_or_of_the_electron_app() {
    let of_electron = "is of the Electron app";
    for (text, why) in [
        ("See `crates/main/git/src/gone.rs`.", "is not there"),
        (
            "See `crates/main/git/src/{lib,gone}.rs`.",
            "gone.rs is not there",
        ),
        ("See `crates/main/hg/*.rs`.", "is not there"),
        // The two packages of this repo are not of another project.
        ("See `packages/protocol/src/gone.ts`.", "is not there"),
        ("See `packages/launcher/bin/gone.js`.", "is not there"),
        ("See `gone.rs`.", "no file is called gone.rs"),
        ("See `src/main/git/diff.ts`.", of_electron),
        ("See `diff.ts`.", of_electron),
        ("See `tests/unit/diff.test.ts`.", of_electron),
        ("See [the diff](../../src/main/git/diff.ts).", of_electron),
        ("```\nsrc/main/git/diff.ts\n```", of_electron),
        // 0.74.0 is in another paragraph, or in the row above.
        ("So did 0.74.0.\n\nSee `src/main/git/diff.ts`.", of_electron),
        ("| 0.74.0 |\n| `src/main/git/diff.ts` |", of_electron),
        // What is nowhere is refused beside 0.74.0 too.
        (
            "Unlike 0.74.0, see `crates/main/git/src/gone.rs`.",
            "is not there",
        ),
        ("Unlike 0.74.0, see `gone.rs`.", "no file is called gone.rs"),
    ] {
        finds(&found("paths", text), &[why]);
    }
}

#[test]
fn reads_the_sources_of_a_page_and_holds_the_one_that_a_test_of_the_original_pins() {
    let page =
        |source: &str| format!("---\ntype: Guide\nsources:\n  - resource: {source}\n---\n# Page\n");
    finds(&found("paths", &page("crates/main/git/src/diff.rs")), &[]);
    let wrong = found("paths", &page("src/main/git/diff.ts"));
    finds(
        &wrong,
        &["sources: src/main/git/diff.ts is of the Electron app"],
    );
    let titled = page("\"crates/gone.rs\"\n    title: One").replace("\n", "\r\n");
    finds(
        &found("paths", &titled),
        &["sources: crates/gone.rs is not there"],
    );
    let in_one_line =
        "---\ntype: Guide\nsources: [\"crates/gone.rs\", src/main/git/diff.ts]\n---\n";
    finds(
        &found("paths", in_one_line),
        &["crates/gone.rs is not there", "is of the Electron app"],
    );
    let held = found_on(
        "docs/settings/app-config.md",
        "paths",
        &page("src/shared/types.ts"),
    );
    finds(&held, &[]);
}

#[test]
fn says_in_which_line_it_is_with_the_frontmatter_counted() {
    let wrong = found("paths", "---\ntype: Guide\n---\n# Page\n\nSee `gone.rs`.");
    assert_eq!(
        wrong,
        ["docs/architecture/page.md:6: no file is called gone.rs"]
    );
}

#[test]
fn a_paragraph_ends_where_the_next_item_row_or_heading_begins() {
    let page = Page::read("docs/page.md", "- 0.74.0 did\n  this\n- it does", &[]);
    let of_the_original: Vec<bool> = page.lines.iter().map(|line| line.is_original).collect();
    assert_eq!(of_the_original, [true, true, false]);
}

#[test]
fn code_stands_between_backticks_of_the_same_number() {
    let page = Page::read("docs/page.md", "a `b` ``c`d`` ` e", &[]);
    assert_eq!(page.lines[0].code, ["b", "c`d"]);
}

#[test]
fn a_section_that_is_left_out_goes_with_all_below_it_and_every_line_keeps_its_number() {
    let text = [
        "# Guide",
        "## Testing",
        "one",
        "### The old tests",
        "two",
        "#### Unit Tests",
        "three",
        "## Last",
        "four",
    ]
    .join("\n");
    let shown = |left_out: &[&str]| Page::read("docs/page.md", &text, left_out).text;
    assert_eq!(
        shown(&["The old tests"]),
        "# Guide\n## Testing\none\n### The old tests\n\n\n\n## Last\nfour"
    );
    assert_eq!(shown(&[]), text);
}

#[test]
fn names_refuses_one_that_only_the_electron_app_has_in_either_spelling() {
    let electron = ["makeDiff is a name of the Electron app"];
    let spelled = ["make_diff is makeDiff of the Electron app in Rust spelling"];
    finds(&found("names", "It calls `makeDiff()`."), &electron);
    finds(&found("names", "At most `MAX_FILES`."), &["MAX_FILES"]);
    finds(&found("names", "It calls `make_diff`."), &spelled);
    finds(
        &found("names", "As in 0.74.0 it calls `make_diff()`."),
        &spelled,
    );
    finds(&found("names", "Codex sends `exec_begin`."), &[]);
}

#[test]
fn names_allows_one_of_the_rust_code_in_either_spelling_and_one_of_another_program() {
    let text = "It calls `readDiff()`, `read_diff()`, `DiffReader` and `CreateProcessW`, at most `MAX_LINES`. 0.74.0 had `makeDiff()`.";
    finds(&found("names", text), &[]);
}

#[test]
fn names_knows_the_rust_spelling_of_a_name_also_with_capitals_in_a_row() {
    let (_, check) = RULES.iter().find(|(name, _)| *name == "names").unwrap();
    for (written, in_rust) in [
        ("readDiff", "read_diff"),
        ("showPR", "show_pr"),
        ("readHTMLFile", "read_html_file"),
    ] {
        let facts = Facts {
            words: [in_rust.to_owned()].into(),
            electron_names: [written.to_owned()].into(),
            ..facts()
        };
        let text = format!("It has `{written}`.");
        let page = Page::read("docs/architecture/page.md", &text, &[]);
        assert_eq!(check(&[page], &facts), Vec::<String>::new(), "{written}");
    }
}

#[test]
fn knows_a_name_from_a_sentence_a_word_and_a_value() {
    let reader = NameReader::default();
    for (code, name) in [
        ("a.readDiff(one)", "readDiff"),
        ("Diff::read_diff()", "read_diff"),
        ("MAX_LINES", "MAX_LINES"),
        ("DiffReader", "DiffReader"),
        ("readDiff", "readDiff"),
    ] {
        assert_eq!(reader.name_in(code), Some(name));
    }
    for code in [
        "true",
        "read diff",
        "\"readDiff\"",
        "Diff",
        "12px",
        "--read-diff",
    ] {
        assert_eq!(reader.name_in(code), None, "{code}");
    }
    assert_eq!(camel("read_diff_2_x"), "readDiff2X");
}

#[test]
fn commands_refuses_what_neither_package_json_nor_scripts_nor_the_app_has() {
    let good = "`npm run build`, `node scripts/port-check.mjs main`, `cargo run -p kangentic-app -- live --unfocused # a note --x`, `cargo run -p kangentic-app --features devtools -- live`";
    finds(&found("commands", good), &[]);
    let wrong = "```\nnpm run gone\nnode scripts/gone.mjs\ncargo run -p kangentic-app -- gone --loud=1\n```";
    let wanted = [
        "npm run gone",
        "node scripts/gone.mjs",
        "no command gone",
        "no flag --loud=1",
    ];
    finds(&found("commands", wrong), &wanted);
}

const APP_CONFIG: &str = "docs/settings/app-config.md";
const ROWS: &str = "| `theme` | x |\n| `agent.cliPaths` | x |\n| `agent.idle` | x |\n| `windowBounds` | x and y |\n";

#[test]
fn settings_wants_a_row_for_each_but_not_for_the_parts_of_an_object_that_has_one() {
    let without = |row: &str| found_on(APP_CONFIG, "settings", &ROWS.replace(row, ""));
    finds(&without("nothing"), &[]);
    finds(
        &without("| `agent.idle` | x |\n"),
        &["app-config.md: agent.idle is missing"],
    );
    let wanted = ["windowBounds is missing", "windowBounds.x is missing"];
    finds(&without("| `windowBounds` | x and y |\n"), &wanted);
}

#[test]
fn settings_refuses_a_key_that_is_none() {
    let wrong = ["there is no setting agent.gone"];
    let with_a_row = format!("{ROWS}| `agent.gone` | x |\n");
    finds(&found_on(APP_CONFIG, "settings", &with_a_row), &wrong);
    finds(&found("settings", "Set `agent.gone`."), &wrong);
    // A row of the settings page names a setting, also when the code has its last word.
    let row_of_a_call = format!("{ROWS}| `agent.spawn` | x |\n");
    finds(
        &found_on(APP_CONFIG, "settings", &row_of_a_call),
        &["there is no setting agent.spawn"],
    );
    // The keys below `agent.cliPaths` are the user's own, and the last one is a call.
    let good = "Set `agent.idle`, `agent.cliPaths.claude`, or press `agent.login`. It calls `agent.spawn`.";
    finds(&found("settings", good), &[]);
}

#[test]
fn settings_wants_each_key_of_the_board_file_on_its_page() {
    let page = "docs/settings/board-config.md";
    let wrong = found_on(page, "settings", "It has `columns` and stopScripts only.");
    finds(&wrong, &["board-config.md: stopScript is missing"]);
}

#[test]
fn tabs_refuses_one_that_is_none() {
    let good = "Open Settings > General, or Settings > Knowledge\nGraph.";
    finds(&found("tabs", good), &[]);
    finds(
        &found("tabs", "Open Settings > Gone."),
        &["no tab \"Gone\""],
    );
    // At the end of a line a name can go on, and it still has to begin the name of a tab.
    finds(&found("tabs", "Open Settings > Gone"), &["no tab \"Gone\""]);
    // Half a name with more behind it on the line is no tab.
    finds(
        &found("tabs", "Open Settings > Knowledge."),
        &["no tab \"Knowledge\""],
    );
}

#[test]
fn messages_wants_each_on_a_page_of_its_folder_and_refuses_one_that_is_none() {
    let page = "docs/architecture/ipc/board-channels.md";
    finds(
        &found_on(page, "messages", "`task:move` and `pty:data`"),
        &[],
    );
    let missing = ["docs/architecture/ipc/: pty:data is on no page"];
    finds(&found_on(page, "messages", "`task:move`"), &missing);
    let other = "It sends `task:gone`, and logs `pty:drain` and `http:x`.";
    finds(&found("messages", other), &["no message task:gone"]);
}

#[test]
fn tools_wants_a_heading_for_each_and_the_two_lists_right() {
    let headings: Vec<String> = facts()
        .tools
        .iter()
        .map(|tool| format!("### {tool}\n"))
        .collect();
    let good = headings.join("\n")
        + "\n- **Lock the pane.** `click`, `eval`.\n- **Leave the pane to the user.** `wait`.\n";
    let with = |from: &str, to: &str| {
        let page = "docs/integrations/mcp-server/browser-panes.md";
        found_on(page, "tools", &good.replace(from, to))
    };
    finds(&with("nothing", ""), &[]);
    finds(
        &with("### kangentic_find_task", ""),
        &["kangentic_find_task has no heading"],
    );
    finds(&with(", `eval`", ""), &["lacks kangentic_browser_eval"]);
    finds(
        &with("`click`", "`click`, `wait`"),
        &["names kangentic_browser_wait"],
    );
}

#[test]
fn tools_refuses_one_that_is_none() {
    let good = "Call `kangentic_find_task`, `kangentic_devtools_click` or `kangentic_browser_*`.";
    finds(&found("tools", good), &[]);
    finds(
        &found("tools", "Call `kangentic_find_gone`."),
        &["no tool kangentic_find_gone"],
    );
}

#[test]
fn variables_wants_each_on_both_pages_that_list_them() {
    let overview = "docs/architecture/system-overview.md";
    finds(
        &found_on(overview, "variables", "{{title}}"),
        &["{{port}} is missing"],
    );
    let engine = "docs/architecture/automations/transition-engine.md";
    finds(&found_on(engine, "variables", "{{title}} {{port}}"), &[]);
}

#[test]
fn tables_wants_each_table_and_column_and_refuses_one_that_is_none() {
    let on = |text: &str| found_on("docs/database/board-tables.md", "tables", text);
    let head = "| Column | Type |\n|---|---|\n| id | TEXT |\n";
    let tasks = format!("# Board tables\n\n## tasks table\n\n{head}| title | TEXT |\n");
    let rows = format!("\n## row_a and row_b tables\n\n{head}| at | TEXT |\n");
    finds(&on(&(tasks.clone() + &rows)), &[]);
    finds(
        &on(&tasks),
        &[
            "the table row_a is on no page",
            "the table row_b is on no page",
        ],
    );
    let without_title = tasks.replace("| title | TEXT |\n", "") + &rows;
    finds(&on(&without_title), &["tasks.title is missing"]);
    // The next heading is not a part of the table's section.
    let named_below = tasks.replace("| title | TEXT |\n", "") + "\n## Who sets the title\n" + &rows;
    finds(&on(&named_below), &["tasks.title is missing"]);
    let with_a_column = format!("{tasks}| gone | TEXT |\n{rows}");
    finds(
        &on(&with_a_column),
        &["board-tables.md:9: tasks has no column gone"],
    );
    let with_a_table = format!("{tasks}{rows}\n## gone table\n");
    finds(&on(&with_a_table), &["there is no table gone"]);
}

#[test]
fn platforms_wants_a_row_for_each_and_the_right_ones_without_a_logo() {
    let good = "| Figma | x |\n| Bolt | x |\n| Lucid | x |\n\nOf these 1\nplatforms have one. Bolt and\nLucid have none in either set.\n";
    let with = |from: &str, to: &str| {
        assert!(good.contains(from), "{from}");
        found_on(
            "docs/integrations/artifacts.md",
            "platforms",
            &good.replace(from, to),
        )
    };
    finds(&with("Figma", "Figma"), &[]);
    finds(&with("| Bolt | x |\n", ""), &["Bolt has no row"]);
    finds(
        &with("Of these 1", "Of these 2"),
        &["say that 1 platforms have one"],
    );
    // A page without the sentence says no number at all.
    finds(
        &with(" 1\nplatforms have one.", "."),
        &["say that 1 platforms have one"],
    );
    finds(&with("Bolt and\n", ""), &["Bolt has no logo, and the list"]);
    finds(
        &with("Bolt and", "Bolt, Figma and"),
        &["Figma is no platform without a logo"],
    );
    finds(
        &found("platforms", ""),
        &["artifacts.md: the page is not there"],
    );
}

#[test]
fn news_link_only_to_addresses_that_the_website_keeps() {
    let link = |address: &str| news(&format!("{{ \"url\": \"{address}\" }}"), &facts());
    for fine in [
        "https://kangentic.com/",
        "https://kangentic.com/mobile/",
        "https://apps.example.com/kangentic",
    ] {
        finds(&link(fine), &[]);
    }
    for gone in [
        "https://kangentic.com/docs/",
        "https://www.kangentic.com/mobile/",
    ] {
        finds(&link(gone), &[gone]);
    }
}

#[test]
fn takes_the_platforms_their_logos_and_the_addresses_from_the_code() {
    let code = "[\n        Platform {\n            id: \"adobe-xd\",\n            name: \"Adobe XD\",\n            kind: Kind::Design,\n        },\n]";
    let wanted = [("adobe-xd".to_owned(), "Adobe XD".to_owned())];
    assert_eq!(platforms_of(code), IndexMap::from(wanted));
    let marks = "const AGENT_MARKS: [X; 1] = [\n    (\"claude\", VendorMark { }),\n];\nconst ARTIFACT_PLATFORM_MARKS: [(&str, X); 1] = [\n    (\"fig-ma\", VendorMark { }),\n];\nconst OTHER: [X; 1] = [\n    (\"x\", VendorMark { }),\n];";
    assert_eq!(logos_of(marks), set(&["fig-ma"]));
    let links = "pub const DOCS_BASE_URL: &str = \"https://a.test\";\n    A, \"a\" = \"/a/b/\";";
    assert_eq!(
        website_of(links),
        set(&["https://a.test/", "https://a.test/a/b/"])
    );
    assert_eq!(website_of("nothing"), Names::new());
}

#[test]
fn code_refuses_a_page_that_is_gone_and_an_address_of_the_website_but_not_in_a_test() {
    let rust = |path: &str, text: &str| {
        code(
            &[Source {
                path: path.to_owned(),
                text: text.to_owned(),
            }],
            &facts(),
        )
    };
    let file = "crates/main/git/src/lib.rs";
    finds(&rust(file, "// docs/settings/app-config.md says why."), &[]);
    let gone = "// docs/settings/gone.md says why.";
    finds(&rust(file, gone), &["docs/settings/gone.md is not there"]);
    let guide = "// docs/user-guide/gone.md says how.";
    finds(
        &rust(file, guide),
        &["docs/user-guide/gone.md is not there"],
    );
    // A folder that the pages do not have could be the reader's own.
    finds(&rust(file, "// Writes docs/notes/plan.md."), &[]);
    let address = "const HELP: &str = \"https://kangentic.com/help/\";";
    finds(&rust(file, address), &["docs_links.rs"]);
    finds(&rust("crates/main/git/tests/pages.rs", gone), &[]);
}

#[test]
fn takes_the_keys_of_a_struct_as_json_has_them() {
    let code = r#"
#[serde(rename_all = "camelCase")]
pub struct AppConfig {
    /// The look.
    pub color_theme: Option<OrUnknown<Theme>>,
    #[serde(
        default,
        rename = "_by",
    )]
    pub by: String,
    #[serde(skip)]
    pub order: KeyOrder,
    pub agent: Option<Agent>,
    pub last: bool,
}

pub struct Agent {
    pub cli_paths: IndexMap<String, Server>,
    pub r#type: String,
}
"#;
    let keys = keys_below("AppConfig", &structs_of(code));
    let wanted = [
        "colorTheme",
        "_by",
        "agent",
        "agent.cli_paths",
        "agent.type",
        "last",
    ];
    assert_eq!(keys.all, set(&wanted));
    assert!(keys.all.iter().eq(wanted));
    assert_eq!(keys.open, set(&["agent.cli_paths"]));
}

#[test]
fn takes_the_columns_of_a_table_the_ones_that_were_added_later_and_no_constraint() {
    let schema = "CREATE TABLE tasks (
      id TEXT PRIMARY KEY, -- a, b
      kind TEXT NOT NULL CHECK (kind IN ('a', 'b'))
    , later TEXT DEFAULT NULL, UNIQUE (id, kind));

CREATE TABLE \"sent\" (id TEXT);
CREATE TABLE moved (steps INTEGER DEFAULT -1, since TEXT);
CREATE INDEX idx ON tasks(id);
CREATE VIRTUAL TABLE words USING fts5(
      text,
      content='chunks'
    );";
    let wanted = [
        ("tasks".to_owned(), set(&["id", "kind", "later"])),
        ("sent".to_owned(), set(&["id"])),
        ("moved".to_owned(), set(&["steps", "since"])),
        ("words".to_owned(), set(&["text"])),
    ];
    assert_eq!(tables_of(schema), IndexMap::from(wanted));
}

#[test]
fn says_which_list_came_out_empty() {
    assert_eq!(facts().empty_lists(), Vec::<&str>::new());
    let without = Facts {
        messages: Names::new(),
        settings: Keys::default(),
        ..facts()
    };
    assert_eq!(without.empty_lists(), ["settings", "messages"]);
}

// runs-here: it starts only this program, which looks for one folder.
#[test]
fn refuses_a_page_that_is_not_there_and_does_not_call_it_fine() {
    let ended = run(&checkout(), &["docs", "docs/no-such-page.md"], "");
    assert_eq!((ended.code, ended.stdout.as_str()), (1, ""));
    assert!(ended.stderr.contains("docs/no-such-page.md is not there"));
}

/// A checkout with something for each list that the command reads from the code, and the page that has to list the platforms.
const CHECKOUT: [(&str, &str); 19] = [
    (
        "announcements.json",
        r#"{ "url": "https://kangentic.com/mobile/" }"#,
    ),
    (
        "crates/shared/content/src/artifacts/platforms.rs",
        "id: \"figma\",\n name: \"Figma\",",
    ),
    (
        "crates/renderer/components/common/src/marks/data.rs",
        "ARTIFACT_PLATFORM_MARKS: [X; 1] = [\n    (\"figma\", VendorMark",
    ),
    (
        "docs/integrations/artifacts.md",
        "| Figma | x |\n\n1 platforms have one.\n",
    ),
    (
        "crates/shared/types/src/docs_links.rs",
        "DOCS_BASE_URL: &str = \"https://kangentic.com\";\nA, \"mobile\" = \"/mobile/\";",
    ),
    ("package.json", r#"{ "scripts": { "build": "x" } }"#),
    (
        "scripts/port-check-scope.mjs",
        "const REPO_TESTS = ['port-'];",
    ),
    ("src/main/diff.ts", "const readDiff = 1;"),
    (
        "crates/shared/types/src/lib.rs",
        "pub struct AppConfig {\n    pub theme: String,\n}\npub struct BoardConfig {\n    pub columns: u8,\n}\npub struct BoardColumnConfig {\n}\npub struct BoardColumnAutomations {\n}\npub struct BoardAutomationConfig {\n}\n",
    ),
    (
        "crates/shared/types/src/ipc.rs",
        "const A: &str = \"task:move\";",
    ),
    ("crates/app/src/command.rs", "[\"live\", \"--unfocused\"]"),
    (
        "crates/renderer/components/settings/panel/src/settings/settings_registry.rs",
        "\"agent.login\"",
    ),
    (
        "crates/renderer/components/settings/panel/src/settings/settings_tabs.rs",
        "    General \"general\" \"General\" Project,",
    ),
    (
        "crates/renderer/components/settings/panel/src/settings/mcp_tool_manifest.rs",
        "    Find \"kangentic_find_task\",",
    ),
    ("crates/devtools/src/lib.rs", "kangentic_devtools_click"),
    (
        "crates/main/agent/mcp-http/src/tools/browser_tools/definitions.rs",
        "\"kangentic_browser_click\"\n{PANE_LOCK_NOTE}\n\"kangentic_browser_wait\"\n{PANE_FREE_NOTE}\n",
    ),
    (
        "crates/shared/domain/src/templates/vars.rs",
        "text_enum! {\n    Title = \"title\",\n}",
    ),
    (
        "crates/main/db/database/src/schema/global.sql",
        "CREATE TABLE projects (id TEXT);",
    ),
    (
        "crates/main/db/database/src/schema/project.sql",
        "CREATE TABLE tasks (id TEXT);",
    ),
];

fn put_in(root: &Path, place: &str, text: &str) {
    let path = root.join(place);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

/// A repository of its own with the files of `CHECKOUT`, none of them committed.
fn made_checkout() -> tempfile::TempDir {
    let root = tempfile::tempdir().unwrap();
    for (place, text) in CHECKOUT {
        put_in(root.path(), place, text);
    }
    let init = without_own_settings(&mut Command::new("git"))
        .args(["init", "-q"])
        .current_dir(root.path())
        .status()
        .unwrap();
    assert!(init.success());
    root
}

// runs-here: it starts only git, in a repository of its own.
#[test]
fn reads_each_list_from_its_own_files_and_takes_no_word_from_others() {
    let root = made_checkout();
    for (place, text) in [
        ("crates/one/src/code.rs", "let spawn_agent = 2x1 + q + 12;"),
        ("crates/one/schema.sql", "word_of_schema"),
        ("scripts/tool.mjs", "word_of_script"),
        ("scripts/tool.ts", "const nameOfScript = 1;"),
        ("src/main/view.tsx", "const nameOfView = 1;"),
        // None of the following is Rust code, a script of ours or code of the Electron app.
        ("crates/one/notes.md", "word_of_notes"),
        ("crates/one/fixtures/seed.sql", "word_of_fixture"),
        ("scripts/list.txt", "word_of_list"),
        ("web/loose.js", "word_of_loose_script"),
        ("tools/loose.rs", "word_of_loose_rust"),
        ("src/main/notes.md", "const nameOfNotes = 1;"),
        // The check's own lists and tests have names that are no code of the app.
        (
            "crates/port-tools/repo-tools/src/docs/lists.rs",
            "word_of_the_check",
        ),
        (
            "crates/port-tools/repo-tools/tests/docs.rs",
            "word_of_its_test",
        ),
    ] {
        put_in(root.path(), place, text);
    }
    let (facts, rust) = Facts::read(root.path()).unwrap();

    for word in ["spawn_agent", "x1", "word_of_schema", "word_of_script"] {
        assert!(facts.words.contains(word), "{word} is missing");
    }
    for word in [
        "q",
        "12",
        "word_of_notes",
        "word_of_fixture",
        "word_of_list",
        "word_of_loose_script",
        "word_of_loose_rust",
        "word_of_the_check",
        "word_of_its_test",
    ] {
        assert!(!facts.words.contains(word), "{word} is no word of ours");
    }
    assert!(facts.electron_names.contains("nameOfView"));
    for name in ["nameOfScript", "nameOfNotes"] {
        assert!(!facts.electron_names.contains(name), "{name}");
    }
    let is_read = |path: &str| rust.iter().any(|file| file.path == path);
    assert!(is_read("crates/one/src/code.rs"));
    assert!(!is_read("crates/one/notes.md") && !is_read("tools/loose.rs"));
}

// runs-here: it starts only git and this program, in a repository of its own.
#[test]
fn ends_with_1_for_each_thing_it_finds_and_for_a_list_that_came_out_empty() {
    let root = made_checkout();
    let put = |place: &str, text: &str| put_in(root.path(), place, text);
    fs::create_dir_all(root.path().join("crates/port-tools/repo-tools")).unwrap();
    put(
        "docs/contributing/developer-guide.md",
        "# Guide\n\n## The tests of the original\n",
    );
    let docs = |words: &[&str]| {
        let mut command = Command::new(PROGRAM);
        command.arg("docs").args(words).current_dir(root.path());
        ended(without_own_settings(&mut command), "")
    };

    let fine = docs(&[]);
    assert_eq!(
        (fine.code, fine.stdout.as_str()),
        (0, "2 pages: all they name is there\n"),
        "{}",
        fine.stderr
    );
    put("docs/page.md", "See `gone.rs`.\n");
    put("crates/devtools/src/help.rs", "// docs/settings/gone.md\n");
    let found = docs(&[]);
    assert_eq!(found.code, 1, "{found:?}");
    for part in [
        "paths: docs/page.md:1: no file is called gone.rs\n",
        "code: crates/devtools/src/help.rs:1: docs/settings/gone.md is not there\n",
    ] {
        assert!(found.stdout.contains(part), "{}", found.stdout);
    }
    // Only what is asked for counts.
    assert_eq!(docs(&["docs/contributing"]).code, 0);
    put("announcements.json", "https://kangentic.com/gone/");
    let in_the_news = "news: announcements.json: https://kangentic.com/gone/ is no address";
    assert!(docs(&[]).stdout.contains(in_the_news));

    put(
        "crates/renderer/components/settings/panel/src/settings/settings_tabs.rs",
        "",
    );
    let empty = docs(&[]);
    assert_eq!((empty.code, empty.stdout.as_str()), (1, ""));
    assert!(
        empty.stderr.contains("nothing was read for: tabs."),
        "{}",
        empty.stderr
    );
}

#[test]
fn misses_a_struct_of_the_board_file_that_has_another_name() {
    let all = [
        "BoardConfig",
        "BoardColumnConfig",
        "BoardColumnAutomations",
        "BoardAutomationConfig",
    ];
    let code = |names: &[&str]| -> String {
        let one = |name: &&str| format!("pub struct {name} {{\n    pub of_{name}: u8,\n}}\n");
        names.iter().map(one).collect()
    };
    let keys = board_keys(&structs_of(&code(&all))).unwrap();
    assert_eq!(keys.len(), 4);
    let error = board_keys(&structs_of(&code(&all[..3]))).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("no struct BoardAutomationConfig")
    );
}

#[test]
fn takes_the_tests_of_this_repo_and_no_word_of_a_comment_between_them() {
    let script = "const OTHER = ['no.test.ts'];\nexport const REPO_TESTS = [\n  'a.test.ts', // like 'b' [1]\n  // It's one of ours.\n  'c.test.ts',\n];\nconst LAST = ['d'];";
    let mut found: Vec<String> = own_tests_of(script).into_iter().collect();
    found.sort();
    assert_eq!(found, ["a.test.ts", "c.test.ts"]);
}

#[test]
fn says_which_section_that_is_left_out_has_another_name() {
    let file = "docs/contributing/developer-guide.md";
    let page = |heading: &str| Page::read(file, &format!("# Guide\n\n## {heading}\n"), &[]);
    assert!(are_sections_there(&[page("The tests of the original")]).is_ok());
    for pages in [vec![], vec![page("Tests of the original")]] {
        let error = are_sections_there(&pages).unwrap_err().to_string();
        assert!(
            error.starts_with(&format!("{file} has no heading")),
            "{error}"
        );
    }
}
