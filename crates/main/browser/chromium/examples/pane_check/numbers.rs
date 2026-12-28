//! No pane, one and ten, with a stop at each so another program can count the memory of this one and of all it
//! started. `numbers webview2` opens the same panes in the other engine.

use std::io::{Write, stdin, stdout};

use kangentic_browser_pane::Rect;

use crate::rig::{Outcome, Rig, Tab, timed};

/// Says what is there, and goes on when a line comes in.
fn stop_at(what: &str) -> Outcome {
    println!("AT {what}");
    stdout().flush()?;
    stdin().read_line(&mut String::new())?;
    Ok(())
}

async fn open(rig: &Rig, index: i32) -> Outcome<Tab> {
    let bounds = Rect::new(10 + index % 5 * 188, 50 + index / 5 * 290, 180, 280);
    let profile = format!("kng-{:032x}-{:032x}", 1, index + 1);
    rig.open(&profile, bounds, "/busy").await
}

pub async fn run(rig: &Rig) -> Outcome {
    stop_at("none")?;
    let mut tabs = Vec::new();
    for index in 0..10 {
        let (tab, milliseconds) = timed(open(rig, index)).await;
        tabs.push(tab?);
        println!("PANE {} {milliseconds:.0}", index + 1);
        if index == 0 {
            stop_at("one")?;
        }
    }
    stop_at("ten")
}
