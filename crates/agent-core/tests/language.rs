//! The texts an agent declares are in the language of the app now. The language is one for the whole process, so this
//! test has a program of its own.
#![expect(
    clippy::expect_used,
    clippy::unreachable,
    reason = "a test fails by panicking"
)]

#[path = "agents/computer.rs"]
#[expect(dead_code, reason = "this test needs less of it")]
mod computer;

use kangentic_i18n::{Locale, set_language};
use serde_json::{Value, json};

#[test]
fn an_agent_says_what_it_offers_in_the_language_of_now() {
    let computer = computer::Computer::new();
    let labels = |locale| {
        set_language(locale);
        let codex = computer.agents.get("codex").expect("an agent");
        let label = codex.launch_options()[0].label.clone();
        let told = computer
            .agents
            .adapters()
            .filter_map(|agent| agent.live_telemetry_unsupported());
        (label, told.map(|told| json!(told)).collect::<Vec<Value>>())
    };
    let (english, told) = labels(Locale::En);
    let (german, told_in_german) = labels(Locale::De);
    assert_eq!(
        (&*english, &*german),
        ("Disable ChatGPT Apps", "ChatGPT Apps deaktivieren")
    );
    assert!(!told.is_empty());
    for (english, german) in told.iter().zip(&told_in_german) {
        assert_ne!(english, german);
    }
    assert_eq!(labels(Locale::En), (english, told));
}
