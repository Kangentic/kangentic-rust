//! Compares each part with what the original returned, over `fixtures/*.json`.

mod readers;
mod usage_totals;

use kangentic_port_fixtures::Case;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

fn load(fixture: &str) -> Vec<Case> {
    kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), fixture)
}

/// One call of a recorded script.
struct Step {
    method: String,
    values: Vec<Value>,
}

impl Step {
    fn argument<T: DeserializeOwned>(&self, index: usize) -> T {
        let value = self.values.get(index).cloned().unwrap_or_default();
        serde_json::from_value(value)
            .unwrap_or_else(|error| panic!("{}: argument {index}: {error}", self.method))
    }

    fn text(&self, index: usize) -> String {
        self.argument(index)
    }
}

fn json(answer: impl Serialize) -> Value {
    serde_json::to_value(answer).unwrap()
}

/// Runs each script of a recording through `run`, which starts from `Target::default()`, and compares all
/// the answers.
fn assert_scripts<Target: Default>(fixture: &str, run: impl Fn(&mut Target, &Step) -> Value) {
    for case in load(fixture) {
        let mut target = Target::default();
        let answers: Vec<Value> = case
            .argument::<Vec<Vec<Value>>>(0)
            .into_iter()
            .map(|mut step| {
                let method = step.remove(0).as_str().unwrap().to_owned();
                run(&mut target, &Step { method, values: step })
            })
            .collect();
        case.assert_returns(&answers);
    }
}
