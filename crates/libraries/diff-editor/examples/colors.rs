//! Holds the colors of code against monaco's on real files. `scripts/port-trials/token-files.mjs` writes them.

use kangentic_diff_editor::tokens::{Known, LanguageId, LineState, Token, try_tokenize_line};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

#[derive(Deserialize)]
struct Case {
    file: String,
    language: String,
    lines: Vec<(String, String)>,
}

fn written(language: LanguageId, tokens: &[Token]) -> String {
    let written = tokens.iter().map(|token| {
        let other = (token.language != language).then(|| format!("@{}", token.language.name()));
        format!(
            "{}:{}{}",
            token.offset,
            token.kind,
            other.unwrap_or_default()
        )
    });
    written.collect::<Vec<_>>().join(" ")
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args()
        .nth(1)
        .ok_or("name the file token-files.mjs wrote")?;
    let cases: Vec<Case> = serde_json::from_str(&std::fs::read_to_string(path)?)?;
    let known = Known { json: true };
    let mut different = 0;
    let mut spent: BTreeMap<&str, (usize, Duration, Duration)> = BTreeMap::new();
    for case in &cases {
        let language = LanguageId::new(&case.language);
        let mut state = LineState::start(known, language);
        let mut found = Vec::with_capacity(case.lines.len());
        let mut longest = Duration::ZERO;
        let started = Instant::now();
        for (line, _) in &case.lines {
            let line_started = Instant::now();
            let tokens = try_tokenize_line(known, language, line, &state);
            longest = longest.max(line_started.elapsed());
            found.push(tokens.ok().map(|(tokens, next)| {
                state = next;
                tokens
            }));
        }
        let took = started.elapsed();
        let (lines, all, most) = spent.entry(&case.language).or_default();
        *lines += case.lines.len();
        *all += took;
        *most = longest.max(*most);
        for (index, ((line, expected), tokens)) in case.lines.iter().zip(&found).enumerate() {
            let tokens = tokens
                .as_ref()
                .map_or_else(|| "stuck".to_owned(), |tokens| written(language, tokens));
            if tokens != *expected {
                different += 1;
                if different <= 20 {
                    println!(
                        "{}:{}: {line}\n  monaco {expected}\n  here   {tokens}",
                        case.file,
                        index + 1
                    );
                }
            }
        }
    }
    for (language, (lines, all, most)) in &spent {
        println!("{language}: {lines} lines in {all:.1?}, the slowest line {most:.1?}");
    }
    let lines: usize = spent.values().map(|(lines, ..)| lines).sum();
    println!("{different} of {lines} lines come out different");
    Ok(())
}
