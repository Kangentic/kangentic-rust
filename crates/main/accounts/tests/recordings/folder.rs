//! The recordings of `fixtures/record/folder.ts`, on files in memory.

use std::collections::BTreeMap;
use std::io;
use std::path::Path;
use std::sync::Arc;

use kangentic_accounts::homes::folder::{
    AccountFolderReport, AccountFolders, FolderDisk, FolderError, FolderHost, KnownHomes,
    ProvisionInput, WritePrivateJson, accounts_root_of, is_inside_or_same,
    without_long_path_prefix,
};
use kangentic_accounts::homes::home_record::{
    EntryRecord, HOME_RECORD_FILE, HomeRecord, account_own_parts, count_replaced, file_parts,
    hash_parts, whole_file_hash, whole_file_json_hash,
};
use kangentic_accounts::homes::inherited_home::{
    HomeVariables, InheritedHomes, folder_home_variable_names,
};
use kangentic_agent_common::Platform;
use kangentic_agent_common::clock::Clock;
use kangentic_agent_common::files::Files;
use kangentic_agent_common::shared::child_env::Environment;
use kangentic_agent_launch::accounts::{
    CopyFile, DeriveContext, DeriveJson, JsonRecord, SharedEntry, SharedHow,
};
use kangentic_agent_launch::disk::Disk;
use kangentic_config::outside::{Later, OpenReads};
use kangentic_shared_domain::js;
use serde_json::{Map, Value, json};

use crate::each_case;
use crate::fake_disk::FakeDisk;

impl FolderDisk for FakeDisk {
    fn create_private_directories(&self, path: &str) -> io::Result<()> {
        self.create_directories(path)
    }

    fn create_new_directory(&self, path: &str) -> io::Result<()> {
        if self.exists(path) {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        self.create_directories(path)
    }

    fn write_private(&self, path: &str, contents: &[u8]) -> io::Result<()> {
        self.write(path, contents)
    }

    fn append_private(&self, path: &str, contents: &[u8]) -> io::Result<()> {
        self.append(path, contents)
    }

    fn link_directory(&self, target: &str, link: &str) -> io::Result<()> {
        self.put_link(link, target);
        Ok(())
    }

    fn hard_link(&self, _file: &str, _link: &str) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }

    fn read_link(&self, _link: &str) -> io::Result<String> {
        Err(io::ErrorKind::Unsupported.into())
    }
}

/// Writes as `safeWriteJson` does.
pub struct JsonOn<OnDisk>(pub Arc<OnDisk>);

impl<OnDisk: Files> WritePrivateJson for JsonOn<OnDisk> {
    fn write_private_json(&self, path: &str, value: &Value, _source: &str) -> bool {
        let folder = Platform::current().dirname(path);
        let text = format!("{}\n", js::stringify_pretty(value));
        self.0.create_directories(&folder).is_ok() && self.0.write(path, text.as_bytes()).is_ok()
    }
}

/// No read of this process is ever under way.
pub struct NothingRead;

impl OpenReads for NothingRead {
    fn read_tracked(&self, path: &Path) -> Later<io::Result<Vec<u8>>> {
        Box::pin(std::future::ready(std::fs::read(path)))
    }

    fn is_rename_blocked(&self, _path: &Path) -> bool {
        false
    }

    fn blocking_rename(&self, _path: &Path) -> Option<Later<()>> {
        None
    }
}

/// 2026-01-02T03:04:05.678Z
pub struct Recorded;

impl Clock for Recorded {
    fn now_ms(&self) -> i64 {
        1_767_323_045_678
    }
}

fn member<'value>(state: &'value JsonRecord, name: &str) -> Option<&'value JsonRecord> {
    state.get(name)?.as_object()
}

fn told(parts: &indexmap::IndexSet<String>) -> Vec<&String> {
    let mut parts: Vec<&String> = parts.iter().collect();
    parts.sort();
    parts
}

/// `Object.assign({}, first, second)`
fn merged(first: &JsonRecord, second: &JsonRecord) -> JsonRecord {
    let mut all = first.clone();
    all.extend(second.clone());
    all
}

