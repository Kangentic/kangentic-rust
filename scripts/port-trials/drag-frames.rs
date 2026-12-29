// Counts the frames a drag drops, in a real Tauri window. Input goes through WebView2's DevTools calls, so
// nobody's mouse or keyboard is used, and the window opens without focus and closes itself.
//
//   drag-frames <label> <address> <runs> [<script to run in the page first>]
//
// The page has to show the board of 7 columns and 100 cards. The result is <label>.json in the current
// folder. With DRAG_TRACE set it also writes <label>.trace.json of the first drags, which shows what a
// late frame was spent on. With DRAG_STEPS set to board-drag-steps.js it runs that and writes its answer.
// Needs tauri 2.13, webview2-com 0.39 and windows 0.62 beside each other, built for release.
use serde_json::{Value, json};
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};
use tauri::Manager;
use webview2_com::{CallDevToolsProtocolMethodCompletedHandler, DevToolsProtocolEventReceivedEventHandler};
use windows::core::{HSTRING, PWSTR};

type Window = tauri::WebviewWindow;

const HELP: &str = r#"
window.frames = [];
window.lanes = () => [...document.querySelectorAll('[data-lane-wrapper]')];
window.cards = (lane) => [...lanes()[lane].querySelectorAll('[data-swimlane-task-list] > [data-task-id]')];
window.centerOf = (element) => { const box = element.getBoundingClientRect(); return [Math.round(box.left + box.width / 2), Math.round(box.top + 20)]; };
window.long = [];
new PerformanceObserver((list) => { for (const entry of list.getEntries()) long.push([Math.round(entry.startTime), Math.round(entry.duration)]); }).observe({ type: 'long-animation-frame' });
(() => { const tick = (time) => { frames.push(time); requestAnimationFrame(tick); }; requestAnimationFrame(tick); })();
// Frames since `from`, those that came later than 1.5 frames, and how late in frames.
window.since = (from) => {
  const seen = frames.filter((time) => time >= from);
  const gaps = seen.slice(1).map((time, index) => time - seen[index]);
  const limit = 1.5 * (window.frameTime ?? 7);
  return { frames: gaps.length, over: gaps.filter((gap) => gap > limit).map((gap) => Math.round(gap * 10) / 10), at: gaps.flatMap((gap, index) => gap > limit ? [Math.round(seen[index] - from)] : []), worst: Math.round(Math.max(0, ...gaps) * 10) / 10, long: long.filter(([start]) => start >= from).map(([start, length]) => [Math.round(start - from), length]) };
};
window.titles = () => lanes().slice(0, 7).map((lane, index) => cards(index).length);
"#;

fn rest(milliseconds: u64) {
    std::thread::sleep(Duration::from_millis(milliseconds));
}

/// Sends a DevTools call. `wait` false leaves its answer, so moves come at their own pace.
fn cdp(window: &Window, method: &'static str, params: Value, wait: bool) -> Value {
    let (sender, receiver) = channel::<String>();
    window
        // SAFETY: `with_webview` runs this on the window's own thread, where WebView2 has to be called.
        .with_webview(move |webview| unsafe {
            let handler = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |_, answer| {
                let _ = sender.send(answer);
                Ok(())
            }));
            let view = webview.controller().CoreWebView2().unwrap();
            view.CallDevToolsProtocolMethod(&HSTRING::from(method), &HSTRING::from(params.to_string()), &handler)
                .unwrap();
        })
        .unwrap();
    if !wait {
        return Value::Null;
    }
    let text = receiver.recv_timeout(Duration::from_secs(150)).expect("an answer within 150 s");
    serde_json::from_str(&text).unwrap_or(Value::Null)
}

/// Records what the page does while `work` runs.
fn traced(window: &Window, label: &str, work: impl FnOnce()) {
    let (sender, receiver) = channel::<String>();
    window
        // SAFETY: as in `cdp`. The text is WebView2's own, which the call has just filled in.
        .with_webview(move |webview| unsafe {
            let view = webview.controller().CoreWebView2().unwrap();
            let handler = DevToolsProtocolEventReceivedEventHandler::create(Box::new(move |_, arguments| {
                let mut text = PWSTR::null();
                arguments.unwrap().ParameterObjectAsJson(&mut text)?;
                let _ = sender.send(text.to_string().unwrap_or_default());
                Ok(())
            }));
            let events = view.GetDevToolsProtocolEventReceiver(&HSTRING::from("Tracing.tracingComplete")).unwrap();
            events.add_DevToolsProtocolEventReceived(&handler, &mut 0).unwrap();
        })
        .unwrap();
    let categories = "devtools.timeline,disabled-by-default-devtools.timeline,blink.user_timing,v8.execute,disabled-by-default-v8.gc";
    cdp(window, "Tracing.start", json!({"transferMode": "ReturnAsStream", "traceConfig": {"includedCategories": categories.split(',').collect::<Vec<_>>()}}), true);
    work();
    cdp(window, "Tracing.end", json!({}), true);
    let done: Value = serde_json::from_str(&receiver.recv_timeout(Duration::from_secs(30)).unwrap()).unwrap();
    let mut all = String::new();
    loop {
        let part = cdp(window, "IO.read", json!({"handle": done["stream"], "size": 4_000_000}), true);
        all += part["data"].as_str().unwrap_or_default();
        if part["eof"] != json!(false) {
            break;
        }
    }
    std::fs::write(format!("{label}.trace.json"), all).unwrap();
}

