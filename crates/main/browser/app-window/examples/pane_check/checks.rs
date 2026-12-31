//! The checks themselves. Each prints what it saw, so a failure says more than "false".

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use kangentic_browser_pane::{
    DialogKind, PaneError, PaneEvent, PaneSetup, PaneState, PermissionKind, Place,
    ProcessFailureReason, ProcessKind, ProfileName, Rect, SavedProfile, Tint, WindowHandle,
    still_picture,
};
use serde_json::{Value, json};

use crate::desktop;
use crate::pages::FILE_SIZE;
use crate::rig::{LIMIT, Outcome, Rig, Tab, Watcher, evaluate, lock, pause, timed, until};

const LEFT: Rect = Rect::new(60, 60, 400, 300);
const RIGHT: Rect = Rect::new(500, 60, 400, 300);
const GREEN: [u8; 3] = [0, 160, 0];
const BLUE: [u8; 3] = [0, 0, 192];
const LOW: Rect = Rect::new(60, 380, 400, 200);
const SECOND: Duration = Duration::from_secs(1);

/// The jar names the original gives two tasks of one project.
fn jar(task: u128) -> String {
    format!(
        "kng-{:032x}-{task:032x}",
        0x0f8f_ad5b_d9cb_469f_a165_7086_7728_950e_u128
    )
}

pub async fn basics(rig: &Rig) -> Outcome {
    let (one, first) = timed(rig.create(&jar(1), LEFT)).await;
    let one = one?;
    one.go(&rig.pages.here("/green")).await?;
    let state = one.pane.state();
    rig.check(
        "a pane opens a page and says so",
        state.title == "green" && state.url == rig.pages.here("/green") && !state.is_loading,
        format!("{state:?}"),
    );
    let downloads = rig.folder.join("downloads");
    std::fs::create_dir(&downloads)?;
    let client = Watcher {
        takes_keys: true,
        accepts_dialogs: true,
        downloads_to: Some(downloads.clone()),
        ..Watcher::default()
    };
    let (two, second) = timed(rig.create_with(&jar(2), RIGHT, client)).await;
    let two = two?;
    two.go(&rig.pages.here("/blue")).await?;
    rig.note(
        "milliseconds to create the first pane and the second",
        format!("{first:.0} and {second:.0}"),
    );
    // Without a click before it, which `eval` pretends.
    let sound = json!({"expression": "[new AudioContext().state, navigator.languages.join()]", "returnByValue": true});
    let sound = one.send(None, "Runtime.evaluate", sound).await?["result"]["value"].clone();
    rig.check(
        "a page may play without a click, as in the original",
        sound[0] == "running" || !rig.is_shared(),
        &sound,
    );

    focus(rig, &two).await?;
    place_and_cut(rig, &two).await?;
    frame_from_another_site(rig, &one).await?;
    dialog(rig, &one, &two).await?;
    popup(rig, &two).await?;
    download(rig, &two, &downloads).await?;
    cookies(rig, &one, &two).await?;
    keys(rig, &two).await?;
    guest_script(rig, &one).await?;
    refusals(rig, &one).await?;
    controls(rig, &one).await?;
    still(rig, &one).await?;
    second_window(rig, &one).await?;
    closing(rig, one, two).await
}

/// How things end, what a page asks, and what a pane starts with.
pub async fn edges(rig: &Rig) -> Outcome {
    let one = rig.create(&jar(1), LEFT).await?;
    loading(rig, &one).await?;
    questions(rig).await?;
    start_values(rig).await?;
    refused_downloads(rig, &one).await?;
    download_of_a_closed_pane(rig).await?;
    calls_from_a_callback(rig).await
}

/// The user types in the app while an agent opens, clicks and types in a pane.
async fn focus(rig: &Rig, two: &Tab) -> Outcome {
    // No Chromium takes a key for a page that it has not drawn yet.
    let is_drawn = "performance.getEntriesByType('paint').length > 0";
    let drawn = until(LIMIT, || {
        let drawn = desktop::app_eval(&rig.window, is_drawn).ok()?;
        (drawn == true).then_some(())
    });
    drawn.await.ok_or("the app's page was never drawn")?;
    desktop::focus_app(&rig.window)?;
    desktop::app_eval(&rig.window, "document.getElementById('mine').focus()")?;
    pause(200).await;
    let before = desktop::keyboard_holder(rig.top);
    two.send(
        None,
        "Emulation.setFocusEmulationEnabled",
        json!({"enabled": true}),
    )
    .await?;
    let typed = "typing while an agent works";
    for letter in typed.chars() {
        desktop::type_into(desktop::keyboard_holder(rig.top), letter);
        two.click(60, 35, "left").await?;
        two.eval("window.focus(); document.getElementById('field').focus()")
            .await?;
        two.send(
            None,
            "Input.dispatchKeyEvent",
            json!({"type": "char", "text": "z"}),
        )
        .await?;
    }
    pause(200).await;
    let app_has = desktop::app_eval(&rig.window, "document.getElementById('mine').value")?;
    let pane_has = two
        .eval("[document.getElementById('field').value, window.clicks]")
        .await?;
    rig.check(
        "typing in the app lands in the app while an agent works",
        before != 0 && desktop::keyboard_holder(rig.top) == before && app_has == typed,
        format!("app {app_has}, pane {pane_has}"),
    );
    rig.check(
        "the agent's keys and clicks land in the pane",
        pane_has == json!(["z".repeat(typed.len()), typed.len()]),
        &pane_has,
    );
    Ok(())
}

async fn place_and_cut(rig: &Rig, two: &Tab) -> Outcome {
    let whole = desktop::picture(&rig.window, rig.top)?;
    let hole = Rect::new(600, 200, 100, 80);
    let (cut, milliseconds) = timed(two.pane.cut(vec![hole])).await;
    cut?;
    pause(200).await;
    let with_hole = desktop::picture(&rig.window, rig.top)?;
    // The pane moves under the hole, which stays where the menu is.
    two.pane.place(Rect::new(520, 80, 360, 280)).await?;
    pause(200).await;
    let moved = desktop::picture(&rig.window, rig.top)?;
    let inner = two.eval("innerWidth * devicePixelRatio").await?;
    two.pane.cut(Vec::new()).await?;
    pause(200).await;
    let closed = desktop::picture(&rig.window, rig.top)?;
    let seen = [
        whole.at(650, 240),
        with_hole.at(650, 240),
        with_hole.at(560, 330),
        moved.at(650, 240),
        moved.at(560, 330),
        moved.at(505, 330),
        closed.at(650, 240),
    ];
    rig.check(
        "a hole shows the app, stays put when the pane moves, and closes again",
        seen == [BLUE, GREEN, BLUE, GREEN, BLUE, GREEN, BLUE],
        format!("{seen:?}, cut in {milliseconds:.1} ms"),
    );
    rig.check(
        "the page gets the pane's new size",
        inner
            .as_f64()
            .is_some_and(|width| (width - 360.0).abs() < 2.0),
        &inner,
    );
    two.pane.place(RIGHT).await?;
    Ok(())
}

async fn frame_from_another_site(rig: &Rig, one: &Tab) -> Outcome {
    let mut events = one
        .pane
        .events(&["Target.attachedToTarget", "Network.requestWillBeSent"])
        .await?;
    let attach = json!({"autoAttach": true, "waitForDebuggerOnStart": false, "flatten": true});
    one.send(None, "Target.setAutoAttach", attach).await?;
    one.go(&rig.pages.here("/holder")).await?;
    let attached = tokio::time::timeout(LIMIT, events.recv())
        .await?
        .ok_or("no event")?;
    let session = attached.params["sessionId"].as_str().map(str::to_owned);
    pause(500).await;
    one.send(session.as_deref(), "Network.enable", json!({}))
        .await?;
    one.click(110, 85, "left").await?;
    let inside = one
        .eval_in(session.as_deref(), "[location.pathname, window.clicks]")
        .await?;
    one.eval_in(
        session.as_deref(),
        "fetch('/green').then(answer => answer.status)",
    )
    .await?;
    let asked = tokio::time::timeout(LIMIT, events.recv())
        .await?
        .ok_or("no event")?;
    rig.check(
        "a frame from another site can be driven, and its events carry its session",
        inside == json!(["/blue", 1]) && asked.session.is_some() && asked.session == session,
        format!("{inside}, {} from {:?}", asked.method, asked.session),
    );
    let code = "new Promise(done => navigator.geolocation.getCurrentPosition(() => done('yes'), error => done(error.code)))";
    let answer = one.eval_in(session.as_deref(), code).await?;
    let asked = std::mem::take(&mut *lock(&one.client.permissions));
    rig.check(
        "a frame of another site is denied a permission as the page is",
        answer == 1
            && asked
                .iter()
                .map(|request| request.kind)
                .eq([PermissionKind::Geolocation]),
        format!("{answer} {asked:?}"),
    );
    let refused = one.pane.send(None, "Foo.bar", json!({})).await;
    rig.check(
        "a refused command says why",
        matches!(refused, Err(PaneError::Command { code: Some(_), .. })),
        format!("{refused:?}"),
    );
    Ok(())
}

