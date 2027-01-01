//! What the tests with a fake pane take for granted about the real one.

use std::error::Error;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use kangentic_browser_cdp::selector::SelectorMatch;
use kangentic_browser_cdp::{
    ClickButton, DeviceMetrics, DialogResponse, NO_NETWORK_CONDITIONS, NetworkConditions, Page,
    RequestHoldRule, Surface,
};
use kangentic_browser_sessions::cookies::jar_seeder::{CookieJars, JarSeeder};
use kangentic_browser_sessions::cookies::pane_jars::PaneCookieJars;
use kangentic_browser_sessions::cookies::{
    Cookie, CookieCopyFilter, CookieSameSite, cookie_to_set_details, copy_cookies,
};
use kangentic_browser_sessions::drive::navigation::navigate_guest;
use kangentic_browser_sessions::lanes::hidden_pages::{
    HiddenPageRequest, HiddenPageUse, HiddenPages,
};
use kangentic_browser_sessions::pane::pane_page::PanePage;
use kangentic_browser_sessions::pane::pane_pages::PaneHiddenPages;
use kangentic_browser_sessions::pane::side_buttons::{PageInput, Side, hear_page_input};
use kangentic_browser_sessions::registry::guest_stores::ViewportSize;
use kangentic_browser_sessions::registry::guests::{Guest, GuestPage};
use kangentic_shared_domain::browser::browser_partition_for_project_identity;
use kangentic_shared_types::BrowserDownloadDoneState;
use serde_json::{Value, json};
use tokio::runtime::Handle;

use crate::pages::nobody;
use crate::rig::{Computer, Outcome, Rig, eval, pause, until, within};

pub async fn run(rig: &Rig) -> Outcome {
    if std::env::args().any(|argument| argument == "jars") {
        return filled_jars(rig, 5).await;
    }
    if std::env::args().any(|argument| argument == "opening") {
        return opening(rig).await;
    }
    let page = rig.open().await?;
    loads(rig, &page).await?;
    dialogs(rig, &page).await?;
    cookies(rig, &page).await?;
    hidden(rig).await?;
    slowed(rig).await?;
    let_go(rig).await?;
    middle_click(rig).await?;
    side_buttons(rig).await?;
    downloads(rig, page).await?;
    late_downloads(rig).await?;
    filled_jars(rig, 1).await?;
    cookies_of_this_run(rig).await?;
    rig.own_downloads().await
}

async fn load(page: &PanePage, url: &str) -> Outcome<String> {
    Ok(match within(page.load(url)).await? {
        Ok(()) => "loaded".to_owned(),
        Err(error) => error.message,
    })
}

async fn loads(rig: &Rig, page: &PanePage) -> Outcome {
    let at = |path: &str| rig.pages.at(path);
    let green = load(page, &at("/green")).await?;
    let url = page.url()?;
    rig.check(
        "a page loads",
        green == "loaded" && url == at("/green"),
        (green, url),
    );
    let sent_on = load(page, &at("/to-green")).await?;
    let url = page.url()?;
    rig.check(
        "a page that moved loads",
        sent_on == "loaded" && url == at("/green"),
        (sent_on, url),
    );
    let same = load(page, &at("/green#part")).await?;
    rig.check(
        "an address on the same page is there at once",
        same == "loaded",
        same,
    );
    let private = load(page, &at("/private")).await?;
    let url = page.url()?;
    rig.check(
        "a page behind a password loads",
        private == "loaded" && url == at("/private"),
        (private, url),
    );

    let slow = page.load(&at("/slow"));
    let newer = async {
        pause(300).await;
        load(page, &at("/blue")).await
    };
    let (slow, newer) = tokio::join!(within(slow), newer);
    let expected = format!("ERR_ABORTED (-3) loading '{}'", at("/blue"));
    let slow = slow?.err().map(|error| error.message);
    rig.check(
        "a newer load ends an older one",
        slow.as_deref() == Some(&expected),
        slow,
    );
    let newer = newer?;
    rig.check("and loads itself", newer == "loaded", newer);

    let nobody = nobody()?;
    let refused = load(page, &nobody).await?;
    let expected = format!("ERR_CONNECTION_REFUSED (-102) loading '{nobody}'");
    rig.check(
        "a server that is not there has Electron's error",
        refused == expected,
        refused,
    );
    let unsafe_port = load(page, "http://127.0.0.1:1/").await?;
    let expected = "ERR_UNSAFE_PORT (-312) loading 'http://127.0.0.1:1/'";
    rig.check(
        "so has a port the browser refuses",
        unsafe_port == expected,
        unsafe_port,
    );

    let file = load(page, &at("/file")).await?;
    rig.check(
        "an address that is a download does not load",
        file == format!("ERR_FAILED (-2) loading '{}'", at("/file")),
        file,
    );
    let came = until(|| rig.app.done.all() == [BrowserDownloadDoneState::Completed]).await;
    let saved = std::fs::metadata(rig.downloads.join("session-check.txt"))
        .map(|file| file.len())
        .ok();
    if !came || saved != Some(200_000) {
        // A later check could put a file into the folder of the user.
        return Err(format!("the file did not come to the app's folder: {saved:?}").into());
    }
    rig.check("and its file is saved", true, saved);
    let nothing = load(page, &at("/nothing")).await?;
    rig.check(
        "nor does an empty answer",
        nothing == format!("ERR_FAILED (-2) loading '{}'", at("/nothing")),
        nothing,
    );
    let again = load(page, &at("/green")).await?;
    rig.check("the page goes on after that", again == "loaded", again);
    Ok(())
}

