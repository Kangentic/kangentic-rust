//! What `query_db` says when a query fails. The recorder runs another SQLite library than the app, so these are the
//! words in the source of `better-sqlite3` 13, and SQLite's own.

use serde_json::json;

use super::world::answers;

fn query(sql: &str) -> serde_json::Value {
    let mut answers = answers(&[("query_db", json!({ "sql": sql }))]);
    answers.remove(0)
}

#[test]
fn a_query_that_fails_says_why() {
    let more_than_one = "The supplied SQL string contains more than one statement";
    let no_data = "This statement does not return data. Use run() instead";
    for (sql, reason) in [
        ("SELECT 1; SELECT 2", more_than_one),
        ("SELECT 1; nonsense", more_than_one),
        (
            "-- nothing",
            "The supplied SQL string contains no statements",
        ),
        ("DELETE FROM tasks", no_data),
        ("PRAGMA query_only = OFF", no_data),
        ("SELECT * FROM nope", "no such table: nope"),
        ("SELECT nope FROM tasks", "no such column: nope"),
        ("SELEC 1", "near \"SELEC\": syntax error"),
        ("SELECT ?", "Too few parameter values were provided"),
        ("SELECT :id", "Missing named parameters"),
        (
            "UPDATE swimlanes SET name = 'x' RETURNING id",
            "attempt to write a readonly database",
        ),
    ] {
        let expected = json!({ "success": false, "error": format!("Query failed: {reason}") });
        assert_eq!(query(sql), expected, "{sql}");
    }
}

#[test]
fn a_large_number_loses_its_last_digits() {
    let answer = query("SELECT 9007199254740993 AS n");
    let table = "| n |\n| --- |\n| 9007199254740992 |\n\n1 row(s).";
    assert_eq!(answer["message"], json!(table));
}

#[test]
fn a_project_can_be_written_again_after_a_query() {
    let answers = answers(&[
        (
            "query_db",
            json!({ "sql": "UPDATE swimlanes SET name = 'x' RETURNING id" }),
        ),
        ("create_task", json!({ "title": "New" })),
    ]);
    assert_eq!(answers[0]["success"], json!(false));
    assert_eq!(answers[1]["success"], json!(true));
}

#[test]
fn a_second_statement_is_refused_before_it_does_anything() {
    let foreign_keys = || {
        (
            "query_db",
            json!({ "sql": "SELECT foreign_keys FROM pragma_foreign_keys" }),
        )
    };
    let answers = answers(&[
        foreign_keys(),
        (
            "query_db",
            json!({ "sql": "SELECT 1; PRAGMA foreign_keys = OFF" }),
        ),
        ("query_db", json!({ "sql": "SELECT 1; SELECT * FROM nope" })),
        (
            "query_db",
            json!({ "sql": "SELECT 1 AS n; -- one\n /* more */ ;" }),
        ),
        // The first try puts a query between brackets, and this one closes them.
        (
            "query_db",
            json!({ "sql": "SELECT 1); PRAGMA foreign_keys = OFF; --" }),
        ),
        foreign_keys(),
    ]);
    assert_eq!(answers[0]["data"], json!([{ "foreign_keys": 1 }]));
    assert_eq!(answers[5], answers[0]);
    assert_eq!(
        answers[4]["error"],
        json!("Query failed: near \")\": syntax error")
    );
    let refusal = "Query failed: The supplied SQL string contains more than one statement";
    assert_eq!(answers[1]["error"], json!(refusal));
    assert_eq!(answers[2]["error"], json!(refusal));
    assert_eq!(answers[3]["data"], json!([{ "n": 1 }]));
}

/// The options are in `.cargo/config.toml`. The names of the functions are in SQLite's documentation, and
/// `deps/defines.gypi` of `better-sqlite3` turns them on.
#[test]
fn a_query_has_the_functions_that_the_original_was_built_with() {
    for (sql, value) in [
        ("SELECT sqrt(16) AS n", json!(4)),
        (
            "SELECT median(value) AS n FROM json_each('[1, 2, 9]')",
            json!(2),
        ),
        (
            "SELECT percentile_cont(value, 0.5) AS n FROM json_each('[1, 3]')",
            json!(2),
        ),
        (
            "SELECT geopoly_area('[[0,0],[2,0],[2,2],[0,2],[0,0]]') AS n",
            json!(4),
        ),
        ("SELECT x'616263' LIKE 'abc' AS n", json!(0)),
    ] {
        assert_eq!(query(sql)["data"], json!([{ "n": value }]), "{sql}");
    }
}