async fn dialog(rig: &Rig, one: &Tab, two: &Tab) -> Outcome {
    let mut events = two.pane.events(&["Page.javascriptDialogOpening"]).await?;
    two.send(None, "Page.enable", json!({})).await?;
    let answers = two
        .eval("[confirm('sure?'), prompt('name?', 'none')]")
        .await?;
    let heard = tokio::time::timeout(LIMIT, events.recv())
        .await?
        .ok_or("no event")?;
    let asked = std::mem::take(&mut *lock(&two.client.dialogs));
    rig.check(
        "the app answers a page's dialogs, and the driver hears of them",
        answers == json!([true, "typed"])
            && asked
                .iter()
                .map(|dialog| dialog.kind)
                .eq([DialogKind::Confirm, DialogKind::Prompt])
            && asked[1].default_text == "none"
            && heard.params["message"] == "sure?",
        format!("{answers} {asked:?}"),
    );
    let answers = one
        .eval("[confirm('sure?'), prompt('name?', 'none')]")
        .await?;
    rig.check(
        "and dismisses them by default",
        answers == json!([false, null]),
        &answers,
    );
    Ok(())
}

async fn popup(rig: &Rig, two: &Tab) -> Outcome {
    let refused = two.eval("String(window.open('/green'))").await?;
    rig.check(
        "a popup is refused unless the app opens it",
        refused == "null",
        &refused,
    );

    two.client.keeps_popups.store(true, Ordering::SeqCst);
    let code =
        "window.child = window.open('/green', '_blank', 'width=300,height=200'); !!window.child";
    let opened = two.pane.send(None, "Runtime.evaluate", evaluate(code));
    let request = until(LIMIT, || lock(&two.client.popups).pop())
        .await
        .ok_or("no popup")?;
    let (url, size) = (request.url.clone(), request.size);
    let client = Arc::new(Watcher::default());
    let setup = rig.setup(Rect::new(300, 380, 300, 200), &client);
    let pane = tokio::time::timeout(LIMIT, request.open(setup)).await??;
    let popup = Tab { pane, client };
    popup.loaded(0, LIMIT).await?;
    let opened = tokio::time::timeout(LIMIT, opened).await??;
    let has_opener = popup.eval("[!!window.opener, location.pathname]").await?;
    let from_opener = two.eval("window.child.document.title").await?;
    rig.check(
        "a popup opens as a pane that knows its opener",
        opened["result"]["value"] == true
            && has_opener == json!([true, "/green"])
            && from_opener == "green",
        format!("{url} {size:?} {has_opener} {from_opener}"),
    );
    popup
        .eval("setTimeout(() => window.close(), 20); 1")
        .await?;
    let asks = popup
        .client
        .wait(0, LIMIT, |event| *event == PaneEvent::CloseRequested)
        .await;
    rig.check("a page that closes itself asks the app", asks.is_some(), "");
    // Dropping the only handle closes the pane.
    let client = Arc::clone(&popup.client);
    drop(popup);
    let closed = client
        .wait(0, LIMIT, |event| *event == PaneEvent::Closed)
        .await;
    rig.check("a pane with no handle left closes", closed.is_some(), "");

    let opened = two.pane.send(None, "Runtime.evaluate", evaluate(code));
    let request = until(LIMIT, || lock(&two.client.popups).pop())
        .await
        .ok_or("no popup")?;
    let client = Arc::new(Watcher::default());
    let mut setup = rig.setup(Rect::new(300, 380, 300, 200), &client);
    setup.shows_dialogs = true;
    let pane = tokio::time::timeout(LIMIT, request.open(setup)).await??;
    let popup = Tab { pane, client };
    popup.loaded(0, LIMIT).await?;
    drop(opened);
    popup.send(None, "Page.enable", json!({})).await?;
    popup
        .eval("setTimeout(() => { window.said = confirm('Sure?'); }, 50); 1")
        .await?;
    pause(600).await;
    let waits = tokio::time::timeout(Duration::from_millis(500), popup.eval("window.said")).await;
    let yes = json!({"accept": true});
    // Fails where no box is open.
    let answered = popup
        .send(None, "Page.handleJavaScriptDialog", yes)
        .await
        .is_ok();
    let said = popup.eval("window.said").await?;
    rig.check(
        "a box for the person waits, and the app is not asked",
        waits.is_err() && answered && said == true && lock(&popup.client.dialogs).is_empty(),
        format!("{said}"),
    );
    drop(popup);

    // A pane is not told that this asks for a background tab. Whoever sent the click knows.
    two.eval("{ const link = document.createElement('a'); link.id = 'tab'; link.href = '/green'; link.style = 'position:absolute;left:20px;top:120px;width:80px;height:30px;background:white'; document.body.append(link) } 1").await?;
    two.click(60, 135, "middle").await?;
    let tab = until(LIMIT, || lock(&two.client.popups).pop()).await;
    rig.check(
        "an agent's middle click asks the app first, like any popup",
        tab.as_ref()
            .is_some_and(|request| request.url.ends_with("/green")),
        format!("{tab:?}"),
    );
    drop(tab);
    two.eval("document.getElementById('tab').remove()").await?;
    two.client.keeps_popups.store(false, Ordering::SeqCst);
    Ok(())
}

async fn download(rig: &Rig, two: &Tab, folder: &std::path::Path) -> Outcome {
    let from = two.client.heard();
    two.eval("{ const link = document.createElement('a'); link.href = '/file'; document.body.append(link); link.click(); link.remove() } 1").await?;
    let is_done = |event: &PaneEvent| matches!(event, PaneEvent::DownloadFinished { .. });
    let done = two.client.wait(from, LIMIT, is_done).await;
    let size = std::fs::metadata(folder.join("report.txt")).map(|file| file.len());
    rig.check(
        "a download lands where the app says",
        size.as_ref().is_ok_and(|size| *size == FILE_SIZE as u64)
            && matches!(
                done,
                Some(PaneEvent::DownloadFinished {
                    completed: true,
                    ..
                })
            ),
        format!("{size:?} {done:?}"),
    );

    two.eval("addEventListener('dragover', event => event.preventDefault()); addEventListener('drop', event => { event.preventDefault(); window.dropped = [...event.dataTransfer.files].map(file => file.name + ' ' + file.size) }); 1").await?;
    let file = folder.join("report.txt");
    for kind in ["dragEnter", "dragOver", "drop"] {
        let data = json!({"items": [], "files": [file], "dragOperationsMask": 1});
        two.send(
            None,
            "Input.dispatchDragEvent",
            json!({"type": kind, "x": 200, "y": 200, "data": data}),
        )
        .await?;
    }
    pause(200).await;
    let dropped = two.eval("window.dropped").await?;
    rig.check(
        "an agent drops a file on a page",
        dropped == json!([format!("report.txt {FILE_SIZE}")]),
        &dropped,
    );
    Ok(())
}

async fn body_of(rig: &Rig, tab: &Tab, path: &str) -> Outcome<String> {
    tab.go(&rig.pages.here(path)).await?;
    Ok(tab
        .eval("document.body.textContent")
        .await?
        .as_str()
        .unwrap_or_default()
        .to_owned())
}

async fn cookies(rig: &Rig, one: &Tab, two: &Tab) -> Outcome {
    one.go(&rig.pages.here("/sign-in")).await?;
    let (mine, theirs) = (
        body_of(rig, one, "/cookies").await?,
        body_of(rig, two, "/cookies").await?,
    );
    rig.check(
        "each profile has its own cookies",
        mine == "login=secret" && theirs.is_empty(),
        format!("{mine:?} {theirs:?}"),
    );

    let url = rig.pages.here("/");
    let found = one
        .send(None, "Network.getCookies", json!({"urls": [url]}))
        .await?;
    let cookie = &found["cookies"][0];
    let copy = json!({"name": cookie["name"], "value": cookie["value"], "httpOnly": cookie["httpOnly"], "url": url});
    two.send(None, "Network.setCookie", copy).await?;
    let copied = body_of(rig, two, "/cookies").await?;
    rig.check(
        "a hidden sign-in cookie can be copied to another task",
        cookie["httpOnly"] == true && copied == "login=secret",
        &copied,
    );

    let profile = ProfileName::from_jar(&jar(2))?;
    tokio::time::timeout(LIMIT, rig.panes.clear_profile(&profile)).await??;
    let (cleared, kept) = (
        body_of(rig, two, "/cookies").await?,
        body_of(rig, one, "/cookies").await?,
    );
    rig.check(
        "clearing one profile leaves the other",
        cleared.is_empty() && kept == "login=secret",
        format!("{cleared:?} {kept:?}"),
    );
    Ok(())
}