async fn dialogs(rig: &Rig, page: &Arc<PanePage>) -> Outcome {
    let guest = rig.drive(Arc::clone(page) as Arc<dyn GuestPage>).await?;
    let asked = "PublicKeyCredential.isConditionalMediationAvailable()";
    let offered = eval(&guest, asked).await?;
    rig.check(
        "a page is not offered passkeys as it opens",
        offered == false,
        offered,
    );
    let ask = "[confirm('first'), confirm('second'), prompt('third', 'none')]";
    let answers = eval(&guest, ask).await?;
    rig.check(
        "a dialog nobody armed is dismissed",
        answers == json!([false, false, null]),
        answers,
    );
    let accept = |once| DialogResponse {
        accept: true,
        prompt_text: Some("typed".to_owned()),
        once,
    };
    guest.set_dialog_response(accept(true));
    let answers = eval(&guest, ask).await?;
    rig.check(
        "an answer for one dialog answers one",
        answers == json!([true, false, null]),
        answers,
    );
    guest.set_dialog_response(accept(false));
    let answers = eval(&guest, ask).await?;
    rig.check(
        "one for all answers all",
        answers == json!([true, true, "typed"]),
        answers,
    );
    let logged: Vec<_> = guest
        .driver
        .dialog_entries()
        .iter()
        .map(|entry| entry.accepted)
        .collect();
    let expected = [false, false, false, true, false, false, true, true, true];
    rig.check(
        "the driver's list says the same",
        logged == expected,
        logged,
    );

    guest.set_dialog_response(DialogResponse::default());
    load(page, &rig.pages.at("/leave")).await?;
    // The browser asks only on a page the user has touched, and a page just loaded can miss a click.
    for _ in 0..20 {
        for kind in ["mousePressed", "mouseReleased"] {
            let click =
                json!({ "type": kind, "x": 200, "y": 150, "button": "left", "clickCount": 1 });
            within(guest.page.send("", "Input.dispatchMouseEvent", Some(click))).await??;
        }
        let code = json!({ "expression": "navigator.userActivation.hasBeenActive" });
        let touched = within(guest.page.send("", "Runtime.evaluate", Some(code))).await??;
        if touched["result"]["value"] == true {
            break;
        }
        pause(50).await;
    }
    let green = rig.pages.at("/green");
    let stayed = within(navigate_guest(&guest, &green)).await?;
    let url = page.url()?;
    rig.check(
        "a page that asks to stay is not left",
        format!("{stayed:?}").contains("Refused") && url == rig.pages.at("/leave"),
        (stayed, url),
    );
    guest.set_dialog_response(accept(true));
    let left = within(navigate_guest(&guest, &green)).await?;
    let url = page.url()?;
    rig.check(
        "it is left when the agent armed that",
        left.is_ok() && url == green,
        (left, url),
    );
    guest.driver.detach();
    Ok(())
}

