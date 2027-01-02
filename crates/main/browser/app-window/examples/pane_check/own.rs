//! What this browser has to answer beyond the other modes, and where one of their checks expects something else.

use std::cell::Cell;
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpListener};
use std::sync::{Arc, Mutex};
use std::thread;

use kangentic_browser_pane::{
    NavigationError, Pane, PaneClient, PaneError, PaneEvent, PaneSetup, PermissionKind,
    PopupRequest, ProfileName, Rect, Reply, still_picture,
};
use kangentic_browser_sessions::pane::side_buttons::{PageInput, hear_page_input};
use serde_json::{Value, json};

use crate::rig::{LIMIT, Outcome, Rig, Tab, Watcher, evaluate, lock, pause, timed};

/// The checks of the other modes that this browser answers in its own way. The first has a check in this file for what it does.
/// For the others the second text says it.
pub const DIFFERS: &[(&str, &str)] = &[
    (
        "a page that wants a password opens no box",
        "the server's own page loads at once, as in Electron",
    ),
    #[cfg(target_os = "macos")]
    (
        "a box for the person waits, and the app is not asked",
        "this engine shows no box of its own, so the app answers for a popup too",
    ),
    (
        "Tab goes into the page at its first control",
        "the page has the keyboard where it had it last",
    ),
    (
        "Shift+Tab goes into the page at its last control",
        "the page has the keyboard where it had it last",
    ),
    #[cfg(target_os = "macos")]
    (
        "a deleted profile is gone once the browser has ended",
        STAYS,
    ),
    #[cfg(target_os = "macos")]
    (
        "a delete takes the folder when the browser ended by itself, and starts none",
        STAYS,
    ),
    #[cfg(target_os = "macos")]
    (
        "a delete right after a shut down waits for the browser, and takes the folder",
        STAYS,
    ),
];
#[cfg(target_os = "macos")]
const STAYS: &str = "Chromium stays in the app on macOS and may hold the folder, so the profile is emptied and still listed";

pub async fn run(rig: &Rig) -> Outcome {
    let one = rig
        .open("kng-one", Rect::new(20, 60, 400, 300), "/green")
        .await?;
    every_command(rig, &one).await?;
    frame_of_another_site(rig).await?;
    never_shown(rig).await?;
    key_of_an_agent(rig).await?;
    leaves_a_loop(rig).await?;
    password(rig).await?;
    permissions(rig).await?;
    first_page_has_none_before_it(rig).await?;
    half_a_page(rig).await?;
    popup_with_a_setup(rig).await?;
    zoom(rig).await?;
    cookie_with_no_end(rig, &one).await?;
    deep_value(rig, &one).await?;
    formats(rig, &one).await?;
    one_user_agent(rig, &one).await?;
    hears_the_person(rig).await?;
    let (ended, milliseconds) = timed(tokio::time::timeout(LIMIT, rig.panes.shut_down())).await;
    // The helper waits 5 s for a page that never lets go.
    rig.check(
        "every page lets go when the browser ends",
        matches!(ended, Ok(Ok(()))) && milliseconds < 5000.0,
        format!("{ended:?} in {milliseconds:.0} ms"),
    );
    ends_before_the_page_is_there(rig).await
}

/// A site that sees two user agents from one browser takes it for a machine. So nothing may set one for a page alone, which its
/// workers would not have.
async fn one_user_agent(rig: &Rig, tab: &Tab) -> Outcome {
    tab.go(&rig.pages.here("/green")).await?;
    let code = "(async () => {
        const answer = (send) => new Promise((done) => {
            const { port1, port2 } = new MessageChannel();
            port1.onmessage = (event) => done(event.data);
            send(port2);
        });
        const page = [navigator.userAgent, await (await fetch('/agent')).text()];
        const dedicated = await answer((port) => new Worker('/worker.js').postMessage('', [port]));
        const shared = await new Promise((done) => {
            new SharedWorker('/worker.js').port.onmessage = (event) => done(event.data);
        });
        await navigator.serviceWorker.register('/worker.js');
        const { active } = await navigator.serviceWorker.ready;
        const service = await answer((port) => active.postMessage('', [port]));
        return [...page, ...dedicated, ...shared, ...service];
    })()";
    let told = tab.eval(code).await?;
    let agents = told.as_array().cloned().unwrap_or_default();
    rig.check(
        "a page and its workers have one user agent",
        agents.len() == 11
            && agents.iter().all(|agent| {
                *agent == agents[0]
                    && agent
                        .as_str()
                        .is_some_and(|agent| agent.contains("Chrome/"))
            }),
        told,
    );
    Ok(())
}