async fn keys(rig: &Rig, two: &Tab) -> Outcome {
    two.go(&rig.pages.here("/blue")).await?;
    two.eval(
        "window.keys = []; addEventListener('keydown', event => window.keys.push(event.key)); 1",
    )
    .await?;
    let from = two.client.heard();
    two.pane.focus().await?;
    let focused = two
        .client
        .wait(from, LIMIT, |event| *event == PaneEvent::Focused)
        .await;
    pause(200).await;
    let holder = desktop::keyboard_holder(rig.top);
    desktop::press_in(holder, 0x78, 0x43);
    let key = until(LIMIT, || lock(&two.client.keys).pop()).await;
    desktop::press_in(holder, 0x41, 0x1E);
    pause(300).await;
    let page_saw = two.eval("window.keys").await?;
    rig.check(
        "a pane given the keyboard says so",
        focused.is_some() && desktop::is_inside(rig.top, holder),
        "",
    );
    rig.check(
        "the app takes F9 and the page never sees it",
        key.is_some_and(|key| key.virtual_key == 0x78) && !page_saw.to_string().contains("F9"),
        format!("{key:?}, page saw {page_saw}"),
    );
    let letters = lock(&two.client.keys).len();
    rig.check(
        "a plain letter goes to the page unseen",
        letters == 0 && page_saw == json!(["a"]),
        &page_saw,
    );

    // The app's own page marks the pane as its control with the keyboard, when it hears that a pane has it.
    desktop::app_eval(&rig.window, "document.getElementById('mine').focus()")?;
    pause(300).await;
    let still = desktop::keyboard_holder(rig.top);
    desktop::press_in(still, 0x43, 0x2E);
    pause(300).await;
    let page_saw = two.eval("window.keys").await?;
    rig.check(
        "a control that the app's page focuses takes the keyboard from no pane",
        still == holder && page_saw == json!(["a", "c"]),
        format!("window {holder:#x}, then {still:#x}, page saw {page_saw}"),
    );

    two.pane.hide().await?;
    pause(200).await;
    let holder = desktop::keyboard_holder(rig.top);
    desktop::press_in(holder, 0x42, 0x30);
    pause(200).await;
    let page_saw = two.eval("window.keys").await?;
    rig.check(
        "a pane that hides lets go of the keyboard",
        holder != 0 && page_saw == json!(["a", "c"]),
        format!(
            "window {holder:#x}, app {:#x}, page saw {page_saw}",
            rig.top.0
        ),
    );
    two.pane.show().await?;
    tab_through(rig, two).await?;
    two.pane.focus().await?;
    pause(200).await;

    // The user had clicked into the page, and now an agent starts. The app takes the keyboard back first.
    let from = two.client.heard();
    desktop::focus_app(&rig.window)?;
    desktop::app_eval(
        &rig.window,
        "const mine = document.getElementById('mine'); mine.value = ''; mine.focus()",
    )?;
    let blurred = two
        .client
        .wait(from, LIMIT, |event| *event == PaneEvent::Blurred)
        .await;
    pause(200).await;
    two.eval("const field = document.getElementById('field'); field.value = ''; field.focus()")
        .await?;
    for letter in "hello".chars() {
        desktop::type_into(desktop::keyboard_holder(rig.top), letter);
        two.click(160, 35, "left").await?;
        two.send(
            None,
            "Input.dispatchKeyEvent",
            json!({"type": "char", "text": "z"}),
        )
        .await?;
    }
    pause(200).await;
    let app_has = desktop::app_eval(&rig.window, "document.getElementById('mine').value")?;
    let pane_has = two.eval("document.getElementById('field').value").await?;
    rig.check(
        "the app takes the keyboard back from a pane, and an agent's clicks leave it there",
        blurred.is_some() && app_has == "hello" && pane_has == "zzzzz",
        format!("app {app_has}, pane {pane_has}"),
    );
    Ok(())
}

/// The Tab key goes into a page, through its controls and out of it again.
async fn tab_through(rig: &Rig, two: &Tab) -> Outcome {
    let (virtual_key, scan_code) = (0x09, 0x0F);
    two.eval(
        "document.body.insertAdjacentHTML('afterbegin', '<button id=first>1</button>'); \
         document.body.insertAdjacentHTML('beforeend', '<button id=last>2</button>'); \
         window.reached = []; addEventListener('focusin', event => window.reached.push(event.target.id)); 1",
    )
    .await?;
    let from = two.client.heard();
    two.pane.tab_into(false).await?;
    pause(200).await;
    let entered = two.eval("window.reached.slice()").await?;
    let is_out = |event: &PaneEvent| matches!(event, PaneEvent::TabbedOut { .. });
    let mut out = None;
    // More than the page has.
    for _ in 0..12 {
        desktop::press_in(desktop::keyboard_holder(rig.top), virtual_key, scan_code);
        out = two
            .client
            .wait(from, Duration::from_millis(300), is_out)
            .await;
        if out.is_some() {
            break;
        }
    }
    let reached = two.eval("window.reached").await?;
    let names: Vec<&str> = reached
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    rig.check(
        "Tab goes into the page at its first control",
        names.first() == Some(&"first"),
        format!("entered at {entered}"),
    );
    rig.check(
        "Tab goes through the page's controls, and past the last one the app hears it",
        out == Some(PaneEvent::TabbedOut { backward: false }) && names.contains(&"last"),
        format!("reached {reached}, {out:?}"),
    );
    two.pane.tab_into(true).await?;
    pause(200).await;
    let back_at = two.eval("document.activeElement.id").await?;
    rig.check(
        "Shift+Tab goes into the page at its last control",
        back_at == "last",
        &back_at,
    );
    Ok(())
}

/// The original runs a script of its own in every page. A script in a world of its own does that here.
async fn guest_script(rig: &Rig, one: &Tab) -> Outcome {
    let mut events = one.pane.events(&["Runtime.bindingCalled"]).await?;
    one.send(None, "Page.enable", json!({})).await?;
    one.send(None, "Runtime.enable", json!({})).await?;
    one.send(
        None,
        "Runtime.addBinding",
        json!({"name": "report", "executionContextName": "guest"}),
    )
    .await?;
    let source = "addEventListener('pointerdown', event => report(String(event.button)), true)";
    one.send(
        None,
        "Page.addScriptToEvaluateOnNewDocument",
        json!({"source": source, "worldName": "guest"}),
    )
    .await?;
    let from = one.client.heard();
    one.go(&rig.pages.here("/blue")).await?;
    // A page gets no mouse before it has drawn once.
    pause(500).await;
    let ready = lock(&one.client.events)[from..]
        .iter()
        .filter(|event| matches!(event, PaneEvent::DomReady))
        .count();
    rig.check(
        "a page with a hidden script says once that it is ready",
        ready == 1,
        ready,
    );
    let mut heard = Vec::new();
    for button in ["left", "back", "forward"] {
        one.click(200, 200, button).await?;
        let event = tokio::time::timeout(LIMIT, events.recv())
            .await?
            .ok_or("no event")?;
        heard.push(event.params["payload"].clone());
    }
    let page_sees = one.eval("typeof report").await?;
    rig.check(
        "a hidden script reports presses, the back and forward buttons included",
        heard == ["0", "3", "4"] && page_sees == "undefined",
        format!("{heard:?}, page sees {page_sees}"),
    );
    Ok(())
}