async fn cookies(rig: &Rig, page: &PanePage) -> Outcome {
    load(page, &rig.pages.at("/sign-in")).await?;
    let jars = rig.jars();
    let used = jars.jar("persist:kng-p1-terminals");
    let mut found = within(used.cookies()).await??;
    found.sort_by(|left, right| left.name.cmp(&right.name));
    let is_login = |cookie: &Cookie| {
        cookie.name == "login"
            && cookie.value == "secret"
            && cookie.http_only
            && cookie.host_only
            && cookie.domain.as_deref() == Some("127.0.0.1")
            && cookie.expiration_date.is_some()
    };
    let is_visit = |cookie: &Cookie| cookie.name == "visit" && cookie.expiration_date.is_none();
    let is_right = matches!(found.as_slice(), [login, visit] if is_login(login) && is_visit(visit));
    rig.check("a jar's cookies are read", is_right, &found);

    let shared = jars.jar("persist:kng-p1-identity");
    let filter = CookieCopyFilter {
        include_local: true,
        ..CookieCopyFilter::default()
    };
    let copied = within(copy_cookies(&*used, &*shared, &filter, 0)).await??;
    let mut copies = within(shared.cookies()).await??;
    copies.sort_by(|left, right| left.name.cmp(&right.name));
    let same = copied.copied == 2 && copies == found;
    rig.check(
        "a jar with no page takes a copy of them",
        same && !shared.is_open(),
        (copied, copies),
    );
    Ok(())
}

/// A cookie with no end lasts until the app ends, also in a jar that has no page.
async fn cookies_of_this_run(rig: &Rig) -> Outcome {
    let page = rig.open().await?;
    load(&page, &rig.pages.at("/sign-in")).await?;
    let jar = rig.jars().jar("persist:kng-p1-terminals");
    page.close();
    // Until its page is long gone.
    pause(8000).await;
    let cookies = within(jar.cookies()).await??;
    let mut names: Vec<_> = cookies.into_iter().map(|cookie| cookie.name).collect();
    names.sort();
    rig.check(
        "a cookie with no end outlives its page",
        names == ["login", "visit"],
        names,
    );
    Ok(())
}

/// A jar has the project's sign-ins before its page opens. The time is what a person waits for that.
async fn filled_jars(rig: &Rig, count: usize) -> Outcome {
    const PROJECT: &str = "11111111-1111-1111-1111-111111111111";
    const SIGN_INS: usize = 200;
    // The app's browser is always running.
    let page = rig.open().await?;
    let jars = Arc::new(rig.jars());
    sign_in(&jars, PROJECT, SIGN_INS).await?;
    let seeder = JarSeeder::new(
        Arc::clone(&jars) as _,
        Arc::new(Computer),
        Handle::current(),
    );
    for number in 0..count {
        // Until the pages that read the jars have closed again.
        pause(6500).await;
        let partition = format!("persist:kng-{}-{number:032}", PROJECT.replace('-', ""));
        let began = Instant::now();
        within(seeder.sync_from_identity(&partition, Some(PROJECT))).await?;
        let took = began.elapsed();
        let there = within(jars.jar(&partition).cookies()).await??.len();
        rig.check(
            "a new jar has the sign-ins of its project",
            there == SIGN_INS,
            (there, took),
        );
    }
    page.close();
    Ok(())
}

