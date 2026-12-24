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
        ("-- nothing", "The supplied SQL string contains no statements"),
        ("DELETE FROM tasks", no_data),
        ("PRAGMA query_only = OFF", no_data),
        ("SELECT * FROM nope", "no such table: nope"),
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