/// A press and a key in the page give it back to the person. What an agent's look switched on and off again must not end that.
async fn hears_the_person(rig: &Rig) -> Outcome {
    let tab = rig
        .create("kng-pressed", Rect::new(20, 60, 400, 300))
        .await?;
    let heard = Arc::new(Mutex::new(0));
    let count = Arc::clone(&heard);
    tokio::spawn(hear_page_input(&tab.pane, move |input| {
        if input == PageInput::Any {
            *lock(&count) += 1;
        }
        true
    }));
    let press = async |x: i32, y: i32| -> Outcome<i32> {
        *lock(&heard) = 0;
        tab.click(x, y, "left").await?;
        pause(200).await;
        Ok(*lock(&heard))
    };
    tab.go(&rig.pages.here("/green")).await?;
    let alone = press(40, 30).await?;
    tab.send(None, "Runtime.enable", json!({})).await?;
    tab.go(&rig.pages.here("/blue")).await?;
    let with_an_agent = press(40, 30).await?;
    tab.send(None, "Runtime.disable", json!({})).await?;
    let after_it = press(40, 30).await?;
    let from = tab.client.heard();
    tab.pane.reload().await?;
    tab.loaded(from, LIMIT).await?;
    let reloaded = press(40, 30).await?;
    let from = tab.client.heard();
    tab.pane.go_back().await?;
    tab.loaded(from, LIMIT).await?;
    let back = press(40, 30).await?;
    tab.eval("document.body.innerHTML = '<iframe src=/green style=\"width:200px;height:100px;border:0\">'")
        .await?;
    pause(500).await;
    let in_a_frame = press(40, 30).await?;
    // As an editor makes its field: a frame without an address, which the page fills itself.
    tab.eval(
        "document.body.innerHTML = '<iframe style=\"width:200px;height:100px;border:0\"></iframe>';
         document.querySelector('iframe').contentDocument.body.textContent = 'text';",
    )
    .await?;
    pause(500).await;
    let in_a_filled_frame = press(40, 30).await?;
    // Or writes, which takes every listener off the document.
    tab.eval(
        "{
           const written = document.querySelector('iframe').contentDocument;
           written.open();
           written.write('<body style=\"margin:0;height:100px\">text</body>');
           written.close();
         }",
    )
    .await?;
    pause(500).await;
    let in_a_written_frame = press(40, 30).await?;
    let heard_in = [
        alone,
        with_an_agent,
        after_it,
        reloaded,
        back,
        in_a_frame,
        in_a_filled_frame,
        in_a_written_frame,
    ];
    rig.check(
        "a press is heard once in every document, before an agent, with one and after it",
        heard_in == [1; 8],
        format!("{heard_in:?}"),
    );
    *lock(&heard) = 0;
    tab.eval(
        "for (const name of ['pointerdown', 'mousedown', 'keydown']) dispatchEvent(new Event(name));
         document.body.dispatchEvent(new KeyboardEvent('keydown', { key: 'a', bubbles: true }));",
    )
    .await?;
    pause(200).await;
    let made_up = *lock(&heard);
    rig.check(
        "a press that the page made up is not heard",
        made_up == 0,
        made_up,
    );
    let key = json!({ "type": "rawKeyDown", "key": "Shift", "code": "ShiftLeft", "windowsVirtualKeyCode": 16 });
    tab.send(None, "Input.dispatchKeyEvent", key.clone())
        .await?;
    let mut held = key;
    held["autoRepeat"] = json!(true);
    for _ in 0..5 {
        tab.send(None, "Input.dispatchKeyEvent", held.clone())
            .await?;
    }
    pause(200).await;
    let while_held = *lock(&heard);
    rig.check(
        "a key that stays down is not heard with each repeat",
        while_held == 1,
        while_held,
    );
    tab.go(&rig.pages.here("/holder")).await?;
    pause(500).await;
    rig.note(
        "presses heard in a frame of another site",
        press(110, 85).await?,
    );
    Ok(())
}