/// Panes of new tasks, one after another. Each time is from the first question of the app's page to the pane's loaded page.
async fn opening(rig: &Rig) -> Outcome {
    let app = rig.open().await?;
    load(&app, &rig.pages.at("/green")).await?;
    let jars = Arc::new(rig.jars());
    let seeder = JarSeeder::new(
        Arc::clone(&jars) as _,
        Arc::new(Computer),
        Handle::current(),
    );
    let rounds = [(0, false), (40, false), (40, true)];
    for (number, (sign_ins, is_ahead)) in rounds.into_iter().enumerate() {
        let project = format!("22222222-2222-2222-2222-{number:012}");
        sign_in(&jars, &project, sign_ins).await?;
        // Until the page that wrote them has closed again.
        pause(6500).await;
        let (mut open, mut times) = (Vec::new(), Vec::new());
        for task in 0..6 {
            let partition = format!("persist:kng-{}-{task:032}", project.replace('-', ""));
            let make = async || {
                let coming = rig.sessions.page_is_coming(&partition)?;
                let filled = seeder.sync_from_identity(&partition, Some(&project));
                let made = async {
                    let page = rig.open_in(&partition).await?;
                    drop(coming);
                    Outcome::Ok(page)
                };
                tokio::join!(made, filled).0
            };
            let mut began = Instant::now();
            let page = make().await?;
            if is_ahead {
                // Longer than a page that only reads a jar stays.
                pause(5500).await;
                began = Instant::now();
                within(seeder.sync_from_identity(&partition, Some(&project))).await?;
            }
            load(&page, &rig.pages.at("/green")).await?;
            times.push(began.elapsed().as_millis());
            open.push(page);
            pause(1000).await;
        }
        for page in open {
            page.close();
        }
        let first = times.remove(0);
        times.sort_unstable();
        println!(
            "{sign_ins} sign-ins, a pane made {} the press: first {first} ms, later {times:?} ms",
            if is_ahead { "before" } else { "at" }
        );
    }
    app.close();
    Ok(())
}

/// Gives a project this many sign-ins.
async fn sign_in(jars: &PaneCookieJars, project: &str, count: usize) -> Outcome {
    let identity = browser_partition_for_project_identity(Some(project));
    let signed_in = jars.jar(&identity);
    for number in 0..count {
        let cookie = Cookie {
            name: format!("sign-in-{number}"),
            value: "v".repeat(100),
            domain: Some(format!("sign-in-{number}.example")),
            path: Some("/".to_owned()),
            secure: true,
            http_only: true,
            host_only: true,
            same_site: CookieSameSite::Lax,
            expiration_date: Some(4_000_000_000.0),
        };
        let details = cookie_to_set_details(&cookie, 0)?;
        within(signed_in.set(details)).await??;
    }
    Ok(())
}

/// What the page says once it is as wanted, or at the end of five seconds.
async fn becomes(guest: &Guest, code: &str, wanted: &Value) -> Outcome<Value> {
    let mut is = eval(guest, code).await?;
    for _ in 0..100 {
        if is == *wanted {
            break;
        }
        pause(50).await;
        is = eval(guest, code).await?;
    }
    Ok(is)
}