fn derive(
    kind: &str,
    source: &JsonRecord,
    current: &JsonRecord,
    context: &mut DeriveContext,
) -> JsonRecord {
    match kind {
        "merge" => merged(current, source),
        "kept" => {
            let mut next = source.clone();
            for part in &context.account_own_parts {
                match current.get(part) {
                    Some(value) => drop(next.insert(part.clone(), value.clone())),
                    None => drop(next.shift_remove(part)),
                }
            }
            next
        }
        "servers" => {
            let none = JsonRecord::new();
            let servers_of = |state| member(state, "servers").unwrap_or(&none);
            let mut servers = merged(servers_of(current), servers_of(source));
            for part in &context.removed_from_home {
                servers.shift_remove(&part["servers/".len().min(part.len())..]);
            }
            let mut next = merged(current, source);
            next.insert("servers".to_owned(), Value::Object(servers));
            next
        }
        "discard" => {
            context.discarded_parts.insert("theme".to_owned());
            source.clone()
        }
        "told" => {
            let mut next = merged(current, source);
            let parts = json!([
                told(&context.removed_from_home),
                told(&context.account_own_parts)
            ]);
            next.insert("told".to_owned(), parts);
            next
        }
        _ => unreachable!("no derive {kind}"),
    }
}

fn server_parts(state: &JsonRecord) -> JsonRecord {
    member(state, "servers")
        .into_iter()
        .flatten()
        .map(|(name, server)| (format!("servers/{name}"), server.clone()))
        .collect()
}

fn parse_lines(text: &str) -> Option<JsonRecord> {
    let lines: Vec<&str> = text
        .split('\n')
        .filter(|line| !line.starts_with("//"))
        .collect();
    serde_json::from_str(&lines.join("\n")).ok()
}

fn shared_entry(entry: &Value) -> SharedEntry {
    let name = entry["name"].as_str().unwrap().to_owned();
    let is = |what: &str| entry[what] == Value::Bool(true);
    let word = |what: &str, usual: &'static str| entry[what].as_str().unwrap_or(usual).to_owned();
    let how = match entry["how"].as_str().unwrap() {
        "copy" => SharedHow::CopyFile(CopyFile {
            required: is("required"),
            report_replaced: is("reportReplaced"),
            transform: is("shout").then(|| Arc::new(|text: &str| text.to_uppercase()) as _),
        }),
        "text" => {
            let (name, kind) = (name.clone(), word("text", "import"));
            SharedHow::Text(Arc::new(move |home| match kind.as_str() {
                "import" => Some(format!("@{home}/{name}\n")),
                "fixed" => Some("fixed text\r\n".to_owned()),
                _ => None,
            }))
        }
        "own" => SharedHow::OwnDir,
        _ => {
            let kind = word("derive", "merge");
            let mut derived = DeriveJson::new(move |source, current, context| {
                derive(&kind, source, current, context)
            });
            derived.required = is("required");
            derived.keep_account_parts = is("keep");
            derived.user_parts = match entry["parts"].as_str() {
                Some("all") => Some(Arc::new(JsonRecord::clone)),
                Some(_) => Some(Arc::new(server_parts)),
                None => None,
            };
            if is("lines") {
                derived.parse = Some(Arc::new(parse_lines));
            }
            if is("beside") {
                derived.source_path = Some(Arc::new(|home| format!("{home}.json")));
                derived.target_path = Some(Arc::new(|folder| format!("{folder}/beside.json")));
            }
            derived.lock = match entry["lock"].as_str() {
                Some("pass") => Some(Arc::new(|_, work| work)),
                Some(_) => Some(Arc::new(|_, _| {
                    Box::pin(async { Err("lock failed".into()) })
                })),
                None => None,
            };
            SharedHow::DeriveJson(Box::new(derived))
        }
    };
    SharedEntry { name, how }
}

const HOME: &str = "/home/dev/.agent";
const ACCOUNT: &str = "/config/accounts/agent/2";