async fn refusals(rig: &Rig, one: &Tab) -> Outcome {
    one.go(&rig.pages.here("/blue")).await?;
    for url in [
        "file:///C:/Windows/win.ini",
        "chrome://version",
        "data:text/html,x",
    ] {
        let refused = one.go_within(url, LIMIT).await;
        let state = one.pane.state();
        rig.check(
            "an address that is no web page is refused",
            refused.is_err() && state.url.ends_with("/blue"),
            url,
        );
    }
    one.eval("location.href = 'mailto:someone@example.com'; 1")
        .await?;
    pause(300).await;
    rig.check(
        "a mail link opens nothing",
        one.eval("location.pathname").await? == "/blue",
        "",
    );
    let code = "new Promise(done => navigator.geolocation.getCurrentPosition(() => done('yes'), error => done(error.code)))";
    let answer = one.eval(code).await?;
    let asked: Vec<PermissionKind> = lock(&one.client.permissions)
        .iter()
        .map(|request| request.kind)
        .collect();
    rig.check(
        "a permission is denied unless the app allows it",
        answer == 1 && asked == [PermissionKind::Geolocation],
        format!("{answer} {asked:?}"),
    );
    let missing = one.go(&rig.pages.here("/missing")).await;
    rig.check(
        "a 404 page is a page",
        missing.is_ok(),
        format!("{missing:?}"),
    );
    // A port nobody listens on, and one the browser never opens.
    let free = std::net::TcpListener::bind("127.0.0.1:0")?.local_addr()?;
    for url in [format!("http://{free}/"), "http://127.0.0.1:9/".to_owned()] {
        let lost = one.go(&url).await;
        let is_error = lost
            .as_ref()
            .is_err_and(|error| error.to_string().contains("error: Some("));
        rig.check(
            "a page that cannot load is an error",
            is_error,
            format!("{lost:?}"),
        );
    }
    let from = one.client.heard();
    let answer = one
        .send(
            None,
            "Page.navigate",
            json!({"url": format!("http://{free}/")}),
        )
        .await?;
    rig.check(
        "DevTools gives the browser's own words for it",
        answer["errorText"] == "net::ERR_CONNECTION_REFUSED",
        &answer,
    );
    // Its error page can come after the answer, and the next page would be taken for it.
    let _ = one.loaded(from, LIMIT).await;
    let refused = one
        .send(
            None,
            "Page.navigate",
            json!({"url": "file:///C:/Windows/win.ini"}),
        )
        .await;
    pause(300).await;
    rig.check(
        "and the app still decides where a page goes",
        !one.pane.state().url.starts_with("file"),
        format!("{refused:?}"),
    );
    let nowhere = rig.setup(LEFT, &Arc::default());
    let place = Place {
        window: WindowHandle(0),
        ..nowhere.place
    };
    let refused = rig
        .panes
        .create(
            &ProfileName::from_jar(&jar(1))?,
            PaneSetup { place, ..nowhere },
        )
        .await;
    rig.check(
        "a window that is not the app's is refused",
        refused.is_err_and(|error| error == PaneError::BadWindow),
        "",
    );
    Ok(())
}

async fn controls(rig: &Rig, one: &Tab) -> Outcome {
    one.go(&rig.pages.here("/green")).await?;
    one.go(&rig.pages.here("/blue")).await?;
    let from = one.client.heard();
    one.pane.go_back().await?;
    one.loaded(from, LIMIT).await?;
    let back = one.pane.state();
    let from = one.client.heard();
    one.pane.go_forward().await?;
    one.loaded(from, LIMIT).await?;
    let forward = one.pane.state();
    rig.check(
        "back and forward",
        back.title == "green"
            && back.can_go_forward
            && forward.title == "blue"
            && forward.can_go_back,
        format!("{back:?} {forward:?}"),
    );
    one.eval("window.kept = 1").await?;
    let from = one.client.heard();
    one.pane.reload().await?;
    one.loaded(from, LIMIT).await?;
    rig.check(
        "reload",
        one.eval("typeof window.kept").await? == "undefined",
        "",
    );

    let before = one
        .eval("devicePixelRatio")
        .await?
        .as_f64()
        .unwrap_or_default();
    one.pane.set_zoom(1.5).await?;
    one.go(&rig.pages.other_site("/green")).await?;
    let after = one
        .eval("devicePixelRatio")
        .await?
        .as_f64()
        .unwrap_or_default();
    let state = one.pane.state().zoom;
    rig.check(
        "the zoom belongs to the pane and outlives the page",
        (after / before - 1.5).abs() < 0.01 && (state - 1.5).abs() < 0.01,
        format!("{before} to {after}, state {state}"),
    );
    one.pane.set_zoom(1.0).await?;

    one.pane.set_muted(true).await?;
    one.pane.set_user_agent("PaneCheck/1.0").await?;
    let agent = body_of(rig, one, "/agent").await?;
    rig.check("the user agent", agent == "PaneCheck/1.0", &agent);
    one.pane.window_moved().await?;
    Ok(())
}

/// The grey over a page that an agent drives. Only Windows has it, and an agent never sees it.
async fn tinted(rig: &Rig, one: &Tab) -> Outcome {
    let grey = [113, 113, 122];
    let tint = |opacity| Tint {
        color: grey,
        opacity,
        fade: Duration::from_millis(100),
    };
    let seen = async || {
        pause(400).await;
        Outcome::Ok(desktop::picture(&rig.window, rig.top)?.at(250, 300))
    };
    let plain = still_picture(&*one.pane, LIMIT).await?;
    one.pane.tint(tint(0.5)).await?;
    let under_it = seen().await?;
    let of_agent = still_picture(&*one.pane, LIMIT).await?;
    one.pane.tint(tint(0.0)).await?;
    let without = seen().await?;
    let expected = if cfg!(windows) {
        std::array::from_fn(|part| u8::midpoint(BLUE[part], grey[part]))
    } else {
        BLUE
    };
    let is_near = |(one, other): (u8, u8)| one.abs_diff(other) <= 2;
    rig.check(
        "a color lies over the page and goes again, and no picture for an agent has it",
        under_it.into_iter().zip(expected).all(is_near) && without == BLUE && of_agent == plain,
        format!("{under_it:?} {without:?}"),
    );
    Ok(())
}

async fn still(rig: &Rig, one: &Tab) -> Outcome {
    one.go(&rig.pages.here("/blue")).await?;
    let ((picture, hidden), swap) = timed(async {
        (
            still_picture(&*one.pane, LIMIT).await,
            one.pane.hide().await,
        )
    })
    .await;
    hidden?;
    let size = picture?.len();
    pause(200).await;
    let under = desktop::picture(&rig.window, rig.top)?.at(250, 300);
    let before = one.eval("ticks").await?.as_i64();
    pause(500).await;
    let after = one.eval("ticks").await?.as_i64();
    let (again, hidden_picture) = timed(still_picture(&*one.pane, LIMIT)).await;
    rig.check(
        "a hidden pane shows the app, keeps running and still gives a picture",
        under == GREEN && after > before && again.is_ok(),
        format!("{under:?}, frames {before:?} to {after:?}"),
    );
    rig.note(
        "milliseconds for picture and hide, and for a picture while hidden",
        format!("{swap:.0} and {hidden_picture:.0}, {size} characters"),
    );
    one.pane.show().await?;
    pause(200).await;
    let shown = desktop::picture(&rig.window, rig.top)?.at(250, 300);
    rig.check("and it comes back", shown == BLUE, format!("{shown:?}"));
    tinted(rig, one).await?;
    one.eval("document.body.style.height = '3000px', 1").await?;
    let width = "document.documentElement.clientWidth";
    let before = one.eval(width).await?;
    let past = json!({ "format": "png", "captureBeyondViewport": true });
    one.pane.send(None, "Page.captureScreenshot", past).await?;
    let after = one.eval(width).await?;
    one.eval("document.body.style.height = '', 1").await?;
    rig.check(
        "a picture past the viewport leaves the scroll bar",
        before == after,
        format!("{before} and {after}"),
    );
    let mut times = Vec::new();
    for _ in 0..50 {
        let (answer, milliseconds) = timed(one.eval("1")).await;
        answer?;
        times.push(milliseconds);
    }
    times.sort_by(f64::total_cmp);
    rig.note(
        "milliseconds for one command, middle and slowest of 50",
        format!("{:.1} and {:.1}", times[25], times[49]),
    );
    Ok(())
}

async fn second_window(rig: &Rig, one: &Tab) -> Outcome {
    one.eval("window.kept = 'yes'; window.clicks = 0; 1")
        .await?;
    let second = desktop::open_second_window(&rig.window, Rect::new(620, 420, 460, 380))?;
    let place = |window| Place {
        window,
        bounds: Rect::new(0, 0, 400, 300),
        is_shown: true,
    };
    one.pane.move_to(place(second)).await?;
    pause(400).await;
    one.click(60, 35, "left").await?;
    let state = one.eval("[window.kept, window.clicks]").await?;
    let drawn = desktop::picture(&rig.window, second)?.at(250, 200);
    rig.check(
        "a live pane moves to another window",
        state == json!(["yes", 1]) && drawn == BLUE,
        format!("{state} {drawn:?}"),
    );
    one.pane
        .move_to(Place {
            window: rig.top,
            bounds: LEFT,
            is_shown: true,
        })
        .await?;
    pause(200).await;
    let back = desktop::picture(&rig.window, rig.top)?.at(250, 300);
    rig.check(
        "and back",
        one.eval("window.kept").await? == "yes" && back == BLUE,
        format!("{back:?}"),
    );

    // A window that goes takes its panes with it, and they say so.
    let lost = rig.open(&jar(3), LEFT, "/green").await?;
    lost.pane.move_to(place(second)).await?;
    let waiting = lost.send_and_wait_for_ever();
    pause(100).await;
    desktop::close_second_window(&rig.window, second)?;
    let answer = tokio::time::timeout(LIMIT, waiting).await??;
    rig.check(
        "a pane closes with its window",
        answer == Err(PaneError::Closed) && lost.pane.state().is_closed,
        format!("{answer:?}"),
    );
    Ok(())
}

