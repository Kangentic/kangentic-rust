//! Puts one of the two identities of `identity.json` into the program.

use std::{env, fs, io};

#[path = "src/identity/choice.rs"]
mod choice;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-changed=src/identity/choice.rs");
    println!("cargo::rerun-if-changed=identity.json");
    let read = |name: &str| {
        println!("cargo::rerun-if-env-changed={name}");
        env::var(name).ok()
    };
    let name = choice::choose(
        read(choice::SWITCH).as_deref(),
        read("GITHUB_REPOSITORY").as_deref(),
        read("GITHUB_WORKFLOW_REF").as_deref(),
    )?;
    let all: serde_json::Value = serde_json::from_slice(&fs::read("identity.json")?)?;
    let one = all[name]
        .as_object()
        .ok_or_else(|| io::Error::other(format!("identity.json has no {name}")))?;
    for (key, value) in one {
        let value = value
            .as_str()
            .ok_or_else(|| io::Error::other(format!("{key} is no text")))?;
        println!(
            "cargo::rustc-env=KANGENTIC_IS_{}={value}",
            key.to_uppercase()
        );
    }
    Ok(())
}
