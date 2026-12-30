//! The browser's cookie jars, asked through a page of theirs.

use std::sync::Arc;
use std::time::{Duration, UNIX_EPOCH};

use kangentic_browser_pane::{
    PaneError, PaneSystem, Place, ProcessFailureReason, ProcessKind, ProfileName, Rect,
    SavedProfile, WindowHandle,
};
use kangentic_browser_sessions::cookies::{
    Cookie, CookieCopyFilter, CookieDetails, CookieJar, CookieJarError, CookieSameSite,
    cookie_to_set_details, copy_cookies,
};
use kangentic_browser_sessions::jar_seeder::CookieJars;
use kangentic_browser_sessions::jar_sweep::{SavedJar, SavedJars};
use kangentic_browser_sessions::pane_jars::{PaneCookieJars, PaneSavedJars};
use kangentic_browser_sessions::pane_page::{PaneApp, PanePage};
use kangentic_browser_sessions::pane_pages::{HiddenPageHost, PageRequest};
use serde_json::{Value, json};
use tokio::time::{Instant, sleep};

use crate::fake_panes::PaneWorld;

const JAR: &str = "persist:kng-p1-terminals";

fn jar(world: &PaneWorld) -> Arc<dyn CookieJar> {
    let host = Arc::clone(&world.app) as Arc<dyn HiddenPageHost>;
    PaneCookieJars::new(Arc::clone(&world.pages), host).jar(JAR)
}

async fn open_page(world: &PaneWorld) -> Arc<PanePage> {
    let request = PageRequest {
        jar: JAR.to_owned(),
        place: Place {
            window: WindowHandle(1),
            bounds: Rect::new(0, 0, 800, 600),
            is_shown: true,
        },
        app: Arc::clone(&world.app) as Arc<dyn PaneApp>,
    };
    world.pages.open(request).await.unwrap()
}

fn answers(world: &PaneWorld, method: &'static str, answer: Result<Value, PaneError>) {
    world.panes.answers.lock().unwrap().insert(method, answer);
}

fn saved_cookies() -> Value {
    json!({ "cookies": [
        { "name": "sid", "value": "1", "domain": ".example.com", "path": "/app", "expires": 1_800_000_000.5,
          "httpOnly": true, "secure": true, "session": false, "sameSite": "None" },
        { "name": "theme", "value": "", "domain": "example.com", "path": "/", "expires": -1,
          "httpOnly": false, "secure": false, "session": true },
    ] })
}

#[tokio::test(start_paused = true)]
async fn cookies_are_read_through_a_page_that_uses_the_jar() {
    let world = PaneWorld::new();
    answers(&world, "Network.getAllCookies", Ok(saved_cookies()));
    let page = open_page(&world).await;
    let jar = jar(&world);
    assert!(jar.is_open());
    let expected = [
        Cookie {
            name: "sid".to_owned(),
            value: "1".to_owned(),
            domain: Some(".example.com".to_owned()),
            path: Some("/app".to_owned()),
            secure: true,
            http_only: true,
            host_only: false,
            same_site: CookieSameSite::NoRestriction,
            expiration_date: Some(1_800_000_000.5),
        },
        Cookie {
            name: "theme".to_owned(),
            value: String::new(),
            domain: Some("example.com".to_owned()),
            path: Some("/".to_owned()),
            secure: false,
            http_only: false,
            host_only: true,
            same_site: CookieSameSite::Unspecified,
            expiration_date: None,
        },
    ];
    assert_eq!(jar.cookies().await.unwrap(), expected);
    assert_eq!(world.panes.count(), 1);
    page.close();
    assert!(!jar.is_open());
}

fn details() -> CookieDetails {
    CookieDetails {
        url: "https://example.com/".to_owned(),
        name: "sid".to_owned(),
        value: "1".to_owned(),
        path: "/".to_owned(),
        secure: true,
        http_only: false,
        same_site: CookieSameSite::Unspecified,
        domain: None,
        expiration_date: None,
    }
}

