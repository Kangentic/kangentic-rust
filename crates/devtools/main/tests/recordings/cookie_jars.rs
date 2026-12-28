//! The cases of `tests/unit/cookie-jar-routes.test.ts`, and the answers whole.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use kangentic_agent_common::Platform;
use kangentic_browser_sessions::cookies::{
    Cookie, CookieDetails, CookieJar, CookieJarError, CookieSameSite, JarReply,
};
use kangentic_devtools::cookie_jars::{BrowserProfiles, CookieJars};
use kangentic_devtools::reply::Reply;
use serde_json::{Value, json};

use crate::fakes::{At, START, memory};

const JAR: &str = "persist:kng-one";
const OTHER_JAR: &str = "persist:kng-two";

#[derive(Default)]
struct Jar {
    cookies: Mutex<Vec<Cookie>>,
    set: Mutex<Vec<CookieDetails>>,
}

impl CookieJar for Jar {
    fn is_open(&self) -> bool {
        true
    }

    fn cookies(&self) -> JarReply<Vec<Cookie>> {
        let cookies = self.cookies.lock().unwrap().clone();
        Box::pin(async { Ok(cookies) })
    }

    fn set(&self, details: CookieDetails) -> JarReply<()> {
        self.set.lock().unwrap().push(details);
        Box::pin(async { Ok(()) })
    }

    fn flush(&self) -> JarReply<()> {
        Box::pin(async { Ok(()) })
    }
}

#[derive(Default)]
struct Profiles {
    one: Arc<Jar>,
    two: Arc<Jar>,
    opened: Mutex<Vec<String>>,
}

impl BrowserProfiles for Profiles {
    fn open(&self, partition: &str) -> Result<Arc<dyn CookieJar>, CookieJarError> {
        self.opened.lock().unwrap().push(partition.to_owned());
        match partition {
            JAR => Ok(Arc::clone(&self.one) as Arc<dyn CookieJar>),
            OTHER_JAR => Ok(Arc::clone(&self.two) as Arc<dyn CookieJar>),
            _ => Err(CookieJarError("partition explosion".to_owned())),
        }
    }
}

fn cookie(name: &str, domain: &str) -> Cookie {
    Cookie {
        name: name.to_owned(),
        value: "secret\u{1F511}".to_owned(),
        domain: Some(domain.to_owned()),
        path: Some("/".to_owned()),
        secure: true,
        http_only: true,
        host_only: false,
        same_site: CookieSameSite::Lax,
        expiration_date: Some(2_000_000_000.5),
    }
}

/// Two jars, of which only the first has a folder.
fn jars() -> (CookieJars, Arc<Profiles>) {
    let profiles = Arc::new(Profiles::default());
    let mut session = cookie("theme", "app.test");
    (session.expiration_date, session.path) = (None, None);
    let cookies = vec![
        cookie("SID", ".example.com"),
        session,
        cookie("dev", "localhost"),
    ];
    *profiles.one.cookies.lock().unwrap() = cookies;
    let folder = "/data/Partitions/kng-one/Cookies".to_owned();
    let jars = CookieJars {
        profiles: Arc::clone(&profiles) as Arc<dyn BrowserProfiles>,
        files: memory(&BTreeMap::from([(folder, String::new())])),
        clock: Arc::new(At(START)),
        platform: Platform::Linux,
        user_data: "/data".to_owned(),
    };
    (jars, profiles)
}

fn body(reply: Reply) -> Value {
    assert_eq!(reply.status, 200);
    reply.body.unwrap()
}

fn refusal(reply: &Reply) -> (u16, &str, &str) {
    let error = &reply.body.as_ref().unwrap()["error"];
    let text = |key: &str| error[key].as_str().unwrap();
    (reply.status, text("kind"), text("detail"))
}