/// Every command `browser-cdp` and `browser-sessions` send, in an order in which each can work.
async fn every_command(rig: &Rig, tab: &Tab) -> Outcome {
    let mut failed = Vec::new();
    let count = Cell::new(0);
    let mut call = async |method: &str, params: Value| -> Value {
        count.set(count.get() + 1);
        match tokio::time::timeout(LIMIT, tab.pane.send(None, method, params)).await {
            Ok(Ok(answer)) => answer,
            other => {
                failed.push(format!("{method}: {other:?}"));
                Value::Null
            }
        }
    };
    for method in [
        "Page.enable",
        "DOM.enable",
        "CSS.enable",
        "Network.enable",
        "Console.enable",
    ] {
        call(method, json!({})).await;
    }
    call("WebAuthn.enable", json!({})).await;
    let key = json!({"options": {"protocol": "ctap2", "transport": "internal"}});
    call("WebAuthn.addVirtualAuthenticator", key).await;
    call("WebAuthn.disable", json!({})).await;
    call(
        "Emulation.setFocusEmulationEnabled",
        json!({"enabled": true}),
    )
    .await;
    let size = json!({"width": 800, "height": 600, "deviceScaleFactor": 1, "mobile": false});
    call("Emulation.setDeviceMetricsOverride", size).await;
    call("Page.getLayoutMetrics", json!({})).await;
    call("Emulation.clearDeviceMetricsOverride", json!({})).await;
    call("Emulation.setCPUThrottlingRate", json!({"rate": 1})).await;
    let document = call("DOM.getDocument", json!({})).await;
    let root = document["root"]["nodeId"].clone();
    let field = call(
        "DOM.querySelector",
        json!({"nodeId": root, "selector": "#field"}),
    )
    .await;
    let field = field["nodeId"].clone();
    call("DOM.getOuterHTML", json!({"nodeId": field})).await;
    call("DOM.getBoxModel", json!({"nodeId": field})).await;
    call("DOM.scrollIntoViewIfNeeded", json!({"nodeId": field})).await;
    call("CSS.getComputedStyleForNode", json!({"nodeId": field})).await;
    let object = call("DOM.resolveNode", json!({"nodeId": field})).await;
    let object = object["object"]["objectId"].clone();
    call("DOM.requestNode", json!({"objectId": object})).await;
    let focus = json!({"objectId": object, "functionDeclaration": "function () { this.focus() }"});
    call("Runtime.callFunctionOn", focus).await;
    call("Runtime.releaseObject", json!({"objectId": object})).await;
    call("Runtime.evaluate", json!({"expression": "1"})).await;
    call("Runtime.runIfWaitingForDebugger", json!({})).await;
    call("Accessibility.getFullAXTree", json!({})).await;
    call("Page.captureScreenshot", json!({})).await;
    call("Page.getFrameTree", json!({})).await;
    call(
        "Input.dispatchMouseEvent",
        json!({"type": "mouseMoved", "x": 5, "y": 5}),
    )
    .await;
    let data = json!({"items": [], "files": [], "dragOperationsMask": 1});
    let drag = json!({"type": "dragEnter", "x": 5, "y": 5, "data": data});
    call("Input.dispatchDragEvent", drag).await;
    call(
        "Input.dispatchKeyEvent",
        json!({"type": "char", "text": "a"}),
    )
    .await;
    let slow =
        json!({"offline": false, "latency": 0, "downloadThroughput": -1, "uploadThroughput": -1});
    call("Network.emulateNetworkConditions", slow).await;
    let cookie = json!({"name": "a", "value": "b", "url": rig.pages.here("/")});
    call("Network.setCookie", cookie).await;
    let cookies = call("Network.getAllCookies", json!({})).await;
    call(
        "Target.setAutoAttach",
        json!({"autoAttach": true, "waitForDebuggerOnStart": false, "flatten": true}),
    )
    .await;
    call("Fetch.enable", json!({})).await;
    let mut events = tab
        .pane
        .events(&["Fetch.requestPaused", "Page.javascriptDialogOpening"])
        .await?;
    drop(tab.pane.send(
        None,
        "Page.navigate",
        json!({"url": rig.pages.here("/blue")}),
    ));
    count.set(count.get() + 1);
    let paused = tokio::time::timeout(LIMIT, events.recv())
        .await?
        .ok_or("no request")?;
    call(
        "Fetch.continueRequest",
        json!({"requestId": paused.params["requestId"]}),
    )
    .await;
    call("Fetch.disable", json!({})).await;
    let typed = tab.eval("document.title").await?;

    // These two need something to be there first, and say so. That they answer at all is the point here.
    for (method, params) in [
        ("Page.handleJavaScriptDialog", json!({"accept": true})),
        ("Target.detachFromTarget", json!({"sessionId": "none"})),
    ] {
        count.set(count.get() + 1);
        let answer = tokio::time::timeout(LIMIT, tab.pane.send(None, method, params)).await?;
        // -32601 is what a browser says to a command it does not have.
        if !matches!(answer, Err(PaneError::Command { code, .. }) if code != Some(-32601)) {
            failed.push(format!("{method}: {answer:?}"));
        }
    }
    let has_cookie = cookies["cookies"]
        .as_array()
        .is_some_and(|cookies| cookies.iter().any(|one| one["name"] == "a"));
    rig.check(
        "every command of the driver is answered, with no open port",
        failed.is_empty() && has_cookie,
        format!("{} commands, on the page {typed}, {failed:?}", count.get()),
    );
    Ok(())
}