#[tokio::test(start_paused = true)]
async fn a_cookie_is_written_as_it_was() {
    let world = PaneWorld::new();
    answers(&world, "Network.setCookie", Ok(json!({ "success": true })));
    let jar = jar(&world);
    jar.set(details()).await.unwrap();
    jar.set(CookieDetails {
        same_site: CookieSameSite::Strict,
        domain: Some(".example.com".to_owned()),
        expiration_date: Some(1_800_000_000.0),
        ..details()
    })
    .await
    .unwrap();
    // A cookie for one host only has no domain, and one for this run no end.
    let plain = json!({ "url": "https://example.com/", "name": "sid", "value": "1", "path": "/",
        "secure": true, "httpOnly": false });
    let mut full = plain.clone();
    full["sameSite"] = json!("Strict");
    full["domain"] = json!(".example.com");
    full["expires"] = json!(1_800_000_000.0);
    // The browser would make this one secure at an https address, and an http site would never get it.
    jar.set(CookieDetails {
        secure: false,
        ..details()
    })
    .await
    .unwrap();
    let mut insecure = plain.clone();
    insecure["url"] = json!("http://example.com/");
    insecure["secure"] = json!(false);
    assert_eq!(
        world.panes.at(0).sent("Network.setCookie"),
        [plain, full, insecure]
    );

    world
        .panes
        .at(0)
        .answer("Network.setCookie", Ok(json!({ "success": false })));
    let refusal = CookieJarError("the browser refused the cookie".to_owned());
    assert_eq!(jar.set(details()).await, Err(refusal));
}

#[tokio::test(start_paused = true)]
async fn a_jar_without_a_page_gets_one_hidden_page_for_a_moment() {
    let world = PaneWorld::new();
    answers(&world, "Network.getAllCookies", Ok(saved_cookies()));
    let jar = jar(&world);
    let (first, second) = tokio::join!(jar.cookies(), jar.cookies());
    assert_eq!((first.unwrap().len(), second.unwrap().len()), (2, 2));
    assert!(!jar.is_open());
    let pane = world.panes.at(0);
    let place = Place {
        window: WindowHandle(7),
        bounds: Rect::new(0, 0, 1, 1),
        is_shown: false,
    };
    assert_eq!((world.panes.count(), pane.place), (1, place));
    sleep(Duration::from_secs(4)).await;
    jar.cookies().await.unwrap();
    sleep(Duration::from_secs(4)).await;
    assert!(pane.did().is_empty());
    sleep(Duration::from_secs(2)).await;
    assert_eq!(pane.did(), ["close"]);
    jar.cookies().await.unwrap();
    assert_eq!(world.panes.count(), 2);
}

#[tokio::test(start_paused = true)]
async fn the_hidden_page_stays_while_a_command_runs() {
    let world = PaneWorld::new();
    answers(&world, "Network.setCookie", Ok(json!({ "success": true })));
    let jar = jar(&world);
    jar.set(details()).await.unwrap();
    let pane = world.panes.at(0);
    pane.hold("Network.getAllCookies");
    let (slow, quick, ()) = tokio::join!(jar.cookies(), jar.set(details()), async {
        sleep(Duration::from_secs(8)).await;
        assert!(pane.did().is_empty());
        pane.answer_held(&saved_cookies());
    });
    assert_eq!((slow.unwrap().len(), quick), (2, Ok(())));
    // One that nobody waits for any more keeps it no longer.
    let given_up = tokio::time::timeout(Duration::from_secs(1), jar.cookies()).await;
    assert!(given_up.is_err());
    sleep(Duration::from_secs(4)).await;
    assert!(pane.did().is_empty());
    sleep(Duration::from_secs(2)).await;
    assert_eq!(pane.did(), ["close"]);
}