#[tokio::test]
async fn lists_a_jar_and_shows_a_value_only_when_asked() {
    let (jars, _) = jars();
    let input = json!({ "partition": JAR, "domains": ["example.com", "app.test"] });
    let listed = body(jars.list(&input).await);
    // In the order of the original, whose `undefined` value leaves no key.
    let text = r#"{"ok":true,"partition":"persist:kng-one","existedOnDisk":true,"count":2,"cookies":[{"name":"SID","domain":".example.com","path":"/","secure":true,"httpOnly":true,"sameSite":"lax","session":false,"expirationDate":2000000000.5,"hostOnly":false,"valueLength":8},{"name":"theme","domain":"app.test","path":null,"secure":true,"httpOnly":true,"sameSite":"lax","session":true,"expirationDate":null,"hostOnly":false,"valueLength":8}]}"#;
    assert_eq!(listed.to_string(), text);

    let with_values = json!({ "partition": JAR, "includeValues": true });
    let listed = body(jars.list(&with_values).await);
    assert_eq!(listed["count"], 3);
    assert_eq!(listed["cookies"][0]["value"], "secret\u{1F511}");
    let nearly = json!({ "partition": OTHER_JAR, "includeValues": 1 });
    let listed = body(jars.list(&nearly).await);
    assert_eq!(
        (&listed["existedOnDisk"], &listed["count"]),
        (&json!(false), &json!(0))
    );
}

#[tokio::test]
async fn copies_the_cookies_of_the_named_domains() {
    let (jars, profiles) = jars();
    let mut input = json!({
        "sourcePartition": JAR, "targetPartition": OTHER_JAR, "domains": ["example.com", "localhost"],
    });
    let copied = body(jars.copy(&input).await);
    assert_eq!(
        copied,
        json!({
            "ok": true, "sourcePartition": JAR, "targetPartition": OTHER_JAR, "sourceExisted": true,
            "targetExisted": false, "sourceTotal": 3, "copied": 1,
            "skipped": [{ "name": "dev", "domain": "localhost", "reason": "local-domain" }],
        })
    );
    assert_eq!(profiles.two.set.lock().unwrap()[0].name, "SID");
    input["includeLocal"] = json!(true);
    assert_eq!(body(jars.copy(&input).await)["copied"], 2);
}

#[tokio::test]
async fn refuses_a_request_that_is_not_whole() {
    let (jars, profiles) = jars();
    let pair = |domains: Value| json!({ "sourcePartition": JAR, "targetPartition": OTHER_JAR, "domains": domains });
    let mut without = pair(Value::Null);
    without.as_object_mut().unwrap().remove("domains");
    for input in [without, pair(json!([]))] {
        let reply = jars.copy(&input).await;
        let detail =
            "\"domains\" is required for a copy so a full-jar copy can never happen by accident.";
        assert_eq!(refusal(&reply), (400, "missing-domains", detail));
    }
    for domains in [Value::Null, json!("example.com"), json!(["example.com", 7])] {
        let reply = jars.copy(&pair(domains)).await;
        let detail = "\"domains\" must be an array of strings.";
        assert_eq!(refusal(&reply), (400, "invalid-domains", detail));
    }
    for input in [Value::Null, json!([]), json!({ "partition": "" })] {
        let reply = jars.list(&input).await;
        let detail = "Provide \"partition\" (a persist:... partition string) for the jar to list.";
        assert_eq!(refusal(&reply), (400, "missing-target", detail));
    }
    let reply = jars.copy(&json!({ "sourcePartition": JAR })).await;
    let detail =
        "Provide \"targetPartition\" (a persist:... partition string) for the copy target.";
    assert_eq!(refusal(&reply), (400, "missing-target", detail));
    // Opening a jar makes its folder, so none of these got that far.
    assert!(profiles.opened.lock().unwrap().is_empty());

    let reply = jars.list(&json!({ "partition": "persist:other" })).await;
    assert_eq!(
        refusal(&reply),
        (500, "cookie-jar-failed", "partition explosion")
    );
}
