use std::fs;

use kangentic_agent_common::files::SystemFiles;

use super::*;

/// The message is that of `clearPreviewCloneFolder`.
#[tokio::test]
async fn clears_nothing_but_a_folder_of_a_clone() {
    let folder = tempfile::tempdir().unwrap();
    let path = |parts: &[&str]| {
        let path = parts
            .iter()
            .fold(folder.path().to_owned(), |path, part| path.join(part));
        path.to_string_lossy().into_owned()
    };
    let (root, clone) = (path(&["clones"]), path(&["clones", "project-1"]));
    let (inside, beside) = (path(&["clones", "project-1", "src"]), path(&["other"]));
    fs::create_dir_all(&inside).unwrap();
    fs::create_dir_all(&beside).unwrap();
    let files: Arc<dyn Files> = Arc::new(SystemFiles);
    let clear = async |folder: &str| clear(&files, Platform::current(), folder, &root).await;
    for kept in [&inside, &root, &beside] {
        let refused = clear(kept).await.unwrap_err().to_string();
        let expected =
            format!("Refusing to clear {kept}: it is not a preview clone folder under {root}");
        assert_eq!(refused, expected);
        assert!(fs::exists(kept).unwrap());
    }
    // The second time there is nothing left.
    for _ in 0..2 {
        clear(&clone).await.unwrap();
        assert!(!fs::exists(&clone).unwrap());
    }
}

#[test]
fn puts_every_column_on_the_cheap_model_as_the_original_does() {
    for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "cheap-overrides") {
        // A board that cannot be read leaves no file either.
        let overrides =
            cheap_overrides(&case.argument::<String>(0), &[AUTO_MODE]).unwrap_or_default();
        case.assert_returns(&overrides);
    }
}

#[test]
fn a_real_agent_gets_no_column_in_plan_mode() {
    let team = r#"{ "columns": [{ "id": "a", "permissionMode": "plan" }, { "id": "b", "permissionMode": "dontAsk" }] }"#;
    let modes = |replaced| {
        let local = cheap_overrides(team, replaced).unwrap().unwrap();
        let local: Value = serde_json::from_str(&local).unwrap();
        let mode = |column: usize| {
            local["columns"][column]["permissionMode"]
                .as_str()
                .map(str::to_owned)
        };
        (mode(0), mode(1))
    };
    assert_eq!(modes(&[AUTO_MODE]), (None, None));
    assert_eq!(
        modes(&[AUTO_MODE, PLAN_MODE]),
        (Some("acceptEdits".to_owned()), None)
    );
}