/// The browser drops a cookie with no end when the jar's last page closed. In the original it lasts as long as
/// the app.
#[tokio::test(start_paused = true)]
async fn a_cookie_of_this_run_outlives_the_jars_last_page() {
    let world = PaneWorld::new();
    answers(&world, "Network.getAllCookies", Ok(saved_cookies()));
    answers(&world, "Network.setCookie", Ok(json!({ "success": true })));
    let host = Arc::clone(&world.app) as Arc<dyn HiddenPageHost>;
    let jars = PaneCookieJars::new(Arc::clone(&world.pages), host);
    let page = open_page(&world).await;
    jars.jar(JAR).cookies().await.unwrap();
    jars.jar(JAR).set(details()).await.unwrap();
    page.close();
    let theme = json!({ "url": "https://example.com/", "name": "theme", "value": "", "path": "/",
        "secure": false, "httpOnly": false });
    let mut theme_written = theme;
    theme_written["url"] = json!("http://example.com/");
    let written = world.panes.at(0).sent("Network.setCookie");

    // The one with an end is on the disk, and one that is still there is left alone.
    let mut left = saved_cookies();
    left["cookies"].as_array_mut().unwrap().truncate(1);
    answers(&world, "Network.getAllCookies", Ok(left));
    jars.jar(JAR).cookies().await.unwrap();
    assert_eq!(
        world.panes.at(1).sent("Network.setCookie"),
        [theme_written, written[0].clone()]
    );

    // What the page took out itself stays out, and so does what an emptied jar held.
    sleep(Duration::from_secs(6)).await;
    jars.jar(JAR).set(details()).await.unwrap();
    assert_eq!(world.panes.at(2).sent("Network.setCookie").len(), 1);
    jars.forget(JAR);
    sleep(Duration::from_secs(6)).await;
    jars.jar(JAR).cookies().await.unwrap();
    assert!(world.panes.at(3).sent("Network.setCookie").is_empty());
}

/// The browser can refuse to take one back, or not answer in time. The next page of the jar tries it again.
#[tokio::test(start_paused = true)]
async fn a_cookie_that_was_not_put_back_is_not_forgotten() {
    let world = PaneWorld::new();
    let empty = Ok(json!({ "cookies": [] }));
    answers(&world, "Network.getAllCookies", empty);
    answers(&world, "Network.setCookie", Ok(json!({ "success": true })));
    let host = Arc::clone(&world.app) as Arc<dyn HiddenPageHost>;
    let jars = PaneCookieJars::new(Arc::clone(&world.pages), host);
    jars.jar(JAR).set(details()).await.unwrap();
    let sent = world.panes.at(0).sent("Network.setCookie");
    sleep(Duration::from_secs(6)).await;

    // Each of these pages has no cookie, and what it holds is read after the try.
    let refusals = [
        ("Network.setCookie", Err(PaneError::PageCrashed)),
        ("Network.setCookie", Ok(json!({ "success": false }))),
        ("Network.setCookie", Ok(json!({ "success": true }))),
    ];
    for (place, (method, answer)) in refusals.into_iter().enumerate() {
        answers(&world, method, answer);
        jars.jar(JAR).cookies().await.unwrap();
        assert_eq!(world.panes.at(place + 1).sent(method), sent, "{place}");
        sleep(Duration::from_secs(6)).await;
    }

    // The last page took it, and then its site took it out. It stays out.
    jars.jar(JAR).cookies().await.unwrap();
    assert!(world.panes.at(4).sent("Network.setCookie").is_empty());
}

/// Two cookies of this run. The browser has lost both, and refuses to take them back.
async fn two_lost(world: &PaneWorld) -> PaneCookieJars {
    answers(world, "Network.getAllCookies", Ok(json!({ "cookies": [] })));
    answers(world, "Network.setCookie", Ok(json!({ "success": true })));
    let host = Arc::clone(&world.app) as Arc<dyn HiddenPageHost>;
    let jars = PaneCookieJars::new(Arc::clone(&world.pages), host);
    for name in ["sid", "theme"] {
        jars.jar(JAR).set(named(name)).await.unwrap();
    }
    sleep(Duration::from_secs(6)).await;
    answers(world, "Network.setCookie", Ok(json!({ "success": false })));
    jars.jar(JAR).cookies().await.unwrap();
    assert_eq!(tried(world, 1), ["sid", "theme"]);
    jars
}

