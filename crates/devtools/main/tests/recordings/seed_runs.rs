//! Whole seeds against recordings of the original's.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::sync::{Arc, Mutex};

use kangentic_agent_common::Platform;
use kangentic_agent_common::shared::child_env::variable;
use kangentic_agent_common::utility_process::off_main_exec::{
    ExecCommand, ExecError, ExecOutput, HostExecRequest,
};
use kangentic_shared_types::{DevSeedGitChangesResult, Number};
use serde::Serialize;
use serde_json::{Value, json};
use sha1::{Digest, Sha1};

use crate::load;
use crate::seeds::Rig;

fn sha1(data: impl AsRef<[u8]>) -> String {
    let digest = Sha1::digest(data.as_ref());
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// `JSON.stringify` of plain rows.
fn sha1_of(value: &impl Serialize) -> String {
    sha1(serde_json::to_string(value).unwrap())
}

#[tokio::test]
async fn seeds_the_usage_of_the_original() {
    for (index, case) in load("seed-usage-run").into_iter().enumerate() {
        let rig = Rig::new();
        let ids: Vec<String> = case.argument(1);
        // A new project comes first in the list.
        for id in ids.iter().rev() {
            let project = rig.test.add_project(id);
            let database = rig.test.data.databases.global().unwrap();
            let renamed = "UPDATE projects SET id = ? WHERE id = ?";
            database.execute(renamed, [id, &project.id]).unwrap();
        }
        // The original counts its runs from case to case.
        for _ in 0..index {
            rig.seeds.usage_data(Number::ZERO).await.unwrap();
        }
        rig.index.turns.lock().unwrap().clear();

        let seeded = rig.seeds.usage_data(case.argument(0)).await.unwrap();
        let query: String = case.argument(2);
        let rows: Vec<Value> = ids.iter().map(|id| rig.rows(id, &query)).collect();
        let ledgers = rig.index.turns.lock().unwrap();
        let ledgers = ledgers.iter().map(|(project_id, sessions)| {
            let sessions = sessions.iter().map(|session| {
                let turns = session.turns.iter().map(|turn| {
                    let usage = &turn.usage;
                    json!([
                        turn.turn_uuid.replace(&session.session_id, ""),
                        turn.ts,
                        turn.model,
                        usage.input_tokens,
                        usage.output_tokens,
                        usage.cache_creation_input_tokens,
                        usage.cache_read_input_tokens,
                    ])
                });
                json!([
                    session.session_id,
                    session.indexed_at,
                    turns.collect::<Vec<_>>()
                ])
            });
            json!(["dev.recordTurns", project_id, sessions.collect::<Vec<_>>()])
        });
        case.assert_returns(&(seeded, rows, ledgers.collect::<Vec<_>>()));
    }
}

#[tokio::test]
async fn seeds_the_graph_of_the_original() {
    for case in load("seed-graph-run") {
        let rig = Rig::new();
        let project = rig.open("one");
        let seeded = rig.seeds.knowledge_graph(&case.argument(0)).await.unwrap();
        let tasks = rig.rows(&project.id, &case.argument::<String>(1));
        let mut sessions = rig.rows(&project.id, &case.argument::<String>(2));
        for session in sessions.as_array_mut().unwrap() {
            assert_eq!(session[3], json!(project.path));
            session[3] = json!("/project");
        }
        let ids = |query: &str| -> Vec<String> {
            let rows = rig.rows(&project.id, query);
            let rows = rows.as_array().unwrap().iter();
            rows.map(|row| row[0].as_str().unwrap().to_owned())
                .collect()
        };
        let task_ids = ids("SELECT id FROM tasks ORDER BY display_id");
        let session_ids = ids("SELECT id FROM sessions ORDER BY rowid");
        let agent_ids = ids("SELECT agent_session_id FROM sessions ORDER BY rowid");
        let place = |ids: &[String], id: &str| ids.iter().position(|other| other == id).unwrap();

        let writes = rig.index.documents.lock().unwrap();
        let [write] = &writes[..] else {
            panic!("one write")
        };
        assert_eq!(write.project_id, project.id);
        let documents = write.documents.iter().map(|document| {
            let chunks = document.chunks.iter().map(|chunk| {
                let ends = (
                    &chunk.ts_start,
                    &chunk.ts_end,
                    &chunk.turn_uuid_start,
                    &chunk.turn_uuid_end,
                );
                assert_eq!(ends, (&None, &None, &None, &None));
                format!(
                    "{}|{}|{}|{}|{}",
                    chunk.seq, chunk.role, chunk.token_estimate, chunk.content_hash, chunk.text
                )
            });
            let chunks: Vec<String> = chunks.collect();
            let embedded = document.vectors.iter();
            let embedded = embedded.map(|vector| if vector.is_some() { 'x' } else { '-' });
            let vectors = document.vectors.iter().flatten().flatten();
            let vectors: Vec<u8> = vectors.flat_map(|number| number.to_le_bytes()).collect();
            json!([
                document.corpus,
                place(&task_ids, &document.task_id),
                place(&session_ids, &document.session_id),
                place(&agent_ids, &document.agent_session_id),
                document.meta_json,
                sha1(chunks.join("\n")),
                embedded.collect::<String>(),
                sha1(vectors),
            ])
        });
        let documents: Vec<Value> = documents.collect();
        let sent = (
            1,
            "dev.writeDocuments",
            "project-1",
            write.dimensions,
            &write.model_tag,
        );
        case.assert_returns(&(seeded, tasks, sha1_of(&sessions), sent, documents));
    }
}

/// The files below a folder, each with a hash of what is in it. Only the name of a picture is there, because
/// every library packs one another way.
fn files_in(folder: &Path) -> BTreeMap<String, String> {
    fn add(folder: &Path, above: &str, found: &mut BTreeMap<String, String>) {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            let name = format!("{above}{}", path.file_name().unwrap().to_str().unwrap());
            if path.is_dir() {
                add(&path, &format!("{name}/"), found);
            } else if name.ends_with(".png") {
                found.insert(name, "picture".to_owned());
            } else {
                found.insert(name, sha1(fs::read(path).unwrap()));
            }
        }
    }
    let mut found = BTreeMap::new();
    // Only Windows opens `x/..` when there is no `x`.
    let folder = Platform::current().normalize(folder.to_str().unwrap());
    add(Path::new(&folder), "", &mut found);
    found
}