async fn hidden(rig: &Rig) -> Outcome {
    let hidden = PaneHiddenPages::new(Arc::clone(&rig.sessions), rig.host());
    let lane_size = ViewportSize {
        width: 1280.0,
        height: 800.0,
    };
    let open = |purpose, jar: &str| {
        hidden.open(HiddenPageRequest {
            purpose,
            jar: jar.to_owned(),
            size: lane_size,
        })
    };
    let size = "[innerWidth, innerHeight, devicePixelRatio]";
    let lane = within(open(HiddenPageUse::Lane, "persist:kng-p1-terminals")).await??;
    let guest = rig.drive(lane.page()).await?;
    within(guest.page.load(&rig.pages.at("/green"))).await??;
    let scale = eval(&guest, "devicePixelRatio").await?;
    let is = eval(&guest, size).await?;
    rig.check(
        "a lane has its size in the page's own pixels",
        is == json!([1280, 800, scale]),
        is,
    );
    // Larger than any screen. Windows cuts a window with edges to pull at the size of the screen.
    lane.resize(ViewportSize {
        width: 7000.0,
        height: 5000.0,
    });
    let wanted = json!([7000, 5000, scale]);
    let is = becomes(&guest, size, &wanted).await?;
    rig.check("a lane may be larger than the screen", is == wanted, is);
    lane.resize(lane_size);
    becomes(&guest, size, &json!([1280, 800, scale])).await?;
    guest.page.set_zoom_factor(0.5);
    let is = becomes(&guest, "innerWidth", &json!(2560)).await?;
    within(guest.page.load(&rig.pages.at("/blue"))).await??;
    let later = eval(&guest, "innerWidth").await?;
    rig.check(
        "its zoom stays when it goes to another page",
        is == 2560 && later == 2560,
        (is, later),
    );
    let picture = within(guest.page.send("", "Page.captureScreenshot", None)).await??;
    let length = picture["data"].as_str().map_or(0, str::len);
    rig.check("a page nobody sees is drawn", length > 1000, length);
    lane.close();
    rig.check(
        "a closed lane is gone at once",
        guest.page.is_destroyed(),
        "",
    );

    let still = within(open(HiddenPageUse::Still, "kng-artifacts")).await??;
    let failed = Arc::new(Mutex::new(Vec::new()));
    let heard = Arc::clone(&failed);
    let _listening = still.on_frame_failed(Box::new(move |frame| {
        let mut heard = heard.lock().unwrap_or_else(PoisonError::into_inner);
        if !heard.iter().any(|url| url == frame.url) {
            heard.push(frame.url.to_owned());
        }
    }));
    let guest = rig.drive(still.page()).await?;
    within(guest.page.load(&rig.pages.at("/frames"))).await??;
    let is = eval(&guest, size).await?;
    rig.check("a still is drawn at one", is == json!([1280, 800, 1]), is);
    still.resize(ViewportSize {
        width: 390.0,
        height: 3000.0,
    });
    let is = eval(&guest, size).await?;
    rig.check(
        "and at the size it is given",
        is == json!([390, 3000, 1]),
        is,
    );
    until(|| failed.lock().is_ok_and(|failed| failed.len() >= 4)).await;
    let mut failed = failed
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    failed.sort();
    let names = [
        "/not-in-a-frame",
        "/not-in-a-frame-either",
        "/nor-this",
        "/ruled-out",
    ];
    let all = failed.len() == names.len()
        && names
            .iter()
            .all(|name| failed.iter().any(|line| line.ends_with(name)));
    rig.check("a frame that is refused is told", all, failed);
    still.close();
    Ok(())
}

async fn downloads(rig: &Rig, page: Arc<PanePage>) -> Outcome {
    load(&page, &rig.pages.at("/slow-file")).await?;
    // The page counts as loaded a moment before the browser asks where the file goes. A page closed in between
    // leaves the file to the browser, which puts it in the user's own downloads.
    if !until(|| rig.app.done.is_running()).await {
        return Err("the download did not begin".into());
    }
    page.close();
    let is_gone = page.is_destroyed() && page.host().is_some();
    let came = until(|| rig.app.done.all().len() == 2).await;
    let saved = std::fs::metadata(rig.downloads.join("session-check (1).txt"))
        .map(|file| file.len())
        .ok();
    let done = rig.app.done.all();
    rig.check(
        "a file still arrives when its page was closed",
        is_gone && came && done[1] == BrowserDownloadDoneState::Completed && saved == Some(200_000),
        (done, saved),
    );
    let closed = until(|| page.pane().state().is_closed).await;
    rig.check("and then the pane closes", closed, "");
    Ok(())
}

/// A page can close between the moment its address turns out to be a file and the moment the browser asks
/// where that goes. The app still has to be asked.
async fn late_downloads(rig: &Rig) -> Outcome {
    let before = rig.app.done.all().len();
    for round in 1..=5 {
        let page = rig.open().await?;
        let failed_loads = rig.app.failed_loads.load(Ordering::SeqCst);
        let file = page.load(&rig.pages.at("/file"));
        let close = async {
            let heard = until(|| rig.app.failed_loads.load(Ordering::SeqCst) > failed_loads).await;
            page.close();
            heard
        };
        let (_, heard) = tokio::join!(within(file), close);
        let came = until(|| rig.app.done.all().len() == before + round).await;
        if !heard || !came {
            break;
        }
    }
    let ends = rig.app.done.all().split_off(before);
    rig.check(
        "a file that begins as its page closes arrives",
        ends == [BrowserDownloadDoneState::Completed; 5],
        (
            &ends,
            *rig.app
                .longest_wait
                .lock()
                .unwrap_or_else(PoisonError::into_inner),
        ),
    );
    // This one is still loading when it closes, so nothing comes of it.
    let page = rig.open().await?;
    let file = page.load(&rig.pages.at("/late-file"));
    let close = async {
        pause(300).await;
        page.close();
    };
    let (_, ()) = tokio::join!(within(file), close);
    let closed = until(|| page.pane().state().is_closed).await;
    pause(1000).await;
    let all = rig.app.done.all().len();
    rig.check(
        "one that has not begun does not",
        closed && all == before + ends.len(),
        all,
    );
    let strays: Vec<_> = std::fs::read_dir(&rig.strays)?
        .flatten()
        .map(|file| file.file_name())
        .collect();
    rig.check(
        "the browser saved nothing by itself",
        strays == ["session-check.txt"],
        strays,
    );
    Ok(())
}