/// The spinner stops however a navigation ends, and only then.
async fn loading(rig: &Rig, one: &Tab) -> Outcome {
    one.go(&rig.pages.here("/green")).await?;
    let refused = one.go(&rig.pages.here("/to-app")).await;
    rig.check(
        "a redirect the app refuses stops the loading",
        refused.is_err() && !one.pane.state().is_loading,
        format!("{refused:?}"),
    );

    let slow = rig.pages.here("/slow");
    let from = one.client.heard();
    one.pane.navigate(&slow).await?;
    let has_started = |event: &PaneEvent| matches!(event, PaneEvent::NavigationStarted { .. });
    one.client.wait(from, LIMIT, has_started).await;
    let was_loading = one.pane.state().is_loading;
    one.pane.stop().await?;
    let stopped = until(SECOND, || (!one.pane.state().is_loading).then_some(())).await;
    rig.check(
        "stop ends the loading",
        was_loading && stopped.is_some(),
        format!("{:?}", &lock(&one.client.events)[from..]),
    );

    let from = one.client.heard();
    one.pane.navigate(&slow).await?;
    one.client.wait(from, LIMIT, has_started).await;
    one.pane.navigate(&rig.pages.here("/blue")).await?;
    let won = one
        .client
        .wait(from, LIMIT, |event| {
            matches!(event, PaneEvent::NavigationFinished { error: None, .. })
        })
        .await;
    let events = lock(&one.client.events)[from..].to_vec();
    let mut state = PaneState::default();
    let mut is_right = won.is_some();
    let mut is_newer = false;
    for event in &events {
        state.apply(event);
        is_newer |= matches!(event, PaneEvent::NavigationStarted { url } if url.ends_with("/blue"));
        let has_won = matches!(event, PaneEvent::NavigationFinished { error: None, .. });
        is_right &= !is_newer || state.is_loading != has_won;
        if has_won {
            break;
        }
    }
    rig.check(
        "a navigation that lost leaves the newer one loading",
        is_right && is_newer,
        format!("{events:?}"),
    );

    let from = one.client.heard();
    one.eval("history.pushState(null, '', '/pushed')").await?;
    let moved = one
        .client
        .wait(from, LIMIT, |event| {
            matches!(event, PaneEvent::AddressChanged { .. })
        })
        .await;
    rig.check(
        "an address a script changes is reported",
        moved.is_some() && one.pane.state().url.ends_with("/pushed"),
        format!("{moved:?}"),
    );
    Ok(())
}

/// What a page asks, and what the browser would ask the user by itself.
async fn questions(rig: &Rig) -> Outcome {
    let client = Watcher {
        accepts_dialogs: true,
        ..Watcher::default()
    };
    let two = &rig.create_with(&jar(2), RIGHT, client).await?;
    // Of its own, because it ends on a page that will not let go.
    let one = &rig.create(&jar(1), LOW).await?;
    let refused = one.go(&rig.pages.here("/private")).await;
    let has_loaded =
        |event: &PaneEvent| matches!(event, PaneEvent::NavigationFinished { error: None, .. });
    one.client.wait(0, LIMIT, has_loaded).await;
    let title = one.eval("document.title").await?;
    rig.check(
        "a page that wants a password opens no box",
        refused.is_err() && title == "private" && !one.pane.state().is_loading,
        format!("{refused:?}, {title} {:?}", lock(&one.client.events)),
    );

    for (tab, leaves) in [(one, false), (two, true)] {
        tab.go(&rig.pages.here("/leave")).await?;
        // The browser asks only on a page the user has touched.
        // A page that was just loaded can miss a click.
        for _ in 0..20 {
            tab.click(200, 200, "left").await?;
            let code = json!({"expression": "navigator.userActivation.hasBeenActive"});
            let answer = tab.send(None, "Runtime.evaluate", code).await?;
            if answer["result"]["value"] == true {
                break;
            }
            pause(50).await;
        }
        lock(&tab.client.dialogs).clear();
        // Staying is no navigation, so nothing says that it ended.
        let left = tab.go_within(&rig.pages.here("/green"), SECOND * 2).await;
        let asked: Vec<_> = lock(&tab.client.dialogs)
            .iter()
            .map(|dialog| dialog.kind)
            .collect();
        let title = tab.eval("document.title").await?;
        rig.check(
            "the app decides whether a page may be left",
            asked == [DialogKind::BeforeUnload]
                && left.is_ok() == leaves
                && title == if leaves { "green" } else { "leave" }
                && !tab.pane.state().is_loading,
            format!("{asked:?} {left:?} {title}"),
        );
    }

    let client = Watcher {
        allows_permissions: true,
        ..Watcher::default()
    };
    let allowed = rig.create_with(&jar(1), LOW, client).await?;
    allowed.go(&rig.pages.here("/green")).await?;
    let answer = allowed.eval("Notification.requestPermission()").await?;
    rig.check(
        "a permission the app allows is granted",
        answer == "granted"
            && lock(&allowed.client.permissions)
                .first()
                .is_some_and(|request| request.kind == PermissionKind::Notifications),
        &answer,
    );
    let capture =
        "navigator.mediaDevices.getDisplayMedia().then(() => 'captured', error => error.name)";
    let answer = allowed.eval(capture).await?;
    rig.check(
        "a page that wants the screen opens no picker",
        answer
            .as_str()
            .is_some_and(|answer| answer.ends_with("Error")),
        &answer,
    );

    let deep = allowed
        .eval("let value = []; for (let i = 0; i < 150; i++) value = [value]; value")
        .await;
    rig.check(
        "a deep value is read",
        deep.is_ok(),
        format!("{:?}", deep.err()),
    );
    let bare = allowed
        .send(None, "Page.enable", serde_json::Value::Null)
        .await;
    rig.check(
        "a command needs no parameters",
        bare.is_ok(),
        format!("{bare:?}"),
    );
    Ok(())
}

async fn start_values(rig: &Rig) -> Outcome {
    let client = Arc::new(Watcher::default());
    client.keeps_popups.store(true, Ordering::SeqCst);
    let setup = rig.setup(LOW, &client);
    let scripts = ["window.order = ['first']", "window.order.push('second')"].map(str::to_owned);
    let setup = PaneSetup {
        place: Place {
            is_shown: false,
            ..setup.place
        },
        user_agent: Some("PaneCheck/2.0".to_owned()),
        start_scripts: scripts.to_vec(),
        shows_dialogs: false,
        ..setup
    };
    let created = rig
        .panes
        .create(&ProfileName::from_jar(&jar(1))?, setup.clone());
    let pane = tokio::time::timeout(LIMIT, created).await??;
    let tab = Tab { pane, client };
    let agent = body_of(rig, &tab, "/agent").await?;
    let order = tab.eval("window.order").await?;
    tab.go(&rig.pages.here("/blue")).await?;
    pause(200).await;
    let under = desktop::picture(&rig.window, rig.top)?.at(200, 500);
    tab.pane.show().await?;
    pause(200).await;
    let shown = desktop::picture(&rig.window, rig.top)?.at(200, 500);
    rig.check(
        "a pane starts with its user agent and scripts, and hidden",
        agent == "PaneCheck/2.0"
            && order == json!(["first", "second"])
            && [under, shown] == [GREEN, BLUE],
        format!("{agent} {order} {under:?} {shown:?}"),
    );

    drop(tab.pane.send(
        None,
        "Runtime.evaluate",
        evaluate("window.open('/agent'); 1"),
    ));
    let request = until(LIMIT, || lock(&tab.client.popups).pop())
        .await
        .ok_or("no popup")?;
    let client = Arc::new(Watcher::default());
    let setup = PaneSetup {
        client: Arc::<Watcher>::clone(&client),
        ..setup
    };
    let pane = tokio::time::timeout(LIMIT, request.open(setup)).await??;
    let popup = Tab { pane, client };
    popup.loaded(0, LIMIT).await?;
    let has = popup
        .eval("[window.order, document.body.textContent]")
        .await?;
    rig.check(
        "and so does a popup, from its first page on",
        has == json!([["first", "second"], "PaneCheck/2.0"]),
        &has,
    );

    // A request the app keeps for longer than the page that asked.
    drop(tab.pane.send(
        None,
        "Runtime.evaluate",
        evaluate("window.open('/green'); 1"),
    ));
    let late = until(LIMIT, || lock(&tab.client.popups).pop())
        .await
        .ok_or("no popup")?;
    let mut events = tab.pane.events(&["Page.loadEventFired"]).await?;
    tab.pane.close().await?;
    let opened = tokio::time::timeout(LIMIT, late.open(rig.setup(LOW, &Arc::default()))).await?;
    rig.check(
        "a popup goes with the page that asked",
        opened.err() == Some(PaneError::Closed),
        "",
    );
    let ended = tokio::time::timeout(LIMIT, async { while events.recv().await.is_some() {} }).await;
    rig.check("events end with their pane", ended.is_ok(), "");
    Ok(())
}

