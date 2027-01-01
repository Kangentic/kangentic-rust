use super::*;
use kangentic_port_fixtures::load;
use serde_json::{Value, json};
use std::sync::Arc;

use crate::testing::{FakeAccess, FakeHost, Reply, outcome_of, sum};

/// Each variable is this many of this character.
fn environment_of(variables: Vec<(String, usize, String)>) -> HostVariables {
    variables
        .into_iter()
        .map(|(name, length, unit)| (name, unit.repeat(length)))
        .collect()
}

#[test]
fn keeps_the_variables_that_fit() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "bounded-environment") {
        let (fits, omitted) = bounded_host_environment(&environment_of(case.argument(0)));
        let shown = |(name, value): (&String, &String)| {
            let length = value.encode_utf16().count();
            let value = if length > 20 {
                format!("{length}:{}", sum(value.as_bytes()))
            } else {
                value.clone()
            };
            json!([name, value])
        };
        case.assert_returns(&json!([
            fits.iter().map(shown).collect::<Vec<_>>(),
            omitted
        ]));
    }
}

#[tokio::test]
async fn runs_a_script_on_the_projects_host() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "host-script") {
        let replies: Option<Vec<Reply>> = case.argument(3);
        let access = replies.map(|replies| FakeAccess(Arc::new(FakeHost::new(replies))));
        let hosts = ProjectHosts::for_tests(access.clone());
        let project: Option<String> = case.argument(0);
        let runner = host_script_runner(&hosts, project.as_deref(), &case.argument::<String>(1));
        let outcome = match runner.unwrap() {
            None => Ok(json!("runs here")),
            Some(runner) => {
                let run = HostScriptRun {
                    script: r#"npm test; "x""#.to_owned(),
                    environment: environment_of(case.argument(2)),
                    timeout_ms: 60_000.0,
                };
                runner.run(run).await.map(|done| {
                    let mut shown = json!(done.result);
                    shown["omittedVariables"] = json!(done.omitted_variables);
                    shown
                })
            }
        };
        let mut result = outcome_of::<Value>(&outcome);
        result.insert(
            "asked".to_owned(),
            json!(access.map(|access| access.0.asked()).unwrap_or_default()),
        );
        case.assert_returns(&result);
    }
}
