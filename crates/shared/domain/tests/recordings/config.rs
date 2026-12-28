use kangentic_shared_domain::config::*;
use kangentic_shared_domain::js;
use serde_json::{Map, Value};

use crate::each_case;

type Object = Map<String, Value>;

#[test]
fn reads_a_key_path() {
    each_case("nested-values", |case| {
        let object: Object = case.argument(0);
        let path: String = case.argument(1);
        let value = get_nested_value(&object, &path);
        case.assert_returns(&(has_nested_key(&object, &path), value.is_some(), value));
    });
}

#[test]
fn removes_a_key_and_what_it_empties() {
    each_case("remove-nested-key", |case| {
        let mut object: Object = case.argument(0);
        remove_nested_key(&mut object, &case.argument::<String>(1));
        case.assert_returns(&object);
    });
}

#[test]
fn merges_settings() {
    each_case("deep-merge", |case| {
        case.assert_returns(&deep_merge(
            case.argument(0),
            &case.argument(1),
            DeepMergeOptions::default(),
        ));
    });
    each_case("deep-merge-options", |case| {
        let merge = |options| deep_merge(case.argument(0), &case.argument(1), options);
        case.assert_returns(&[
            merge(DeepMergeOptions {
                replace_flat_maps: false,
                ..DeepMergeOptions::default()
            }),
            merge(DeepMergeOptions {
                dictionary_paths: &["a.deep", "x.boardPrompts"],
                ..DeepMergeOptions::default()
            }),
        ]);
    });
    // Compared as the text `config.json` gets.
    each_case("deep-merge-config", |case| {
        let merged = deep_merge_config(case.argument(0), &case.argument(1));
        case.assert_returns(&js::stringify_pretty(&Value::Object(merged)));
    });
}

#[test]
fn compares_values() {
    each_case("deep-equal", |case| {
        case.assert_returns(&deep_equal(&case.argument(0), &case.argument(1)));
    });
}