fn shown(answer: Result<AccountFolderReport, FolderError>) -> Value {
    match answer {
        Err(error) => json!({ "failed": error.to_string() }),
        Ok(report) => {
            let problems = report.problems.iter();
            let problems: Vec<Value> = problems
                .map(|problem| {
                    json!([
                        problem.entry,
                        problem.code,
                        problem.shape,
                        problem.link_target
                    ])
                })
                .collect();
            json!({
                "problems": problems,
                "conversationLinkFailed": report.conversation_link_failed,
                "historyPrivate": report.history_private,
            })
        }
    }
}

#[tokio::test]
async fn refreshes_an_account_folder_as_the_original() {
    for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "account-folder-refresh")
    {
        let disk = Arc::new(FakeDisk::of(&case));
        let host = FolderHost {
            disk: disk.clone(),
            writer: Arc::new(JsonOn(disk.clone())),
            open_reads: Arc::new(NothingRead),
            clock: Arc::new(Recorded),
            platform: Platform::Linux,
            environment: Environment::new(),
            temp_folder: "/tmp".to_owned(),
            home_folder: "/home/dev".to_owned(),
        };
        let folders = AccountFolders::new(host, tokio::runtime::Handle::current());
        let mut answers = Vec::new();
        for step in case.argument::<Vec<Value>>(0) {
            if let Some(path) = step["write"].as_str() {
                disk.put(path, step["text"].as_str().unwrap());
            } else if let Some(path) = step["remove"].as_str() {
                disk.remove(path);
            } else {
                let answer = folders
                    .provision(ProvisionInput {
                        account_folder: ACCOUNT.to_owned(),
                        default_home: step["home"].as_str().unwrap_or(HOME).to_owned(),
                        entries: step["refresh"]
                            .as_array()
                            .unwrap()
                            .iter()
                            .map(shared_entry)
                            .collect(),
                        account_data_subfolder: step["subfolder"].as_str().map(str::to_owned),
                        known_homes: KnownHomes::default(),
                    })
                    .await;
                let held: BTreeMap<String, String> = disk
                    .files()
                    .into_iter()
                    .filter_map(|(path, text)| Some((path.strip_prefix(ACCOUNT)?.to_owned(), text)))
                    .collect();
                answers.push(json!({ "answer": shown(answer), "held": held }));
            }
        }
        case.assert_returns(&answers);
        case.assert_files(&disk.files());
    }
}

#[test]
fn judges_the_parts_of_a_file_as_the_original() {
    let all: Vec<JsonRecord> =
        kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "home-record-parts")
            .iter()
            .map(|case| case.argument(0))
            .collect();
    let mut records: Vec<Option<EntryRecord>> = vec![None, Some(None)];
    records.extend(all[..5].iter().map(|parts| Some(Some(hash_parts(parts)))));
    let whole = [("file".to_owned(), "x".to_owned())];
    records.push(Some(Some(whole.into_iter().collect())));
    each_case("home-record-parts", |case| {
        let parts: JsonRecord = case.argument(0);
        let hashes = hash_parts(&parts);
        let replaced: Vec<Vec<usize>> = records
            .iter()
            .map(|recorded| {
                let count = |next| count_replaced(recorded.as_ref(), &parts, next);
                all.iter().map(count).collect()
            })
            .collect();
        let own: Vec<Vec<_>> = records
            .iter()
            .flatten()
            .map(|recorded| {
                let own = |home| account_own_parts(recorded, &parts, home);
                all.iter().map(own).collect()
            })
            .collect();
        let is_whole =
            |recorded: &Option<EntryRecord>| recorded.as_ref().and_then(whole_file_hash).is_some();
        case.assert_returns(&json!({
            "hashes": hashes,
            "order": hashes.keys().collect::<Vec<_>>(),
            "whole": whole_file_json_hash(&parts),
            "isWhole": records.iter().map(is_whole).collect::<Vec<_>>(),
            "replaced": replaced,
            "own": own,
        }));
    });
    each_case("home-record-file-parts", |case| {
        let parts = file_parts(&case.argument::<String>(0));
        case.assert_returns(&json!([parts, hash_parts(&parts)]));
    });
}