fn eval(window: &Window, code: &str) -> Value {
    let answer = cdp(window, "Runtime.evaluate", json!({"expression": code, "returnByValue": true, "awaitPromise": true}), true);
    if let Some(error) = answer.get("exceptionDetails") {
        panic!("{code}: {error}");
    }
    answer["result"]["value"].clone()
}

fn mouse(window: &Window, kind: &str, at: (f64, f64)) {
    let buttons = i32::from(kind != "mouseReleased");
    let params = json!({"type": kind, "x": at.0, "y": at.1, "button": "left", "buttons": buttons, "clickCount": 1});
    cdp(window, "Input.dispatchMouseEvent", params, false);
}

/// Moves in a straight line, one step for each frame of a 143 Hz screen.
fn glide(window: &Window, from: &mut (f64, f64), to: (f64, f64), steps: u32) {
    let start = *from;
    let began = Instant::now();
    for step in 1..=steps {
        let part = f64::from(step) / f64::from(steps);
        *from = (start.0 + (to.0 - start.0) * part, start.1 + (to.1 - start.1) * part);
        mouse(window, "mouseMoved", *from);
        let due = Duration::from_micros(7000) * step;
        std::thread::sleep(due.saturating_sub(began.elapsed()));
    }
}

fn key(window: &Window, name: &str, code: u32) {
    let text = if name == "Space" { " " } else { name };
    for kind in ["rawKeyDown", "keyUp"] {
        cdp(window, "Input.dispatchKeyEvent", json!({"type": kind, "key": text, "code": name, "windowsVirtualKeyCode": code}), true);
    }
}

fn point(value: &Value) -> (f64, f64) {
    (value[0].as_f64().unwrap(), value[1].as_f64().unwrap())
}

/// Until the copy is gone and the slides are over.
fn settled(window: &Window) {
    eval(window, "(async () => { do { await new Promise((done) => setTimeout(done, 30)); } while (document.querySelector('.drag-overlay')); await new Promise((done) => setTimeout(done, 260)); })()");
}

fn by_mouse(window: &Window) -> Value {
    eval(window, "document.querySelector('[data-board-lanes]').parentElement.scrollLeft = 0; 1");
    rest(300);
    let mut at = point(&eval(window, "centerOf(cards(0)[1])"));
    let start = at;
    let from = eval(window, "performance.now()");
    mouse(window, "mousePressed", at);
    // Down and up in its own column, over to two others, and to the edge, where the board scrolls.
    glide(window, &mut at, (start.0 + 8.0, start.1 + 180.0), 50);
    glide(window, &mut at, (start.0, start.1 - 40.0), 50);
    glide(window, &mut at, (start.0 + 300.0, start.1 + 120.0), 60);
    glide(window, &mut at, (start.0 + 610.0, start.1 + 40.0), 60);
    glide(window, &mut at, (1540.0, start.1 + 60.0), 70);
    glide(window, &mut at, (1545.0, start.1 + 80.0), 100);
    glide(window, &mut at, (900.0, start.1 + 100.0), 80);
    glide(window, &mut at, (905.0, start.1 + 180.0), 40);
    let held = eval(window, "[!!document.querySelector('.drag-overlay'), document.querySelector('[data-board-lanes]').parentElement.scrollLeft]");
    mouse(window, "mouseReleased", at);
    settled(window);
    let mut result = eval(window, &format!("since({from})"));
    result["held and scrolled to"] = held;
    result["cards after"] = eval(window, "titles()");
    result
}