async fn slowed(rig: &Rig) -> Outcome {
    let page = rig.open().await?;
    let guest = rig.drive(Arc::clone(&page) as Arc<dyn GuestPage>).await?;
    within(page.load(&rig.pages.at("/green"))).await??;
    let request = "(async () => { const start = performance.now(); await fetch('/blue'); \
                   return performance.now() - start; })()";
    let took =
        async || Ok::<_, Box<dyn Error + Send + Sync>>(eval(&guest, request).await?.as_f64());
    let slow = NetworkConditions {
        latency_ms: 800.0,
        ..NO_NETWORK_CONDITIONS
    };
    let usual = took().await?;
    let is_set = within(guest.driver.set_network_conditions(Some(slow))).await?;
    let slowed = took().await?;
    let is_lifted = within(guest.driver.set_network_conditions(None)).await?;
    let after = took().await?;
    rig.check(
        "a slowed network is slow until it is lifted",
        is_set
            && is_lifted
            && usual.is_some_and(|time| time < 700.0)
            && slowed.is_some_and(|time| time >= 780.0)
            && after.is_some_and(|time| time < 700.0),
        (usual, slowed, after),
    );
    page.close();
    Ok(())
}

/// A page an agent slowed, sized and held requests of is as it was before, all at once, when its user takes it back.
async fn let_go(rig: &Rig) -> Outcome {
    let page = rig.open().await?;
    let inputs = Arc::new(AtomicUsize::new(0));
    let counts = Arc::clone(&inputs);
    let hears = tokio::spawn(hear_page_input(page.pane(), move |_| {
        counts.fetch_add(1, Ordering::SeqCst);
        true
    }));
    load(&page, &rig.pages.at("/under-a-frame")).await?;
    let ask = async |code: &str| -> Outcome<Value> {
        let params = json!({ "expression": code, "returnByValue": true, "awaitPromise": true });
        let answer = within(page.pane().send(None, "Runtime.evaluate", params)).await??;
        Ok(answer["result"]["value"].clone())
    };
    let state = "[innerWidth, innerHeight, document.hasFocus()]";
    let before = ask(state).await?;

    let guest = rig.drive(Arc::clone(&page) as Arc<dyn GuestPage>).await?;
    let driver = &guest.driver;
    driver.ensure_focus_emulation();
    let slow = NetworkConditions {
        latency_ms: 2000.0,
        ..NO_NETWORK_CONDITIONS
    };
    let size = DeviceMetrics {
        width: 900.0,
        height: 700.0,
        device_scale_factor: 1.0,
    };
    let held = RequestHoldRule {
        url_contains: "held".to_owned(),
        delay_ms: 30_000.0,
    };
    let is_on = [
        within(driver.ensure_virtual_authenticator()).await?,
        within(driver.set_device_metrics(size)).await?,
        within(driver.set_cpu_throttling_rate(4.0)).await?,
        within(driver.set_network_conditions(Some(slow))).await?,
        within(driver.set_request_holds(vec![held])).await?,
    ];
    let during = ask(state).await?;
    rig.check(
        "a page can be held in every way at once",
        is_on == [true; 5] && during == json!([900, 700, true]),
        (is_on, &during),
    );
    // One request of the page and one that loads a frame of another site. Both wait.
    ask(
        "window.came = []; fetch('/held').then(() => came.push('request'));
         const frame = document.createElement('iframe');
         frame.src = location.origin.replace('127.0.0.1', 'localhost') + '/held-frame';
         frame.onload = () => came.push('frame');
         document.body.append(frame); 0",
    )
    .await?;
    pause(1000).await;
    let waits = ask("came").await?;
    let began = Instant::now();
    driver.let_go();
    let after = ask(state).await?;
    let mut came = Value::Null;
    while began.elapsed().as_secs() < 5 && came.as_array().is_none_or(|came| came.len() < 2) {
        pause(20).await;
        came = ask("came").await?;
    }
    let took = began.elapsed();
    rig.check(
        "let go, it has its size and its focus back",
        after == before,
        (&before, &after),
    );
    rig.check(
        "and what was held goes on at once",
        waits == json!([]) && came.as_array().is_some_and(|came| came.len() == 2),
        (waits, came, took),
    );

    let mut events = page
        .pane()
        .events(&[
            "Runtime.consoleAPICalled",
            "Network.requestWillBeSent",
            "DOM.documentUpdated",
            "Fetch.requestPaused",
            "Target.attachedToTarget",
        ])
        .await?;
    let loaded = "new Promise((done) => {
        const start = performance.now();
        console.log('unheard');
        const frame = document.createElement('iframe');
        frame.src = location.origin.replace('127.0.0.1', 'localhost') + '/held-again';
        frame.onload = async () => { await fetch('/held'); done(performance.now() - start); };
        document.body.append(frame);
    })";
    let usual = ask(loaded).await?;
    let heard = tokio::time::timeout(std::time::Duration::from_millis(300), events.recv()).await;
    rig.check(
        "nobody listens to it, and nothing is slow",
        heard.is_err() && usual.as_f64().is_some_and(|time| time < 1500.0),
        (usual, heard.ok().flatten().map(|event| event.method)),
    );
    load(&page, &rig.pages.at("/green")).await?;
    // A page gets no mouse before it has drawn once.
    pause(500).await;
    let pressed = inputs.load(Ordering::SeqCst);
    for kind in ["mousePressed", "mouseReleased"] {
        let click = json!({ "type": kind, "x": 50, "y": 50, "button": "left", "clickCount": 1 });
        within(page.pane().send(None, "Input.dispatchMouseEvent", click)).await??;
    }
    let is_heard = until(|| inputs.load(Ordering::SeqCst) == pressed + 1).await;
    rig.check("the user's press is still heard", is_heard, ());

    let is_back = driver.attach();
    within(driver.wait_for_dialog_interception()).await?;
    let answers = eval(&guest, "console.log('heard'), confirm('again')").await?;
    let is_listed = until(|| driver.console_entries().len() == 1).await;
    let is_slowed = driver.throttle_state().is_none_or(|state| {
        state.network.is_some()
            || state.cpu_throttling_rate > 1.0
            || !state.request_hold_rules.is_empty()
    });
    rig.check(
        "and the next agent finds a page to work on",
        is_back && answers == false && is_listed && !is_slowed,
        (answers, driver.console_entries().len(), is_slowed),
    );
    page.close();
    within(hears).await??;
    Ok(())
}