const CLICK_FILE: &str = "{ const link = document.createElement('a'); link.href = '/file'; document.body.append(link); link.click(); link.remove() } 1";

async fn refused_downloads(rig: &Rig, one: &Tab) -> Outcome {
    let client = Watcher {
        downloads_to: Some("not-a-whole-path".into()),
        ..Watcher::default()
    };
    let bad_path = rig.create_with(&jar(1), LOW, client).await?;
    for (tab, why) in [(one, "the app refuses"), (&bad_path, "cannot be saved")] {
        tab.go(&rig.pages.here("/green")).await?;
        let mut events = tab.pane.events(&["Page.downloadProgress"]).await?;
        tab.send(None, "Page.enable", json!({})).await?;
        let from = tab.client.heard();
        tab.eval(CLICK_FILE).await?;
        let ended = tokio::time::timeout(LIMIT, async {
            loop {
                let event = events.recv().await?;
                if event.params["state"] != "inProgress" {
                    return Some(event.params["state"].clone());
                }
            }
        })
        .await;
        pause(200).await;
        let told: Vec<_> = lock(&tab.client.events)[from..]
            .iter()
            .filter(|event| matches!(event, PaneEvent::DownloadFinished { .. }))
            .cloned()
            .collect();
        // The app gave the second one a path, so it hears what became of it.
        let is_told = matches!(
            told[..],
            [PaneEvent::DownloadFinished {
                completed: false,
                ..
            }]
        );
        rig.check(
            "a download is canceled",
            matches!(&ended, Ok(Some(state)) if state == "canceled")
                && if tab.client.downloads_to.is_some() {
                    is_told
                } else {
                    told.is_empty()
                },
            format!("{why}: {ended:?} {told:?}"),
        );
    }
    Ok(())
}

async fn download_of_a_closed_pane(rig: &Rig) -> Outcome {
    let folder = rig.folder.join("slow-downloads");
    std::fs::create_dir(&folder)?;
    let client = Watcher {
        downloads_to: Some(folder.clone()),
        ..Watcher::default()
    };
    let tab = rig.create_with(&jar(1), LOW, client).await?;
    tab.go(&rig.pages.here("/green")).await?;
    tab.eval(&CLICK_FILE.replace("/file", "/slow-file")).await?;
    let is_running = |event: &PaneEvent| matches!(event, PaneEvent::DownloadProgress { .. });
    tab.client.wait(0, LIMIT, is_running).await;
    let from = tab.client.heard();
    tab.pane.close().await?;
    // The server sends the rest after 3 s.
    pause(4000).await;
    let told = lock(&tab.client.events)[from..].to_vec();
    let is_saved = folder.join("slow.txt").exists();
    rig.check(
        "a pane that closes cancels its download, and says so",
        matches!(
            told[..],
            [
                PaneEvent::DownloadFinished {
                    completed: false,
                    ..
                },
                PaneEvent::Closed
            ]
        ) && !is_saved,
        format!("{told:?} {is_saved}"),
    );
    Ok(())
}

/// The app may call a pane from inside a callback.
async fn calls_from_a_callback(rig: &Rig) -> Outcome {
    let tab = rig.open(&jar(1), LOW, "/green").await?;
    let pane = Arc::downgrade(&tab.pane);
    *lock(&tab.client.on_event) = Some(Box::new(move |event| {
        if let (PaneEvent::NavigationStarted { .. }, Some(pane)) = (event, pane.upgrade()) {
            drop(pane.close());
        }
    }));
    let from = tab.client.heard();
    tab.pane.navigate(&rig.pages.here("/blue")).await?;
    tab.client
        .wait(from, LIMIT, |event| *event == PaneEvent::Closed)
        .await;
    pause(300).await;
    let state = tab.pane.state();
    let events = lock(&tab.client.events)[from..].to_vec();
    rig.check(
        "a pane closed from its own callback says so last",
        events.last() == Some(&PaneEvent::Closed) && state.is_closed && !state.is_loading,
        format!("{events:?}"),
    );
    Ok(())
}

pub async fn profiles(rig: &Rig) -> Outcome {
    let one = rig.open(&jar(1), LEFT, "/sign-in").await?;
    let two = rig.open(&jar(2), RIGHT, "/sign-in").await?;
    closing(rig, one, two).await
}

async fn closing(rig: &Rig, one: Tab, two: Tab) -> Outcome {
    let waiting = one.send_and_wait_for_ever();
    pause(100).await;
    one.pane.close().await?;
    let answer = tokio::time::timeout(LIMIT, waiting).await??;
    let after = one.pane.send(None, "Page.enable", json!({})).await;
    rig.check(
        "closing answers every waiting command",
        answer == Err(PaneError::Closed) && after == Err(PaneError::Closed),
        "",
    );

    let saved = rig.panes.saved_profiles()?;
    let is_saved =
        |task| ProfileName::from_jar(&jar(task)).is_ok_and(|profile| is_listed(&saved, &profile));
    rig.check(
        "saved profiles are found by their jar names",
        is_saved(1) && is_saved(2) && saved.iter().all(|profile| profile.modified.is_some()),
        format!("{} found", saved.len()),
    );

    let profile = ProfileName::from_jar(&jar(2))?;
    tokio::time::timeout(LIMIT, rig.panes.delete_profile(&profile)).await??;
    rig.check(
        "deleting a profile closes its panes",
        two.pane.state().is_closed,
        "",
    );
    rig.check(
        "a deleted profile is named while the browser runs, but not in the app's own, where its folder goes later",
        is_listed(&rig.panes.saved_profiles()?, &profile) != rig.is_shared(),
        "",
    );
    let again = rig.open(&jar(2), RIGHT, "/cookies").await?;
    let cookies = again.eval("document.body.textContent").await?;
    rig.check(
        "a deleted profile opens again at once, with nothing in it",
        cookies == "",
        &cookies,
    );
    again.pane.close().await?;
    // Every pane is closed now, and the browser may be ending.
    for wait in [0, 3000] {
        pause(wait).await;
        let again = rig.open(&jar(1), LEFT, "/cookies").await?;
        let cookies = again.eval("document.body.textContent").await?;
        rig.check(
            "a pane opens after all were closed, with its cookies",
            cookies == "login=secret",
            format!("after {wait} ms, {cookies}"),
        );
        again.pane.close().await?;
    }
    // The browser may leave some of the folder. With a browser of their own none runs after this, and deleting it
    // again takes the rest. In the app's browser the rest goes at the next start.
    let (ended, milliseconds) = timed(tokio::time::timeout(LIMIT, rig.panes.shut_down())).await;
    ended??;
    rig.note(
        "milliseconds for the panes to close, and for a browser of their own to end",
        format!("{milliseconds:.0}"),
    );
    let left = is_listed(&rig.panes.saved_profiles()?, &profile);
    let (deleted, milliseconds) = timed(rig.panes.delete_profile(&profile)).await;
    rig.check(
        "a deleted profile is gone once the browser has ended",
        (left || rig.is_shared())
            && deleted.is_ok()
            && !is_listed(&rig.panes.saved_profiles()?, &profile),
        format!("{deleted:?} in {milliseconds:.0} ms"),
    );
    let again = rig.open(&jar(2), RIGHT, "/cookies").await?;
    let cookies = again.eval("document.body.textContent").await?;
    rig.check(
        "and opens again, with nothing in it",
        cookies == "",
        &cookies,
    );
    // Still being made when the panes are shut down.
    let late = rig
        .panes
        .create(&profile, rig.setup(LEFT, &Arc::new(Watcher::default())));
    tokio::time::timeout(LIMIT, rig.panes.shut_down()).await??;
    let late = tokio::time::timeout(LIMIT, late).await?.err();
    rig.check(
        "a pane still being made does not outlive the shut down",
        late == Some(PaneError::Closed) && again.pane.state().is_closed,
        format!("{late:?}"),
    );
    tokio::time::timeout(LIMIT, rig.panes.shut_down()).await??;
    rig.check(
        "no process is left to name, but the browser of the app goes on",
        rig.panes.processes().await?.is_empty() != rig.is_shared()
            && desktop::app_eval(&rig.window, "document.title")? == "app",
        "",
    );
    Ok(())
}

fn is_listed(saved: &[SavedProfile], profile: &ProfileName) -> bool {
    saved.iter().any(|saved| saved.name == *profile)
}