#[test]
fn keeps_the_record_as_the_original() {
    each_case("home-record-save", |case| {
        let disk = Arc::new(FakeDisk::of(case));
        let mut record = HomeRecord::load(&*disk, Platform::Linux, ACCOUNT);
        let sets: Vec<(String, EntryRecord)> = case.argument(0);
        let mut before = vec![json!(record.linked_home())];
        before.extend(
            sets.iter()
                .map(|(entry, _)| json!(record.get(entry).cloned().flatten())),
        );
        for (entry, held) in sets {
            record.set(&entry, held);
        }
        if let Some(home) = case.argument(1) {
            record.set_linked_home(home);
        }
        record.save(&JsonOn(disk.clone()));
        case.assert_returns(&before);
        case.assert_files(&disk.files());
    });
    let disk = Arc::new(FakeDisk::default());
    HomeRecord::load(&*disk, Platform::Linux, ACCOUNT).save(&JsonOn(disk.clone()));
    assert!(!disk.exists(&format!("{ACCOUNT}/{HOME_RECORD_FILE}")));
}

#[test]
fn sorts_the_homes_it_was_started_with_out_as_the_original() {
    let sources = [
        ("claude", ["HOME_VAR", "OTHER_VAR"]),
        ("codex", ["OTHER_VAR", "CODEX_VAR"]),
    ];
    let sources = sources.map(|(agent, variables)| HomeVariables {
        agent: agent.to_owned(),
        variables: variables.map(str::to_owned).to_vec(),
    });
    for (fixture, platform) in [
        ("inherited-homes-linux", Platform::Linux),
        ("inherited-homes-win32", Platform::Windows),
    ] {
        each_case(fixture, |case| {
            let disk = FakeDisk::default();
            let accounts_root: String = case.argument(0);
            let mut environment: Environment = case.argument(1);
            let mut homes = InheritedHomes::default();
            let answers: Vec<Value> = case
                .argument::<Vec<Value>>(2)
                .iter()
                .map(|step| {
                    let mut answer = Vec::new();
                    if step["drop"].is_boolean() {
                        answer = homes.drop_account_homes(
                            &disk,
                            platform,
                            &mut environment,
                            &accounts_root,
                            &sources,
                        );
                    } else if step["adopt"].is_object() {
                        answer = homes.adopt_shell_homes(
                            &disk,
                            platform,
                            &mut environment,
                            &serde_json::from_value(step["adopt"].clone()).unwrap(),
                            &accounts_root,
                            &sources,
                        );
                    } else {
                        let name = step["set"].as_str().unwrap();
                        match step["to"].as_str() {
                            Some(value) => {
                                drop(environment.insert(name.to_owned(), value.to_owned()))
                            }
                            None => drop(environment.shift_remove(name)),
                        }
                    }
                    let mut state = Map::new();
                    state.insert("answer".to_owned(), json!(answer));
                    // Compared without its order: the original sets a blank variable in place.
                    let sorted: BTreeMap<_, _> = environment.iter().collect();
                    state.insert("environment".to_owned(), json!(sorted));
                    for source in &sources {
                        let origin =
                            homes.origin(&source.agent, &source.variables, &environment, platform);
                        state.insert(source.agent.clone(), json!(origin));
                    }
                    Value::Object(state)
                })
                .collect();
            case.assert_returns(&json!({
                "names": folder_home_variable_names(&sources),
                "answers": answers,
            }));
        });
    }
}

#[test]
fn compares_folders_as_the_original() {
    for (fixture, platform) in [
        ("folder-inside-linux", Platform::Linux),
        ("folder-inside-win32", Platform::Windows),
    ] {
        each_case(fixture, |case| {
            let (child, parent): (String, String) = (case.argument(0), case.argument(1));
            let inside = is_inside_or_same(&FakeDisk::default(), platform, &child, &parent);
            case.assert_returns(&inside);
        });
    }
    each_case("long-path-prefix", |case| {
        case.assert_returns(&without_long_path_prefix(&case.argument::<String>(0)));
    });
    each_case("accounts-root", |case| {
        case.assert_returns(&accounts_root_of(
            Platform::Linux,
            &case.argument::<String>(0),
        ));
    });
}