/// A frame of another site has a session of its own under the page's.
async fn frame_of_another_site(rig: &Rig) -> Outcome {
    let tab = rig.create("kng-one", Rect::new(440, 60, 400, 300)).await?;
    let mut events = tab
        .pane
        .events(&["Target.attachedToTarget", "Runtime.consoleAPICalled"])
        .await?;
    let attach = json!({"autoAttach": true, "waitForDebuggerOnStart": false, "flatten": true});
    tab.send(None, "Target.setAutoAttach", attach).await?;
    tab.go(&rig.pages.here("/holder")).await?;
    let attached = tokio::time::timeout(LIMIT, events.recv())
        .await?
        .ok_or("no frame")?;
    let session = attached.params["sessionId"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    tab.send(Some(&session), "Runtime.enable", json!({}))
        .await?;
    tab.eval_in(Some(&session), "console.log(location.hostname)")
        .await?;
    let logged = tokio::time::timeout(LIMIT, events.recv())
        .await?
        .ok_or("no line")?;
    let said = logged.params["args"][0]["value"].clone();
    rig.check(
        "an event of a frame carries its session",
        logged.session.as_deref() == Some(session.as_str()) && said == "localhost",
        format!("{said} from {:?}, attached as {session}", logged.session),
    );
    let code = "new Promise(done => navigator.geolocation.getCurrentPosition(() => done('yes'), error => done(error.code)))";
    let answer = tab.eval_in(Some(&session), code).await?;
    let asked = std::mem::take(&mut *lock(&tab.client.permissions));
    rig.check(
        "a frame of another site is denied a permission as the page is",
        answer == 1
            && asked
                .iter()
                .map(|request| request.kind)
                .eq([PermissionKind::Geolocation]),
        format!("{answer} {asked:?}"),
    );
    Ok(())
}

/// An agent's hidden page is never on the screen.
async fn never_shown(rig: &Rig) -> Outcome {
    let client = Arc::new(Watcher::default());
    let mut setup = rig.setup(Rect::new(0, 0, 1280, 800), &client);
    setup.place.is_shown = false;
    let profile = ProfileName::from_jar("kng-one")?;
    let pane = tokio::time::timeout(LIMIT, rig.panes.create(&profile, setup.clone())).await??;
    let blank = pane.send(None, "Runtime.evaluate", evaluate("location.href"));
    let blank = tokio::time::timeout(LIMIT, blank).await;
    rig.check(
        "a new pane has a blank page that answers",
        matches!(&blank, Ok(Ok(_))),
        format!("{blank:?}"),
    );
    let nothing = still_picture(&*pane, LIMIT).await;
    let tab = Tab { pane, client };
    let (loaded, loading) = timed(tab.go(&rig.pages.here("/green"))).await;
    let title = tab.eval("document.title").await?;
    let (picture, drawing) = timed(still_picture(&*tab.pane, LIMIT)).await;
    // Two pictures of one blank page are the same.
    let is_drawn = matches!((&nothing, &picture), (Ok(nothing), Ok(picture)) if nothing != picture);
    rig.check(
        "a page that was never shown is drawn",
        loaded.is_ok() && title == "green" && is_drawn,
        format!(
            "{loaded:?} {title} in {loading:.0} ms, a picture in {drawing:.0} ms, {:?} {:?}",
            nothing.err(),
            picture.err()
        ),
    );
    Ok(())
}

/// The app's shortcuts are for the user's keys. The driver names the key and its place, and no number of the system.
async fn key_of_an_agent(rig: &Rig) -> Outcome {
    let client = Watcher {
        takes_keys: true,
        ..Watcher::default()
    };
    let tab = rig
        .create_with("kng-one", Rect::new(440, 60, 400, 300), client)
        .await?;
    tab.go(&rig.pages.here("/blue")).await?;
    tab.eval(
        "window.keys = []; addEventListener('keydown', event => window.keys.push(event.key)); 1",
    )
    .await?;
    tab.send(
        None,
        "Emulation.setFocusEmulationEnabled",
        json!({"enabled": true}),
    )
    .await?;
    for kind in ["keyDown", "keyUp"] {
        let key = json!({"type": kind, "key": "F9", "code": "F9", "windowsVirtualKeyCode": 0x78});
        tab.send(None, "Input.dispatchKeyEvent", key).await?;
    }
    let page_saw = tab.eval("window.keys").await?;
    let app_saw = lock(&tab.client.keys).len();
    rig.check(
        "an agent's F9 goes to the page, and the app is not asked",
        page_saw == json!(["F9"]) && app_saw == 0,
        format!("page {page_saw}, app {app_saw}"),
    );
    Ok(())
}

/// The mode `hang` tries this once, with a page that came from another site.
async fn leaves_a_loop(rig: &Rig) -> Outcome {
    let tab = rig
        .open("kng-one", Rect::new(440, 60, 400, 300), "/blue")
        .await?;
    tab.eval("setTimeout(() => { for (;;) {} }, 0); 1").await?;
    pause(200).await;
    let from = tab.client.heard();
    tab.pane.navigate(&rig.pages.here("/green")).await?;
    pause(600).await;
    let ended = tab
        .send(None, "Runtime.terminateExecution", json!({}))
        .await;
    let left = tab.loaded(from, LIMIT / 4).await;
    rig.check(
        "a loop can be ended while a page of the same site waits to load",
        ended.is_ok() && left.is_ok(),
        format!("{ended:?}, then {left:?}"),
    );
    Ok(())
}

async fn password(rig: &Rig) -> Outcome {
    let tab = rig.create("kng-one", Rect::new(440, 60, 400, 300)).await?;
    let loaded = tab.go(&rig.pages.here("/private")).await;
    let title = tab.eval("document.title").await?;
    rig.check(
        "a page that wants a password shows the server's own page, and no box",
        loaded.is_ok()
            && title == "private"
            && lock(&tab.client.dialogs).is_empty()
            && !tab.pane.state().is_loading,
        format!("{loaded:?} {title}"),
    );
    Ok(())
}

/// The app is asked each time. Chromium by itself remembers a no for ever, and a yes too.
async fn permissions(rig: &Rig) -> Outcome {
    let ask = "Notification.requestPermission()";
    let where_am_i = "new Promise(done => navigator.geolocation.getCurrentPosition(() => done('ok'), no => done(no.code)))";
    for allows_permissions in [false, true] {
        let client = Watcher {
            allows_permissions,
            ..Watcher::default()
        };
        let tab = rig
            .create_with("kng-two", Rect::new(440, 60, 400, 300), client)
            .await?;
        // A browser asks for a place only on a page it trusts, which the name of this computer is.
        tab.go(&rig.pages.other_site("/green")).await?;
        let mut answers = vec![tab.eval(ask).await?, tab.eval(ask).await?];
        // Only for the no. With a yes this computer looks for the place, which takes as long as it likes.
        let mut places = Vec::new();
        if !allows_permissions {
            places.push(tab.eval(where_am_i).await?);
        }
        tab.go(&rig.pages.other_site("/blue")).await?;
        if !allows_permissions {
            places.push(tab.eval(where_am_i).await?);
        }
        answers.push(tab.eval(ask).await?);
        let mut asked: BTreeMap<String, usize> = BTreeMap::new();
        for request in lock(&tab.client.permissions).iter() {
            *asked.entry(format!("{:?}", request.kind)).or_default() += 1;
        }
        let expected = if allows_permissions {
            "granted"
        } else {
            "denied"
        };
        let mut should_ask = BTreeMap::from([(format!("{:?}", PermissionKind::Notifications), 2)]);
        if !allows_permissions {
            should_ask.insert(format!("{:?}", PermissionKind::Geolocation), 2);
        }
        let after = if allows_permissions { "yes" } else { "no" };
        rig.check(
            &format!("the app is asked again on the next page after a {after}"),
            answers.iter().all(|answer| answer == expected)
                // 1 is "denied", and 2 would be "no place found".
                && places.iter().all(|place| *place == 1)
                && asked == should_ask,
            format!("{answers:?}, places {places:?}, asked {asked:?}"),
        );
    }
    Ok(())
}

/// A pane starts with a blank page of Chromium's, which nobody asked for.
async fn first_page_has_none_before_it(rig: &Rig) -> Outcome {
    let tab = rig
        .open("kng-one", Rect::new(440, 60, 400, 300), "/green")
        .await?;
    let first = tab.pane.state();
    tab.go(&rig.pages.here("/blue")).await?;
    // The event comes a moment after the load.
    pause(200).await;
    let second = tab.pane.state();
    tab.pane.go_back().await?;
    pause(500).await;
    let back = tab.pane.state();
    // Nothing is before it, so this does nothing.
    tab.pane.go_back().await?;
    pause(500).await;
    let title = tab.eval("document.title").await?;
    let length = tab.eval("history.length").await?;
    let can_go_back = [&first, &second, &back].map(|state| state.can_go_back);
    rig.check(
        "the first page of a pane has none to go back to, and the second has",
        can_go_back == [false, true, false] && back.can_go_forward && title == json!("green"),
        format!("{can_go_back:?}, {title}, history.length {length}"),
    );
    // An app of one page makes its steps itself, and loads nothing for them.
    let fresh = rig
        .open("kng-one", Rect::new(440, 60, 400, 300), "/green")
        .await?;
    fresh
        .eval("history.pushState(null, '', '/pushed'); 1")
        .await?;
    pause(500).await;
    let pushed = fresh.pane.state();
    rig.check(
        "a step that a page makes by itself can be gone back",
        pushed.can_go_back && pushed.url.ends_with("/pushed"),
        format!("{pushed:?}"),
    );
    Ok(())
}

/// A page that is there and still waits for a picture, when another page takes its place.
async fn half_a_page(rig: &Rig) -> Outcome {
    let server = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    let url = format!("http://{}/half", server.local_addr()?);
    let picture = rig.pages.here("/slow");
    // Ends with the program.
    thread::spawn(move || {
        for mut stream in server.incoming().flatten() {
            let body = format!("<title>half</title><p>half</p><img src='{picture}'>");
            let length = body.len();
            let head = "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nConnection: close";
            // The browser says what it wants in one piece here, and gets the same page whatever that is.
            let _ = stream.read(&mut [0; 4096]);
            let _ = write!(stream, "{head}\r\nContent-Length: {length}\r\n\r\n{body}");
        }
    });
    let tab = rig.create("kng-one", Rect::new(440, 60, 400, 300)).await?;
    tab.pane.navigate(&url).await?;
    let is_there = |event: &PaneEvent| matches!(event, PaneEvent::DomReady);
    let ready = tab.client.wait(0, LIMIT / 4, is_there).await;
    let while_it_waits = tab.pane.state().is_loading;
    let green = rig.pages.here("/green");
    tab.pane.navigate(&green).await?;
    let green_ended = |event: &PaneEvent| matches!(event, PaneEvent::NavigationFinished { url, .. } if *url == green);
    let ended = tab.client.wait(0, LIMIT, green_ended).await;
    pause(300).await;
    let ends: Vec<_> = lock(&tab.client.events)
        .iter()
        .filter(|event| matches!(event, PaneEvent::NavigationFinished { .. }))
        .cloned()
        .collect();
    let first = PaneEvent::NavigationFinished {
        url,
        error: Some(NavigationError::Canceled),
        still_loading: true,
    };
    let second = PaneEvent::NavigationFinished {
        url: green.clone(),
        error: None,
        still_loading: false,
    };
    rig.check(
        "a page that is replaced while it loads ends too, and once",
        ready.is_some() && while_it_waits && ended.is_some() && ends == [first, second],
        format!(
            "ready {}, loading {while_it_waits}, {ends:?}",
            ready.is_some()
        ),
    );
    Ok(())
}

/// Opens every popup at once, with a setup of its own.
struct OpensPopups {
    setup: PaneSetup,
    opened: Mutex<Vec<Reply<Arc<dyn Pane>>>>,
}

impl PaneClient for OpensPopups {
    fn event(&self, _: PaneEvent) {}
    fn popup(&self, request: PopupRequest) {
        lock(&self.opened).push(request.open(self.setup.clone()));
    }
}

/// What a popup is opened with is its own, and not that of the page that opened it.
async fn popup_with_a_setup(rig: &Rig) -> Outcome {
    let client = Arc::new(Watcher::default());
    let bounds = Rect::new(440, 60, 400, 300);
    let mut popups = rig.setup(bounds, &client);
    popups.start_scripts = vec!["window.mine = 1".to_owned()];
    let opens = Arc::new(OpensPopups {
        setup: popups,
        opened: Mutex::default(),
    });
    let mut setup = rig.setup(Rect::new(20, 60, 400, 300), &Arc::default());
    setup.client = Arc::<OpensPopups>::clone(&opens);
    setup.user_agent = Some("Opener/1.0".to_owned());
    setup.start_scripts = vec!["window.openers = 1".to_owned()];
    let profile = ProfileName::from_jar("kng-one")?;
    let opener = tokio::time::timeout(LIMIT, rig.panes.create(&profile, setup)).await??;
    let code = format!("window.open({:?}); 1", rig.pages.here("/blue"));
    opener
        .send(None, "Runtime.evaluate", evaluate(&code))
        .await?;
    let opened = lock(&opens.opened).pop().ok_or("no popup was asked for")?;
    let pane = tokio::time::timeout(LIMIT, opened).await??;
    let tab = Tab { pane, client };
    tab.loaded(0, LIMIT).await?;
    let has = tab
        .eval("[document.title, window.mine, window.openers || 0, navigator.userAgent.includes('Opener')]")
        .await?;
    rig.check(
        "a popup has the scripts and the user agent it is opened with",
        has == json!(["blue", 1, 0, false]),
        has,
    );
    Ok(())
}

/// The browser is asked to end while Chromium still makes a page.
async fn ends_before_the_page_is_there(rig: &Rig) -> Outcome {
    let mut took = Vec::new();
    for wait in [0, 5, 15, 40, 100, 250] {
        let mut time = end_after(rig, wait).await?;
        if time > 4000.0 {
            // Chromium's own shutdown can take that long on a busy computer, but not twice in a row.
            time = time.min(end_after(rig, wait).await?);
        }
        took.push(time);
    }
    rig.check(
        "a browser that ends while a page is made ends as fast",
        took.iter().all(|milliseconds| *milliseconds < 4000.0),
        format!("{took:.0?} ms"),
    );
    Ok(())
}

/// Ask for a pane and, so many milliseconds later, for the end of everything. Answers how long that took.
async fn end_after(rig: &Rig, wait: u64) -> Outcome<f64> {
    let profile = ProfileName::from_jar("kng-one")?;
    let setup = rig.setup(Rect::new(440, 60, 400, 300), &Arc::default());
    let made = rig.panes.create(&profile, setup);
    pause(wait).await;
    let (ended, milliseconds) = timed(tokio::time::timeout(LIMIT, rig.panes.shut_down())).await;
    ended??;
    drop(made);
    Ok(milliseconds)
}

/// Chromium keeps a zoom for each host of a profile.
async fn zoom(rig: &Rig) -> Outcome {
    let one = rig
        .open("kng-one", Rect::new(20, 60, 400, 300), "/green")
        .await?;
    let two = rig
        .open("kng-one", Rect::new(440, 60, 400, 300), "/green")
        .await?;
    one.pane.set_zoom(2.0).await?;
    pause(300).await;
    let widths = [one.eval("innerWidth").await?, two.eval("innerWidth").await?];
    rig.note(
        "widths of two panes of one profile on one site, the first zoomed to 2",
        format!("{widths:?}"),
    );
    one.pane.set_zoom(1.0).await?;
    Ok(())
}

/// A cookie for one visit goes with the browser, and another page keeps that running.
async fn cookie_with_no_end(rig: &Rig, still_open: &Tab) -> Outcome {
    let bounds = Rect::new(440, 60, 400, 300);
    let page = rig.open("kng-three", bounds, "/green").await?;
    page.eval("document.cookie = 'visit=1'").await?;
    page.pane.close().await?;
    pause(6000).await;
    let page = rig.open("kng-three", bounds, "/green").await?;
    let kept = page.eval("document.cookie").await?;
    rig.check(
        "a cookie with no end outlives the last page of its jar",
        kept == "visit=1" && !still_open.pane.state().is_closed,
        kept,
    );
    Ok(())
}

/// A value that lies in many others.
async fn deep_value(rig: &Rig, tab: &Tab) -> Outcome {
    let mut deepest = 0;
    for levels in [150, 200, 300, 900] {
        let code = format!(
            "(() => {{ let deep = 1; for (let i = 0; i < {levels}; i++) deep = [deep]; return deep }})()"
        );
        let answer = tab.pane.send(None, "Runtime.evaluate", evaluate(&code));
        match tokio::time::timeout(LIMIT / 4, answer).await {
            Ok(Ok(value)) if value["result"]["value"].is_array() => deepest = levels,
            other => {
                let text = format!("{other:?}").chars().take(160).collect::<String>();
                rig.note(
                    "a value this deep has no answer",
                    format!("{levels}: {text}"),
                );
                break;
            }
        }
    }
    rig.check("a value of 200 levels is answered", deepest >= 200, deepest);
    Ok(())
}

async fn formats(rig: &Rig, tab: &Tab) -> Outcome {
    let kinds = [
        "video/mp4; codecs=\"avc1.42E01E, mp4a.40.2\"",
        "video/mp4; codecs=\"hvc1.1.6.L93.B0\"",
        "video/mp4; codecs=\"av01.0.05M.08\"",
        "video/webm; codecs=\"vp9, opus\"",
        "audio/mpeg",
        "audio/mp4; codecs=\"mp4a.40.2\"",
        "audio/mp4; codecs=\"ec-3\"",
    ];
    for kind in kinds {
        let code = format!("document.createElement('video').canPlayType({kind:?}) || 'no'");
        rig.note(kind, tab.eval(&code).await?);
    }
    let drm = "navigator.requestMediaKeySystemAccess('com.widevine.alpha', [{initDataTypes: ['cenc'], \
               videoCapabilities: [{contentType: 'video/mp4; codecs=\"avc1.42E01E\"'}]}]).then(() => 'yes', no => no.name)";
    let on_a_trusted_page = tab.eval(drm).await?;
    rig.note("protected video (Widevine)", on_a_trusted_page);
    let agent = tab
        .eval("[navigator.userAgent, navigator.userAgentData?.brands.map(one => one.brand).join()]")
        .await?;
    rig.note("user agent", agent);
    Ok(())
}