fn by_keyboard(window: &Window) -> Value {
    eval(window, "document.querySelector('[data-board-lanes]').parentElement.scrollLeft = 0; 1");
    key(window, "Tab", 9);
    eval(window, "cards(0)[1].focus({ focusVisible: true }); 1");
    rest(500);
    let from = eval(window, "performance.now()");
    key(window, "Space", 32);
    rest(150);
    let mut held = Value::Null;
    for (name, code) in [("ArrowDown", 40), ("ArrowDown", 40), ("ArrowDown", 40), ("ArrowUp", 38), ("ArrowRight", 39), ("ArrowDown", 40), ("ArrowRight", 39), ("ArrowRight", 39), ("ArrowRight", 39)] {
        key(window, name, code);
        rest(300);
        held = eval(window, "[!!document.querySelector('.drag-overlay'), document.querySelector('[data-board-lanes]').parentElement.scrollLeft]");
    }
    key(window, "Space", 32);
    settled(window);
    let mut result = eval(window, &format!("since({from})"));
    result["held and scrolled to"] = held;
    result["cards after"] = eval(window, "titles()");
    result
}

fn idle(window: &Window) -> Value {
    let from = eval(window, "performance.now()");
    rest(3000);
    eval(window, &format!("since({from})"))
}

/// Waits for the board, fills it, and starts counting frames. Answers what the page shows.
fn prepare(window: &Window, script: Option<&String>) -> Value {
    eval(window, "(async () => { while (!document.querySelector('[data-board-lanes] [data-task-id]')) await new Promise((done) => setTimeout(done, 100)); })()");
    rest(1000);
    if let Some(script) = script {
        let text = std::fs::read_to_string(script).unwrap();
        eval(window, &format!("(async () => {{ await (0, eval)({}); }})()", json!(text)));
    }
    eval(window, &format!("{HELP}; 1"));
    rest(2000);
    eval(window, "(() => { const gaps = frames.slice(-200).map((time, index, all) => time - all[index - 1]).slice(1).sort((a, b) => a - b); window.frameTime = gaps[gaps.length >> 1]; return { size: [innerWidth, innerHeight, devicePixelRatio], elements: document.querySelectorAll('[data-board-lanes] *').length, cards: titles(), browser: navigator.userAgent.match(/Edg.[\\d.]+/)[0], 'frame ms': frameTime }; })()")
}

fn measure(window: &Window, label: &str, runs: u32, script: Option<&String>) -> Value {
    cdp(window, "Emulation.setFocusEmulationEnabled", json!({"enabled": true}), true);
    let page = prepare(window, script);
    if let Some(steps) = std::env::var_os("DRAG_STEPS") {
        let text = std::fs::read_to_string(steps).unwrap();
        let fill = script.map(|script| std::fs::read_to_string(script).unwrap());
        eval(window, &format!("window.boardDragPrepare = (frame) => {{ const fill = {}; return fill && frame.eval(fill); }}; 1", json!(fill)));
        return eval(window, &format!("(async () => await (0, eval)({}))()", json!(text)));
    }
    let before = idle(window);
    if std::env::var_os("DRAG_TRACE").is_some() {
        traced(window, label, || {
            for _ in 0..3 {
                by_mouse(window);
                by_keyboard(window);
            }
        });
    }
    let mouse: Vec<Value> = (0..runs).map(|_| by_mouse(window)).collect();
    // A new board, because ten drags take ten cards out of the first column.
    cdp(window, "Page.reload", json!({}), true);
    rest(1500);
    prepare(window, script);
    let keyboard: Vec<Value> = (0..runs).map(|_| by_keyboard(window)).collect();
    json!({"page": page, "idle before": before, "mouse": mouse, "keyboard": keyboard, "idle after": idle(window)})
}

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let [label, address, runs, script @ ..] = arguments.as_slice() else {
        panic!("drag-frames <label> <address> <runs> [<script>]");
    };
    let (label, address, runs, script) = (label.clone(), address.clone(), runs.parse().unwrap(), script.first().cloned());
    tauri::Builder::default()
        .setup(move |app| {
            let data = std::env::current_dir()?.join("browser-data-drag");
            let window = tauri::WebviewWindowBuilder::new(app, "main", tauri::WebviewUrl::External(address.parse()?))
                .title("Drag trial, closes itself")
                .inner_size(1600.0, 1000.0)
                .position(60.0, 20.0)
                .focused(false)
                .data_directory(data)
                // Other windows may cover this one, and a covered page would draw once a second.
                .additional_browser_args("--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection,CalculateNativeWinOcclusion --disable-backgrounding-occluded-windows")
                .build()?;
            std::thread::spawn(move || {
                rest(1500);
                let (worker, name) = (window.clone(), label.clone());
                let done = std::thread::spawn(move || measure(&worker, &name, runs, script.as_ref())).join();
                let text = match done {
                    Ok(result) => serde_json::to_string_pretty(&result).unwrap(),
                    Err(_) => "{}".to_owned(),
                };
                std::fs::write(format!("{label}.json"), text).unwrap();
                window.app_handle().exit(0);
            });
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("trial");
}
