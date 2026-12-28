//! What an agent waits for on a page: a click, a read, a picture and a scroll, with the commands the driver sends for
//! each. `speed webview2` asks the other engine. Another program asks Electron the same and compares the lines.

use kangentic_browser_pane::Rect;
use serde_json::{Value, json};

use crate::rig::{Outcome, Rig, Tab, pause, timed};

const ROUNDS: usize = 40;
const WHEEL_TURNS: usize = 120;

/// Counts the clicks, and says when each frame was drawn and when the page moved.
const WATCH: &str = "window.presses=0;document.getElementById('count').addEventListener('click',()=>presses++);\
    window.frames_=[];window.moves=[];addEventListener('scroll',()=>moves.push(performance.now()));\
    (function draw(now){frames_.push(now);requestAnimationFrame(draw)})(performance.now());0";
const SCROLLED: &str = "JSON.stringify({frames:frames_.slice(1),moves,top:scrollY})";
const PAGE_TIMES: &str = "(()=>{const t=performance.getEntriesByType('navigation')[0];\
    return `${innerWidth}x${innerHeight} at ${devicePixelRatio}, first byte ${t.responseStart.toFixed(0)}, \
    loaded ${t.loadEventEnd.toFixed(0)}`})()";

async fn open(rig: &Rig, name: &str, index: i32, bounds: Rect) -> Outcome<Tab> {
    let profile = format!("kng-{:032x}-{:032x}", 1, index);
    let (tab, created) = timed(rig.create(&profile, bounds)).await;
    let tab = tab?;
    let url = rig.pages.here("/busy");
    let (went, loaded) = timed(tab.go(&url)).await;
    went?;
    let times = tab.eval(PAGE_TIMES).await?;
    println!("SPEED {name} created {created:.0} loaded {loaded:.0} page {times}");
    Ok(tab)
}

async fn node(tab: &Tab, selector: &str) -> Outcome<Value> {
    let document = tab
        .send(None, "DOM.getDocument", json!({"depth": 0}))
        .await?;
    let params = json!({"nodeId": document["root"]["nodeId"], "selector": selector});
    Ok(tab.send(None, "DOM.querySelector", params).await?["nodeId"].clone())
}

/// A click, and what each of its three mouse commands took.
async fn click(tab: &Tab) -> Outcome<[f64; 3]> {
    let node = node(tab, "#count").await?;
    tab.send(None, "DOM.scrollIntoViewIfNeeded", json!({"nodeId": node}))
        .await?;
    let model = tab
        .send(None, "DOM.getBoxModel", json!({"nodeId": node}))
        .await?;
    let corner = |index: usize| {
        model["model"]["content"][index]
            .as_f64()
            .unwrap_or_default()
    };
    let (x, y) = (
        f64::midpoint(corner(0), corner(4)),
        f64::midpoint(corner(1), corner(5)),
    );
    let mut took = [0.0; 3];
    for (index, (kind, button, count)) in [
        ("mouseMoved", "none", 0),
        ("mousePressed", "left", 1),
        ("mouseReleased", "left", 1),
    ]
    .into_iter()
    .enumerate()
    {
        let params = json!({"type": kind, "x": x, "y": y, "button": button, "clickCount": count});
        let (sent, time) = timed(tab.send(None, "Input.dispatchMouseEvent", params)).await;
        sent?;
        took[index] = time;
    }
    Ok(took)
}

async fn read(tab: &Tab) -> Outcome {
    let node = node(tab, "#rows").await?;
    tab.send(None, "DOM.getOuterHTML", json!({"nodeId": node}))
        .await?;
    Ok(())
}

async fn picture(tab: &Tab) -> Outcome {
    let params = json!({"format": "png", "captureBeyondViewport": false});
    tab.send(None, "Page.captureScreenshot", params).await?;
    Ok(())
}

fn say(name: &str, mut times: Vec<f64>) {
    times.sort_by(f64::total_cmp);
    let at = |part: usize| {
        times
            .get(times.len() * part / 100)
            .copied()
            .unwrap_or_default()
    };
    println!("SPEED {name} middle {:.1} slow {:.1}", at(50), at(95));
}

pub async fn run(rig: &Rig) -> Outcome {
    let tab = open(rig, "first", 1, Rect::new(10, 50, 900, 440)).await?;
    let second = open(rig, "second", 2, Rect::new(10, 500, 900, 120)).await?;
    second.pane.close();
    pause(1500).await;
    // What a user meets most: the browser runs, and the task has a cookie jar already.
    let later = open(rig, "later", 2, Rect::new(10, 500, 900, 120)).await?;
    later.pane.close();
    pause(1000).await;
    tab.eval(WATCH).await?;
    let mut clicks = Vec::new();
    let mut parts = [Vec::new(), Vec::new(), Vec::new()];
    let mut reads = Vec::new();
    let mut pictures = Vec::new();
    for round in 0..ROUNDS {
        // A mouse move waits for the next frame of the screen, so each round starts at another point of a frame.
        pause(20 + (round as u64 * 7) % 17).await;
        let (done, time) = timed(click(&tab)).await;
        for (part, time) in parts.iter_mut().zip(done?) {
            part.push(time);
        }
        clicks.push(time);
        let (done, time) = timed(read(&tab)).await;
        done?;
        reads.push(time);
        let (done, time) = timed(picture(&tab)).await;
        done?;
        pictures.push(time);
    }
    say("click", clicks);
    for (name, part) in ["move", "press", "release"].into_iter().zip(parts) {
        say(name, part);
    }
    say("read", reads);
    say("picture", pictures);
    let presses = tab.eval("presses").await?;
    rig.check("every click arrived", presses == json!(ROUNDS), presses);
    tab.eval("frames_=[];moves=[];0").await?;
    let mut turns = Vec::new();
    for _ in 0..WHEEL_TURNS {
        let params = json!({"type": "mouseWheel", "x": 400, "y": 200, "button": "none", "clickCount": 0,
            "deltaX": 0, "deltaY": 120});
        let (done, time) = timed(tab.send(None, "Input.dispatchMouseEvent", params)).await;
        done?;
        turns.push(time);
        pause(8).await;
    }
    say("wheel", turns);
    println!(
        "SCROLL {}",
        tab.eval(SCROLLED).await?.as_str().unwrap_or_default()
    );
    // The browser ends a second after its last pane, so this one starts it again, on a data folder that is there.
    tab.pane.close();
    pause(3000).await;
    open(rig, "again", 1, Rect::new(10, 50, 900, 440)).await?;
    Ok(())
}