/// An agent takes pictures while the owner works in another window that lies over the app.
pub async fn covered(rig: &Rig) -> Outcome {
    let one = rig.create(&jar(1), LEFT).await?;
    one.go(&rig.pages.here("/blue")).await?;
    pause(1000).await;
    let middle_and_slowest = async || -> Outcome<(f64, f64)> {
        let mut times = Vec::new();
        for _ in 0..9 {
            let picture = one
                .pane
                .send(None, "Page.captureScreenshot", json!({ "format": "png" }));
            let (picture, milliseconds) = timed(tokio::time::timeout(LIMIT, picture)).await;
            picture??;
            times.push(milliseconds);
            pause(50).await;
        }
        times.sort_by(f64::total_cmp);
        Ok((times[4], times[8]))
    };
    let seen = middle_and_slowest().await?;
    let over = desktop::open_second_window(&rig.window, Rect::new(0, 0, 1900, 1300))?;
    pause(3000).await;
    let before = one.eval("ticks").await?.as_i64();
    pause(1000).await;
    let after = one.eval("ticks").await?.as_i64();
    let covered = middle_and_slowest().await?;
    desktop::close_second_window(&rig.window, over)?;
    rig.note(
        "milliseconds for a picture, middle and slowest of 9, seen and covered",
        format!("{seen:.0?} and {covered:.0?}, frames in a second covered {before:?} to {after:?}"),
    );
    rig.check(
        "a covered pane gives a picture as soon as one that is seen",
        covered.0 < 100.0,
        "",
    );
    Ok(())
}

/// Calls that do not wait for the one before.
pub async fn overlaps(rig: &Rig) -> Outcome {
    let (five, six) = (
        ProfileName::from_jar(&jar(5))?,
        ProfileName::from_jar(&jar(6))?,
    );
    let start = |profile: &ProfileName| {
        let client = Arc::new(Watcher::default());
        let created = rig.panes.create(profile, rig.setup(LEFT, &client));
        async move {
            let pane = tokio::time::timeout(LIMIT, created)
                .await
                .map_err(|_| "a pane never answered")?;
            Outcome::Ok(pane.map(|pane| Tab { pane, client }))
        }
    };

    let (first, down, second) = (start(&five), rig.panes.shut_down(), start(&six));
    let first = first.await?.err();
    let down = tokio::time::timeout(LIMIT, down)
        .await
        .map_err(|_| "the shut down never answered")?;
    let second = second.await?;
    rig.check(
        "a pane asked for after a shut down opens, and the one before does not",
        first == Some(PaneError::Closed) && down.is_ok() && second.is_ok(),
        format!("{first:?} {down:?} {:?}", second.as_ref().err()),
    );
    let second = second?;
    second.go(&rig.pages.here("/sign-in")).await?;

    // The browser runs, so this delete clears.
    let (first, deleted, again) = (start(&five), rig.panes.delete_profile(&five), start(&five));
    let first = first.await?.err();
    let deleted = tokio::time::timeout(LIMIT, deleted).await?;
    let again = again.await??;
    rig.check(
        "a delete closes the pane being made, and the next one opens",
        first == Some(PaneError::Closed) && deleted.is_ok(),
        format!("{first:?} {deleted:?}"),
    );
    again.go(&rig.pages.here("/sign-in")).await?;
    pause(500).await;
    let kept = body_of(rig, &again, "/cookies").await?;
    rig.check("and keeps what it saves", kept == "login=secret", &kept);

    again.pane.close().await?;
    second.pane.close().await?;
    pause(3000).await;
    let deleted = tokio::time::timeout(LIMIT, rig.panes.delete_profile(&six)).await?;
    let processes = rig.panes.processes().await?.len();
    rig.check(
        "a delete takes the folder when the browser ended by itself, and starts none",
        deleted.is_ok()
            && !is_listed(&rig.panes.saved_profiles()?, &six)
            && (processes == 0 || rig.is_shared()),
        format!("{deleted:?}, {processes} processes"),
    );

    // No browser runs, so this delete takes the folder, and the pane waits for it.
    let (deleted, again) = (rig.panes.delete_profile(&five), start(&five));
    let deleted = tokio::time::timeout(LIMIT, deleted).await?;
    let again = again.await??;
    let cookies = body_of(rig, &again, "/cookies").await?;
    rig.check(
        "a pane asked for during a delete opens with nothing in it",
        deleted.is_ok() && cookies.is_empty(),
        format!("{deleted:?} {cookies:?}"),
    );

    let (down, deleted) = (rig.panes.shut_down(), rig.panes.delete_profile(&five));
    let (down, deleted) = (
        tokio::time::timeout(LIMIT, down).await?,
        tokio::time::timeout(LIMIT, deleted).await?,
    );
    let processes = rig.panes.processes().await?.len();
    rig.check(
        "a delete right after a shut down waits for the browser, and takes the folder",
        down.is_ok()
            && deleted.is_ok()
            && !is_listed(&rig.panes.saved_profiles()?, &five)
            && (processes == 0 || rig.is_shared()),
        format!("{down:?} {deleted:?}, {processes} processes"),
    );
    Ok(())
}

pub async fn hang(rig: &Rig) -> Outcome {
    let one = rig.open(&jar(1), LEFT, "/green").await?;
    let two = rig.open(&jar(2), RIGHT, "/blue").await?;
    // No DevTools command goes to this one.
    let untouched = rig
        .open(&jar(3), Rect::new(60, 380, 400, 200), "/loop")
        .await?;
    let loop_for_ever = "setTimeout(() => { for (;;) {} }, 0); 1";
    one.eval(loop_for_ever).await?;
    pause(200).await;
    let stuck = one.send_and_wait_for_ever();

    untouched.pane.focus().await?;
    pause(700).await;
    desktop::press_in(desktop::keyboard_holder(rig.top), 0x41, 0x1E);
    drop(one.pane.send(
        None,
        "Input.dispatchMouseEvent",
        json!({"type": "mousePressed", "x": 60, "y": 35, "button": "left", "clickCount": 1}),
    ));
    let pressed = std::time::Instant::now();

    let mut slowest: (f64, f64) = (0.0, 0.0);
    for _ in 0..50 {
        let (answer, milliseconds) = timed(two.eval("1")).await;
        answer?;
        slowest.0 = slowest.0.max(milliseconds);
        let (answer, milliseconds) = timed(async { desktop::app_eval(&rig.window, "1") }).await;
        answer?;
        slowest.1 = slowest.1.max(milliseconds);
    }
    rig.check(
        "the other pane and the app keep answering",
        slowest.0 < 500.0 && slowest.1 < 500.0,
        format!("slowest {:.0} and {:.0} ms", slowest.0, slowest.1),
    );
    let picture = still_picture(&*one.pane, SECOND).await;
    rig.check(
        "a picture of a page that hangs gives up",
        picture == Err(PaneError::NoAnswer { limit: SECOND }),
        "",
    );

    let pane = &one.pane;
    let calls = [
        ("cut", pane.cut(vec![Rect::new(100, 100, 50, 50)])),
        ("place", pane.place(Rect::new(70, 70, 300, 200))),
        ("hide", pane.hide()),
        ("show", pane.show()),
        ("raise", pane.raise()),
        (
            "move",
            pane.move_to(Place {
                window: rig.top,
                bounds: LEFT,
                is_shown: true,
            }),
        ),
        ("zoom", pane.set_zoom(1.25)),
        ("mute", pane.set_muted(true)),
        ("stop", pane.stop()),
    ];
    for (name, call) in calls {
        let (answer, milliseconds) = timed(tokio::time::timeout(LIMIT, call)).await;
        rig.check(
            "works on a page that hangs",
            matches!(answer, Ok(Ok(()))) && milliseconds < 500.0,
            format!("{name} in {milliseconds:.1} ms"),
        );
    }
    let is_hang = |event: &PaneEvent| matches!(event, PaneEvent::ProcessFailed(failure) if failure.reason == ProcessFailureReason::Unresponsive);
    let noticed = untouched
        .client
        .wait(0, Duration::from_secs(40), is_hang)
        .await;
    rig.check(
        "the browser reports a page that hangs, when no DevTools command went to it",
        noticed.is_some(),
        format!("{noticed:?} after {:.1} s", pressed.elapsed().as_secs_f64()),
    );
    let driven = one.client.wait(0, Duration::from_secs(10), is_hang).await;
    rig.note(
        "and one an agent drives",
        if driven.is_some() {
            "reported too"
        } else {
            "not reported"
        },
    );
    untouched.pane.close().await?;

    let (ended, milliseconds) =
        timed(one.send(None, "Runtime.terminateExecution", json!({}))).await;
    pause(300).await;
    let alive = one.eval("1").await;
    rig.check(
        "the loop can be ended, and the page answers again",
        alive.is_ok(),
        format!("{ended:?} in {milliseconds:.1} ms, then {alive:?}"),
    );
    rig.note(
        "the command that waited",
        if stuck.is_finished() {
            "answered"
        } else {
            "still waits"
        },
    );

    one.eval(loop_for_ever).await?;
    pause(200).await;
    let (left, milliseconds) = timed(one.go_within(&rig.pages.other_site("/blue"), LIMIT)).await;
    rig.check(
        "a page that hangs can be left for another site",
        left.is_ok() && one.eval("1").await? == 1,
        format!("in {milliseconds:.0} ms"),
    );
    one.eval(loop_for_ever).await?;
    pause(200).await;
    let from = one.client.heard();
    one.pane.navigate(&rig.pages.other_site("/green")).await?;
    let stays = one.loaded(from, Duration::from_secs(5)).await;
    one.send(None, "Runtime.terminateExecution", json!({}))
        .await?;
    let left = one.loaded(from, LIMIT).await;
    rig.check(
        "within its own site it leaves once the loop is ended",
        stays.is_err() && left.is_ok() && one.eval("document.title").await? == "green",
        format!("{stays:?}, then {left:?}"),
    );

    one.eval(loop_for_ever).await?;
    pause(200).await;
    let waiting = one.send_and_wait_for_ever();
    pause(100).await;
    let (closed, milliseconds) = timed(one.pane.close()).await;
    let answer = tokio::time::timeout(LIMIT, waiting).await??;
    rig.check(
        "a page that hangs closes",
        closed.is_ok() && milliseconds < 500.0 && answer == Err(PaneError::Closed),
        format!("{milliseconds:.1} ms, {answer:?}"),
    );
    let again = rig.open(&jar(1), LEFT, "/green").await?;
    rig.check("its profile opens again", again.eval("1").await? == 1, "");
    Ok(())
}