fn named(name: &str) -> CookieDetails {
    CookieDetails {
        name: name.to_owned(),
        ..details()
    }
}

/// The cookies that a page was asked to take back.
fn tried(world: &PaneWorld, page: usize) -> Vec<String> {
    let sent = world.panes.at(page).sent("Network.setCookie");
    let names = sent.iter().map(|cookie| cookie["name"].as_str().unwrap());
    names.map(str::to_owned).collect()
}

/// What the browser holds, with an end or without one.
fn held(name: &str, expires: f64) -> Value {
    json!({ "cookies": [{ "name": name, "value": "2", "domain": "example.com", "path": "/", "expires": expires,
        "secure": true, "httpOnly": false }] })
}

/// The site has signed the user in again meanwhile, so the old cookie must not come back over the new one.
#[tokio::test(start_paused = true)]
async fn a_lost_cookie_that_its_site_set_again_is_no_longer_missing() {
    for expires in [-1.0, 1_800_000_000.0] {
        let world = PaneWorld::new();
        let jars = two_lost(&world).await;
        world
            .panes
            .at(1)
            .answer("Network.getAllCookies", Ok(held("sid", expires)));
        jars.jar(JAR).cookies().await.unwrap();
        sleep(Duration::from_secs(6)).await;
        // The browser drops a cookie without an end with its last page, and that one is a cookie of this run again.
        jars.jar(JAR).cookies().await.unwrap();
        let expected: &[&str] = if expires < 0.0 {
            &["sid", "theme"]
        } else {
            &["theme"]
        };
        assert_eq!(tried(&world, 2), expected, "{expires}");
        let sent = world.panes.at(2).sent("Network.setCookie");
        let sid = sent.iter().find(|cookie| cookie["name"] == "sid");
        assert!(sid.is_none_or(|sid| sid["value"] == "2"), "{sent:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_lost_cookie_that_was_written_or_forgotten_is_no_longer_missing() {
    let world = PaneWorld::new();
    let jars = two_lost(&world).await;
    world
        .panes
        .at(1)
        .answer("Network.setCookie", Ok(json!({ "success": true })));
    let with_end = CookieDetails {
        expiration_date: Some(1_800_000_000.0),
        ..named("sid")
    };
    jars.jar(JAR).set(with_end).await.unwrap();
    jars.jar(JAR).cookies().await.unwrap();
    sleep(Duration::from_secs(6)).await;
    jars.jar(JAR).cookies().await.unwrap();
    assert_eq!(tried(&world, 2), ["theme"]);

    jars.forget(JAR);
    jars.jar(JAR).cookies().await.unwrap();
    sleep(Duration::from_secs(6)).await;
    jars.jar(JAR).cookies().await.unwrap();
    assert!(tried(&world, 3).is_empty());
}

/// The browser has one of the two when the jar's next page opens, and never answers for the other. What it has and then
/// takes out stays out.
#[tokio::test(start_paused = true)]
async fn a_cookie_that_is_there_is_not_missing_although_another_one_hangs() {
    let world = PaneWorld::new();
    let jars = two_lost(&world).await;
    sleep(Duration::from_secs(6)).await;
    let page = open_page(&world).await;
    let pane = world.panes.at(2);
    pane.answer("Network.getAllCookies", Ok(held("sid", -1.0)));
    pane.hold("Network.setCookie");
    jars.put_back(JAR, &page).await;
    assert_eq!(tried(&world, 2), ["theme"]);
    pane.answer("Network.getAllCookies", Ok(json!({ "cookies": [] })));
    jars.jar(JAR).cookies().await.unwrap();
    page.close();
    jars.jar(JAR).cookies().await.unwrap();
    assert_eq!(tried(&world, 3), ["theme"]);
}

/// A page that cannot say what it holds is asked nothing more, and the next one gets all of them.
#[tokio::test(start_paused = true)]
async fn cookies_stay_missing_when_the_page_cannot_be_read() {
    let world = PaneWorld::new();
    let jars = two_lost(&world).await;
    sleep(Duration::from_secs(6)).await;
    let page = open_page(&world).await;
    world
        .panes
        .at(2)
        .answer("Network.getAllCookies", Err(PaneError::PageCrashed));
    jars.put_back(JAR, &page).await;
    assert!(tried(&world, 2).is_empty());
    page.close();
    jars.jar(JAR).cookies().await.unwrap();
    assert_eq!(tried(&world, 3), ["sid", "theme"]);
}

/// The page of a task comes a moment after the first question about its jar. No hidden page is opened beside it.
#[tokio::test(start_paused = true)]
async fn a_jar_whose_page_is_on_its_way_is_asked_through_that_page() {
    let world = PaneWorld::new();
    answers(&world, "Network.getAllCookies", Ok(saved_cookies()));
    answers(&world, "Network.setCookie", Ok(json!({ "success": true })));
    let host = Arc::clone(&world.app) as Arc<dyn HiddenPageHost>;
    let jars = PaneCookieJars::new(Arc::clone(&world.pages), host);
    // An earlier page of the jar leaves a cookie of this run behind.
    let earlier = open_page(&world).await;
    jars.jar(JAR).set(details()).await.unwrap();
    earlier.close();

    let coming = world.pages.page_is_coming(JAR).unwrap();
    let opens = async {
        sleep(Duration::from_millis(100)).await;
        let page = open_page(&world).await;
        jars.put_back(JAR, &page).await;
        drop(coming);
        page
    };
    let jar = jars.jar(JAR);
    let (_page, cookies) = tokio::join!(opens, jar.cookies());
    assert_eq!(cookies.unwrap().len(), 2);
    assert_eq!(world.panes.count(), 2);
    let page = world.panes.at(1);
    assert_eq!(
        page.sent("Network.setCookie").len(),
        1,
        "the cookie of this run is back"
    );
    // Once to see what is missing, before anybody else is answered, and once for the question.
    assert_eq!(page.sent("Network.getAllCookies").len(), 2);

    // One that never comes holds nobody up for ever.
    let _never = world.pages.page_is_coming("persist:kng-p1-other").unwrap();
    let began = Instant::now();
    jars.jar("persist:kng-p1-other").cookies().await.unwrap();
    assert_eq!(
        (world.panes.count(), began.elapsed()),
        (3, Duration::from_secs(10))
    );
}

/// A page made ahead and the one a person asked for can both be on their way.
#[tokio::test(start_paused = true)]
async fn a_jar_waits_for_every_page_on_its_way() {
    let world = PaneWorld::new();
    answers(&world, "Network.getAllCookies", Ok(saved_cookies()));
    let first = world.pages.page_is_coming(JAR).unwrap();
    let second = world.pages.page_is_coming(JAR).unwrap();
    let opens = async {
        drop(second);
        sleep(Duration::from_millis(100)).await;
        let page = open_page(&world).await;
        drop(first);
        page
    };
    let jar = jar(&world);
    let (_page, cookies) = tokio::join!(opens, jar.cookies());
    assert_eq!((cookies.unwrap().len(), world.panes.count()), (2, 1));
}

/// Two cookies can have one name, and the later one has to win.
#[tokio::test(start_paused = true)]
async fn cookies_that_wait_for_a_page_are_written_in_their_order() {
    let world = PaneWorld::new();
    answers(&world, "Network.setCookie", Ok(json!({ "success": true })));
    let names: Vec<_> = (0..200).map(|number| format!("sign-in-{number}")).collect();
    let cookies: Vec<_> = names
        .iter()
        .map(|name| json!({ "name": name, "value": "", "domain": ".example.com", "path": "/", "secure": true }))
        .collect();
    answers(
        &world,
        "Network.getAllCookies",
        Ok(json!({ "cookies": cookies })),
    );
    let host = Arc::clone(&world.app) as Arc<dyn HiddenPageHost>;
    let jars = PaneCookieJars::new(Arc::clone(&world.pages), host);
    let source = jars.jar("persist:kng-p1-identity");
    let coming = world.pages.page_is_coming(JAR).unwrap();
    let opens = async {
        sleep(Duration::from_millis(100)).await;
        let page = open_page(&world).await;
        drop(coming);
        page
    };
    let (target, filter) = (jars.jar(JAR), CookieCopyFilter::default());
    let (_page, copied) = tokio::join!(opens, copy_cookies(&*source, &*target, &filter, 0));
    assert_eq!(copied.unwrap().copied, 200);
    let written = world.panes.at(1).sent("Network.setCookie");
    let written: Vec<_> = written
        .iter()
        .map(|cookie| cookie["name"].clone())
        .collect();
    assert_eq!(written, names);
}

#[tokio::test(start_paused = true)]
async fn a_hidden_page_that_crashed_is_replaced() {
    let world = PaneWorld::new();
    answers(&world, "Network.getAllCookies", Ok(saved_cookies()));
    let jar = jar(&world);
    jar.cookies().await.unwrap();
    let crashed = world.panes.at(0);
    crashed.fails(ProcessKind::Page, ProcessFailureReason::Crashed);
    crashed.answer("Network.getAllCookies", Err(PaneError::PageCrashed));
    assert_eq!(jar.cookies().await.unwrap().len(), 2);
    assert_eq!(
        (world.panes.count(), crashed.did()),
        (2, vec!["close".to_owned()])
    );
}

#[tokio::test(start_paused = true)]
async fn a_jar_that_does_not_answer_says_so() {
    let world = PaneWorld::new();
    let _page = open_page(&world).await;
    world.panes.at(0).hold("Network.getAllCookies");
    let began = Instant::now();
    let error = jar(&world).cookies().await.unwrap_err();
    assert_eq!(error, CookieJarError("no answer in 10000 ms".to_owned()));
    assert_eq!(began.elapsed(), Duration::from_secs(10));

    let host = Arc::clone(&world.app) as Arc<dyn HiddenPageHost>;
    let unknown = PaneCookieJars::new(Arc::clone(&world.pages), host).jar("persist:../elsewhere");
    assert!(!unknown.is_open() && unknown.cookies().await.is_err());
}

#[tokio::test(start_paused = true)]
async fn a_page_that_closes_just_then_does_not_lose_the_answer() {
    let world = PaneWorld::new();
    answers(&world, "Network.getAllCookies", Ok(saved_cookies()));
    let _page = open_page(&world).await;
    world
        .panes
        .at(0)
        .answer("Network.getAllCookies", Err(PaneError::Closed));
    assert_eq!(jar(&world).cookies().await.unwrap().len(), 2);
    assert_eq!(world.panes.count(), 2);
    // Nor does the question whose answer nobody waits for at first.
    let asked = jar(&world).ask_cookies().await.unwrap();
    assert_eq!(asked.await.unwrap().len(), 2);
}

#[tokio::test(start_paused = true)]
async fn the_jars_on_disk_are_the_browsers_profiles() {
    let world = PaneWorld::new();
    let name = ProfileName::from_jar("kng-p1-terminals").unwrap();
    *world.panes.saved.lock().unwrap() = vec![
        SavedProfile {
            name: name.clone(),
            modified: Some(UNIX_EPOCH + Duration::from_millis(1_767_225_600_123)),
        },
        SavedProfile {
            name,
            modified: None,
        },
    ];
    let jars = PaneSavedJars(Arc::clone(&world.panes) as Arc<dyn PaneSystem>);
    let named = |modified_at| SavedJar {
        name: "kng-p1-terminals".to_owned(),
        modified_at,
    };
    assert_eq!(
        jars.saved().unwrap(),
        [named(Some(1_767_225_600_123)), named(None)]
    );
    jars.delete("kng-p1-terminals").await.unwrap();
    assert!(jars.delete("../elsewhere").await.is_err());
    assert_eq!(*world.panes.deleted.lock().unwrap(), ["kng-p1-terminals"]);
    *world.panes.refuses.lock().unwrap() = Some(PaneError::Unavailable);
    assert!(jars.saved().is_err());
}

/// A sign-in that changes its rule on the way to another jar is sent to other sites, or to none.
#[tokio::test(start_paused = true)]
async fn a_cookie_keeps_its_same_site_rule_from_jar_to_jar() {
    let world = PaneWorld::new();
    let rules = [
        (Some("None"), CookieSameSite::NoRestriction),
        (Some("Lax"), CookieSameSite::Lax),
        (Some("Strict"), CookieSameSite::Strict),
        (None, CookieSameSite::Unspecified),
    ];
    let cookies: Vec<_> = rules
        .iter()
        .enumerate()
        .map(|(number, (word, _))| {
            let mut cookie = json!({ "name": format!("sid-{number}"), "value": "1", "domain": ".example.com",
                "path": "/", "secure": true });
            if let Some(word) = word {
                cookie["sameSite"] = json!(word);
            }
            cookie
        })
        .collect();
    answers(
        &world,
        "Network.getAllCookies",
        Ok(json!({ "cookies": cookies })),
    );
    answers(&world, "Network.setCookie", Ok(json!({ "success": true })));
    let jar = jar(&world);
    let read = jar.cookies().await.unwrap();
    let said: Vec<_> = read.iter().map(|cookie| cookie.same_site).collect();
    assert_eq!(said, rules.map(|(_, rule)| rule));
    for cookie in &read {
        jar.set(cookie_to_set_details(cookie, 0).unwrap())
            .await
            .unwrap();
    }
    let written = world.panes.at(0).sent("Network.setCookie");
    let written: Vec<_> = written
        .iter()
        .map(|cookie| cookie.get("sameSite").and_then(Value::as_str))
        .collect();
    assert_eq!(written, rules.map(|(word, _)| word));
}

/// What the answer holds is what the jar held at the question. A copy compares it with what comes later.
#[tokio::test(start_paused = true)]
async fn a_jar_without_a_page_is_read_before_the_question_is_over() {
    let world = PaneWorld::new();
    answers(&world, "Network.getAllCookies", Ok(saved_cookies()));
    let asked = jar(&world).ask_cookies().await.unwrap();
    assert_eq!(world.panes.count(), 1);
    assert_eq!(world.panes.at(0).sent("Network.getAllCookies").len(), 1);
    assert_eq!(asked.await.unwrap().len(), 2);
}

#[tokio::test(start_paused = true)]
async fn a_jar_with_no_usable_name_holds_nobody_up_and_writes_nothing() {
    let world = PaneWorld::new();
    let host = Arc::clone(&world.app) as Arc<dyn HiddenPageHost>;
    let jars = PaneCookieJars::new(Arc::clone(&world.pages), host);
    let page = open_page(&world).await;
    let made = world.panes.count();
    let began = Instant::now();
    jars.jar("persist:../elsewhere").until_ready().await;
    jars.put_back("persist:../elsewhere", &page).await;
    assert_eq!(
        (began.elapsed(), world.panes.count()),
        (Duration::ZERO, made)
    );
    assert!(
        world
            .panes
            .at(made - 1)
            .sent("Network.setCookie")
            .is_empty()
    );
}
