//! The messages of the main process by their channels, for a stand-in of it. The tests and the example page share it.

use std::collections::HashMap;
use std::sync::LazyLock;

use kangentic_shared_domain::config::deep_merge_config;
use kangentic_shared_types::{AppConfig, ipc};
use serde_json::{Value, json};

/// A message of the main process: what the original calls it, and its parameters in their order.
pub struct Message {
    pub method: String,
    pub parameters: Vec<String>,
}

fn camel_case(name: &str) -> String {
    let mut words = name.trim_start_matches("r#").split('_');
    let first = words.next().unwrap().to_owned();
    words.fold(first, |text, word| {
        let (start, rest) = word.split_at(1);
        text + &start.to_uppercase() + rest
    })
}

/// The names of `a: A, b: B<C, D>`.
fn parameters(fields: &str) -> Vec<String> {
    let (mut depth, mut names, mut field) = (0, Vec::new(), String::new());
    for letter in fields.chars().chain([',']) {
        match letter {
            '<' | '(' => depth += 1,
            '>' | ')' => depth -= 1,
            _ => {}
        }
        if letter != ',' || depth > 0 {
            field.push(letter);
            continue;
        }
        if let Some((name, _)) = std::mem::take(&mut field).split_once(':') {
            names.push(camel_case(name.trim()));
        }
    }
    names
}

/// Every message, by its channel, read from the list the app has.
pub static MESSAGES: LazyLock<HashMap<&str, Message>> = LazyLock::new(|| {
    let table = include_str!("../../../../artifact-viewer/src/bridge/messages/table.rs");
    let is_code =
        |line: &&str| !line.trim_start().starts_with("//") && !line.trim_start().starts_with('#');
    let table = table.lines().filter(is_code).collect::<Vec<_>>().join(" ");
    let channels: HashMap<&str, &str> = ipc::ALL.iter().copied().collect();
    let mut messages = HashMap::new();
    for group in table.split("pub mod ").skip(1) {
        let (head, body) = group.split_once('{').unwrap();
        let group = head.split('"').nth(1).unwrap();
        let entries: Vec<&str> = body.split("\" = ").collect();
        for pair in entries.windows(2) {
            let method = pair[0].rsplit('"').next().unwrap();
            let (channel, rest) = pair[1].split_once('{').unwrap();
            let fields = rest.split('}').next().unwrap();
            let message = Message {
                method: format!("{group}.{method}"),
                parameters: parameters(fields),
            };
            // A message that 0.74.0 does not have is not in the list of its channels.
            if let Some(&channel) = channels.get(channel.trim()) {
                messages.insert(channel, message);
            }
        }
    }
    messages
});

/// The settings a step names, over the defaults.
pub fn settings_of(patch: &Value) -> Value {
    let Value::Object(defaults) = json!(AppConfig::default()) else {
        unreachable!("the settings are an object")
    };
    deep_merge_config(defaults, patch.as_object().unwrap()).into()
}