/// The page hears them too, as in the original, and the browser goes nowhere by itself.
async fn side_buttons(rig: &Rig) -> Outcome {
    let page = rig.open().await?;
    let told = Arc::new(Mutex::new(Vec::new()));
    let inputs = Arc::new(AtomicUsize::new(0));
    let (tells, counts) = (Arc::clone(&told), Arc::clone(&inputs));
    let hears = hear_page_input(page.pane(), move |input| {
        let PageInput::Side(press) = input else {
            counts.fetch_add(1, Ordering::SeqCst);
            return true;
        };
        tells.lock().is_ok_and(|mut told| {
            told.push((press.side, press.is_down));
            true
        })
    });
    let hears = tokio::spawn(hears);
    load(&page, &rig.pages.at("/green")).await?;
    let guest = rig.drive(Arc::clone(&page) as Arc<dyn GuestPage>).await?;
    let own = load(&page, &rig.pages.at("/blue")).await?;
    let count = "window.sides = 0; addEventListener('pointerdown', (event) => event.preventDefault(), true); \
                 addEventListener('auxclick', () => window.sides += 1); typeof tellSideButton";
    let is_seen = eval(&guest, count).await?;
    // A page gets no mouse before it has drawn once.
    pause(500).await;
    let press = async |kind: &str, button: &str, buttons: u32| {
        let params = json!({ "type": kind, "x": 50, "y": 50, "button": button, "buttons": buttons, "clickCount": 1 });
        within(page.pane().send(None, "Input.dispatchMouseEvent", params)).await
    };
    for (button, bit) in [("back", 8), ("forward", 16), ("left", 1)] {
        press("mousePressed", button, bit).await??;
        press("mouseReleased", button, 0).await??;
    }
    pause(300).await;
    let before = inputs.load(Ordering::SeqCst);
    press("mousePressed", "left", 1).await??;
    press("mouseReleased", "left", 0).await??;
    pause(300).await;
    let key = json!({ "type": "keyDown", "key": "a", "code": "KeyA", "text": "a", "windowsVirtualKeyCode": 65 });
    within(page.pane().send(None, "Input.dispatchKeyEvent", key)).await??;
    pause(300).await;
    let after = inputs.load(Ordering::SeqCst);
    rig.check(
        "each press and each letter is told once, however fast they come, and not which it was",
        before == 3 && after == before + 2,
        (before, after),
    );
    press("mousePressed", "back", 8).await??;
    pause(300).await;
    let still_there = page.url().unwrap_or_default();
    let clicks = eval(
        &guest,
        "document.dispatchEvent(new MouseEvent('mouseleave')); window.sides",
    )
    .await?;
    pause(300).await;
    // Five, or the page let go of the button with an event of its own.
    let count = told.lock().map(|told| told.len()).unwrap_or_default();
    load(&page, &rig.pages.at("/green")).await?;
    pause(300).await;
    let heard = told.lock().map(|told| told.clone()).unwrap_or_default();
    let expected = [
        (Side::Back, true),
        (Side::Back, false),
        (Side::Forward, true),
        (Side::Forward, false),
        (Side::Back, true),
        (Side::Back, false),
    ];
    rig.check(
        "the side buttons are told, though the page cancels them, and one that is held comes up when the page goes",
        heard == expected && count == 5,
        (count, &heard),
    );
    rig.check(
        "the page cannot see who tells them",
        is_seen == "undefined",
        &is_seen,
    );
    rig.check(
        "the page hears them too, and stays",
        still_there == rig.pages.at("/blue"),
        (own, still_there, clicks),
    );
    // Released over a frame of another site, which hears its own mouse.
    let framed = rig.pages.at("/under-a-frame");
    load(&page, &framed).await?;
    pause(500).await;
    press("mousePressed", "back", 8).await??;
    press("mouseReleased", "back", 0).await??;
    pause(500).await;
    let still_there = page.url().unwrap_or_default();
    rig.check(
        "a side button over a frame of another site leaves the page too",
        still_there == framed,
        &still_there,
    );
    page.close();
    let ends = within(hears).await;
    rig.check("the listening ends with the pane", ends.is_ok(), ());
    Ok(())
}

async fn middle_click(rig: &Rig) -> Outcome {
    let page = rig.open().await?;
    let guest = rig.drive(Arc::clone(&page) as Arc<dyn GuestPage>).await?;
    within(page.load(&rig.pages.at("/link"))).await??;
    let popups = || rig.app.popups.load(Ordering::SeqCst);
    let clicked = within(
        guest
            .driver
            .click("a", SelectorMatch::default(), ClickButton::Middle),
    )
    .await??;
    pause(500).await;
    rig.check(
        "an agent's middle click opens no window",
        clicked && popups() == 0,
        popups(),
    );
    // Past the second in which a new window counts as the agent's. This click does not go through the page,
    // so it is the user's.
    pause(1000).await;
    for (kind, held) in [("mousePressed", 4), ("mouseReleased", 0)] {
        let click = json!({
            "type": kind, "x": 50, "y": 50, "button": "middle", "buttons": held, "clickCount": 1,
        });
        within(page.pane().send(None, "Input.dispatchMouseEvent", click)).await??;
    }
    let asked = until(|| popups() == 1).await;
    rig.check("and the user's own asks for one", asked, popups());
    page.close();
    Ok(())
}