/// Chromium starts the process for the graphics again and tells nobody, so the app watches it by itself.
#[cfg(windows)]
async fn crashed_graphics(rig: &Rig, pane: &Tab) -> Outcome {
    let heard = Arc::<std::sync::Mutex<Vec<_>>>::default();
    let page = kangentic_app_window::page(rig.window.label()).ok_or("the window has no page")?;
    let hears = Arc::clone(&heard);
    page.on_failure(move |failure| lock(&hears).push(failure));
    let graphics = async || -> Outcome<Option<u32>> {
        let all = rig.panes.processes().await?;
        let found = all.iter().find(|one| one.kind == ProcessKind::Gpu);
        Ok(found.map(|one| one.id))
    };
    let first = graphics()
        .await?
        .ok_or("the browser has no process for the graphics")?;
    desktop::crash(first)?;
    let told = until(LIMIT, || lock(&heard).first().cloned()).await;
    rig.check(
        "the app hears that the graphics process crashed",
        told.as_ref().is_some_and(|failure| {
            failure.kind == ProcessKind::Gpu
                && failure.reason == ProcessFailureReason::Crashed
                && failure.exit_code == Some(0xC000_0005_u32.cast_signed())
        }),
        format!("{told:?}"),
    );
    let drawn = still_picture(&*pane.pane, LIMIT).await;
    let next = graphics().await?;
    rig.check(
        "another one comes, and the pages go on",
        drawn.is_ok()
            && next.is_some_and(|next| next != first)
            && pane.eval("1").await? == 1
            && desktop::app_eval(&rig.window, "1")? == 1
            && !pane.pane.state().is_crashed,
        format!("{first} and then {next:?}, {:?}", drawn.err()),
    );
    Ok(())
}

pub async fn crash(rig: &Rig) -> Outcome {
    let client = Watcher {
        opens_any_address: true,
        ..Watcher::default()
    };
    let one = rig.create_with(&jar(1), LEFT, client).await?;
    let two = rig.create(&jar(2), RIGHT).await?;
    for tab in [&one, &two] {
        tab.go(&rig.pages.here("/sign-in")).await?;
    }

    let waiting = one.send_and_wait_for_ever();
    pause(100).await;
    let from = one.client.heard();
    drop(one.pane.send(None, "Page.crash", json!({})));
    let is_page = |event: &PaneEvent| matches!(event, PaneEvent::ProcessFailed(failure) if failure.kind == ProcessKind::Page);
    let event = one.client.wait(from, LIMIT, is_page).await;
    let answer = tokio::time::timeout(LIMIT, waiting).await??;
    rig.check(
        "a crashed page says so and answers what waited",
        event.is_some() && answer == Err(PaneError::PageCrashed) && one.pane.state().is_crashed,
        format!("{event:?} {answer:?}"),
    );
    let late = one.eval("1").await;
    rig.note("a command to the crashed page", format!("{late:?}"));
    one.pane.place(Rect::new(70, 70, 300, 200)).await?;
    one.pane.place(LEFT).await?;
    rig.check(
        "the other pane and the app live on",
        two.eval("1").await? == 1 && desktop::app_eval(&rig.window, "1")? == 1,
        "",
    );
    let from = one.client.heard();
    let (reloaded, milliseconds) = timed(async {
        one.pane.reload().await?;
        one.loaded(from, LIMIT).await
    })
    .await;
    rig.check(
        "reload brings the page back",
        reloaded.is_ok()
            && !one.pane.state().is_crashed
            && one.eval("document.title").await? == "signed in",
        format!("{milliseconds:.0} ms"),
    );

    #[cfg(windows)]
    crashed_graphics(rig, &one).await?;

    // The browser writes cookies to disk about every 30 seconds.
    pause(35_000).await;
    two.go(&rig.pages.here("/sign-in-late")).await?;
    // Create a pane from inside the callback that says the browser ended.
    let (sender, mut created) = tokio::sync::mpsc::unbounded_channel();
    let (panes, setup) = (Arc::clone(&rig.panes), rig.setup(LOW, &Arc::default()));
    let profile = ProfileName::from_jar(&jar(3))?;
    *lock(&two.client.on_event) = Some(Box::new(move |event| {
        if matches!(event, PaneEvent::ProcessFailed(failure) if failure.kind == ProcessKind::Browser)
        {
            let _ = sender.send(panes.create(&profile, setup.clone()));
        }
    }));
    let waiting = [one.send_and_wait_for_ever(), two.send_and_wait_for_ever()];
    pause(100).await;
    let from = [one.client.heard(), two.client.heard()];
    let asked = one
        .pane
        .navigate("chrome://inducebrowsercrashforrealz")
        .await;
    let mut heard = Vec::new();
    for (tab, from) in [&one, &two].into_iter().zip(from) {
        let is_browser = |event: &PaneEvent| matches!(event, PaneEvent::ProcessFailed(failure) if failure.kind == ProcessKind::Browser);
        heard.push(tab.client.wait(from, LIMIT, is_browser).await.is_some());
        heard.push(
            tab.client
                .wait(from, LIMIT, |event| *event == PaneEvent::Closed)
                .await
                .is_some(),
        );
        heard.push(tab.pane.state().is_closed);
    }
    rig.check(
        "a crashed browser closes every pane, and each says so",
        heard == [true; 6],
        format!("{asked:?} {heard:?}"),
    );
    for waiting in waiting {
        let answer = tokio::time::timeout(LIMIT, waiting).await??;
        rig.check(
            "what waited is answered",
            answer == Err(PaneError::BrowserCrashed),
            format!("{answer:?}"),
        );
    }
    if rig.is_shared() {
        // As in the original. The app ends then (`window/crashes.rs` of `crates/app`), and its agents go on.
        let page = desktop::app_eval(&rig.window, "document.title");
        rig.check(
            "the app's own page is gone with it",
            page.as_ref().ok().is_none_or(|title| title != "app"),
            format!("{page:?}"),
        );
        return Ok(());
    }
    let from_callback = created.recv().await.ok_or("no pane was asked for")?;
    let from_callback = tokio::time::timeout(LIMIT, from_callback).await?;
    rig.check(
        "a pane asked for inside the callback opens",
        from_callback.is_ok(),
        format!("{:?}", from_callback.as_ref().err()),
    );
    rig.check(
        "the app's own page lives on",
        desktop::app_eval(&rig.window, "document.title")? == "app",
        "",
    );
    let (again, milliseconds) = timed(rig.open(&jar(2), RIGHT, "/cookies")).await;
    let again = again?;
    let cookies = again.eval("document.body.textContent").await?;
    rig.check(
        "a new pane opens at once, signed in",
        cookies
            .as_str()
            .is_some_and(|text| text.contains("login=secret")),
        format!("{milliseconds:.0} ms, {cookies}"),
    );
    let other = rig.open(&jar(1), LEFT, "/cookies").await?;
    let cookies = other.eval("document.body.textContent").await?;
    rig.check("and so does the other", cookies == "login=secret", &cookies);
    // The closed panes' handles go last, and must not touch the new browser.
    drop((one, two));
    pause(500).await;
    rig.check(
        "the new panes stay",
        again.eval("1").await? == 1 && other.eval("1").await? == 1,
        "",
    );
    Ok(())
}