// runs-here: git is a closure here, so nothing is started.
#[tokio::test]
async fn tells_git_what_the_original_does() {
    let rig = Rig::new();
    let root = rig.clones.root().unwrap();
    let above = Platform::current().dirname(&root);
    for case in load("seed-git-run") {
        let _ = fs::remove_dir_all(&root);
        let first = Path::new(&root).join("project-1");
        fs::create_dir_all(&first).unwrap();
        fs::write(first.join("readme.md"), "").unwrap();

        let told = Arc::new(Mutex::new(Vec::new()));
        let folders = Arc::new(Mutex::new(Vec::<String>::new()));
        let failing: Option<String> = case.argument(1);
        let (executor_told, executor_folders) = (Arc::clone(&told), Arc::clone(&folders));
        let (executor_root, executor_above) = (root.clone(), above.clone());
        let executor = move |request: HostExecRequest, _| {
            let ExecCommand::File { file, args } = request.command else {
                panic!("a line of the shell")
            };
            // The original names the folder with `-C`, and the port starts git in it.
            let folder = &request.options.cwd.unwrap();
            let environment = request.options.env.unwrap();
            let variable = |name| variable(&environment, name, Platform::current());
            let ceiling = match variable("GIT_CEILING_DIRECTORIES").unwrap() {
                ceiling if ceiling == executor_root => "<root>",
                ceiling if ceiling == executor_above => "/data",
                ceiling => panic!("{ceiling}"),
            };
            let place = folder.replace(&executor_root, "");
            executor_told.lock().unwrap().push(json!([
                file,
                "-C",
                place,
                args,
                variable("GIT_AUTHOR_DATE"),
                variable("GIT_COMMITTER_DATE"),
                ceiling,
                sha1_of(&files_in(Path::new(folder))),
            ]));
            let mut folders = executor_folders.lock().unwrap();
            if !folders.contains(folder) {
                folders.push(folder.clone());
            }
            let fails = failing
                .as_ref()
                .is_some_and(|failing| place.ends_with(failing));
            let answer = if fails {
                Err(ExecError::Other("git failed".to_owned()))
            } else {
                Ok(ExecOutput::default())
            };
            Box::pin(async { answer }) as _
        };
        rig.off_main.set_executor(Some(Arc::new(executor)));

        let targets: Vec<String> = case.argument(0);
        let targets: Vec<String> = targets
            .iter()
            .map(|target| format!("{root}{target}"))
            .collect();
        let seeded = rig.seeds.git_changes(&targets).await;
        let left = folders.lock().unwrap();
        let left = left.iter();
        let left = left.map(|folder| (folder.replace(&root, ""), files_in(Path::new(folder))));
        let answer = seeded.map(|seeded: DevSeedGitChangesResult| {
            (
                seeded,
                told.lock().unwrap().clone(),
                left.collect::<Vec<_>>(),
            )
        });
        case.assert_result(&answer);
    }
}
