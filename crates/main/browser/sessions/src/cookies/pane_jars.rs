//! The cookie jars of the browser panes, each a profile of the browser.
//!
//! Only a page can read or write its jar. A jar no page uses gets a hidden one for a moment. The browser keeps what it
//! has opened until the app ends, so a cookie with no end lasts as long, with a page or without one.

use std::collections::HashMap;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::{Duration, UNIX_EPOCH};

use kangentic_browser_pane::{
    Pane, PaneClient, PaneError, PaneEvent, PaneSetup, PaneSystem, Place, ProfileName, Rect,
};
use serde_json::{Value, json};
use tokio::time::{sleep, timeout};

use crate::cookies::jar_seeder::CookieJars;
use crate::cookies::jar_sweep::{SavedJar, SavedJars};
use crate::cookies::{Cookie, CookieDetails, CookieJar, CookieJarError, CookieSameSite, JarReply};
use crate::pane::pane_pages::{HiddenPageHost, PanePages, profile_of};
use crate::sync::lock;

/// How long the browser has for one question about cookies.
const COOKIE_LIMIT: Duration = Duration::from_secs(10);
/// How long a page opened for its jar alone stays after its last use. A copy asks once for each cookie.
const HELPER_STAYS: Duration = Duration::from_secs(5);

fn jar_error(error: impl std::fmt::Display) -> CookieJarError {
    CookieJarError(error.to_string())
}

/// The app around a page that only holds a jar open. It allows nothing.
struct HelperClient;

impl PaneClient for HelperClient {
    fn event(&self, _event: PaneEvent) {}
}

#[derive(Default)]
struct Helper {
    pane: tokio::sync::Mutex<Option<Arc<dyn Pane>>>,
    uses: Mutex<Uses>,
}

#[derive(Default)]
struct Uses {
    /// So that only the last use closes the page.
    made: u64,
    running: usize,
}

/// One command on a helper. When the last one ends, or nobody waits for it any more, the page closes a while
/// later.
struct Use<'jars> {
    jars: &'jars Jars,
    helper: Arc<Helper>,
}

impl<'jars> Use<'jars> {
    fn new(jars: &'jars Jars, helper: Arc<Helper>) -> Self {
        {
            let mut uses = lock(&helper.uses);
            uses.made += 1;
            uses.running += 1;
        }
        Self { jars, helper }
    }
}

impl Drop for Use<'_> {
    fn drop(&mut self) {
        let made = {
            let mut uses = lock(&self.helper.uses);
            uses.running -= 1;
            if uses.running > 0 {
                return;
            }
            uses.made
        };
        let helper = Arc::clone(&self.helper);
        self.jars.pages.runtime().spawn(async move {
            sleep(HELPER_STAYS).await;
            let mut pane = helper.pane.lock().await;
            if lock(&helper.uses).made == made
                && let Some(pane) = pane.take()
            {
                drop(pane.close());
            }
        });
    }
}

struct Jars {
    pages: Arc<PanePages>,
    host: Arc<dyn HiddenPageHost>,
    helpers: Mutex<HashMap<ProfileName, Arc<Helper>>>,
}

pub struct PaneCookieJars(Arc<Jars>);

impl PaneCookieJars {
    #[must_use]
    pub fn new(pages: Arc<PanePages>, host: Arc<dyn HiddenPageHost>) -> Self {
        Self(Arc::new(Jars {
            pages,
            host,
            helpers: Mutex::default(),
        }))
    }
}

impl CookieJars for PaneCookieJars {
    fn jar(&self, partition: &str) -> Arc<dyn CookieJar> {
        Arc::new(PaneCookieJar {
            jars: Arc::clone(&self.0),
            profile: profile_of(partition).map_err(|error| jar_error(error.message)),
        })
    }
}

impl Jars {
    /// Sends one command on a page of this jar.
    async fn ask(
        self: Arc<Self>,
        profile: ProfileName,
        method: &'static str,
        params: Value,
    ) -> Result<Value, CookieJarError> {
        let in_time = |answer: Result<Result<Value, PaneError>, _>| {
            answer.unwrap_or(Err(PaneError::NoAnswer {
                limit: COOKIE_LIMIT,
            }))
        };
        // A page that never comes holds nobody up for long.
        let _ = timeout(COOKIE_LIMIT, self.pages.page_has_come(&profile)).await;
        if let Some(pane) = self.pages.pane_in(&profile) {
            let answer =
                in_time(timeout(COOKIE_LIMIT, pane.send(None, method, params.clone())).await);
            // It can close at just this moment, and the jar is still there.
            if !matches!(answer, Err(PaneError::Closed | PaneError::PageCrashed)) {
                return answer.map_err(jar_error);
            }
        }
        let used = self.use_helper(&profile);
        let pane = self.helper_pane(&used.helper, &profile).await?;
        let answer = in_time(timeout(COOKIE_LIMIT, pane.send(None, method, params)).await);
        answer.map_err(jar_error)
    }

    fn use_helper(&self, profile: &ProfileName) -> Use<'_> {
        let helper = Arc::clone(lock(&self.helpers).entry(profile.clone()).or_default());
        Use::new(self, helper)
    }

    async fn helper_pane(
        &self,
        helper: &Arc<Helper>,
        profile: &ProfileName,
    ) -> Result<Arc<dyn Pane>, CookieJarError> {
        let mut pane = helper.pane.lock().await;
        if let Some(open) = pane.as_ref() {
            let state = open.state();
            if !state.is_closed && !state.is_crashed {
                return Ok(Arc::clone(open));
            }
        }
        let place = self.host.place();
        let place = place.ok_or_else(|| jar_error("the app has no window for the page"))?;
        let created = self.pages.panes().create(
            profile,
            PaneSetup {
                place: Place {
                    window: place.window,
                    bounds: Rect::new(0, 0, 1, 1),
                    is_shown: false,
                },
                client: Arc::new(HelperClient),
                user_agent: None,
                start_scripts: Vec::new(),
                shows_dialogs: false,
            },
        );
        let created = created.await.map_err(jar_error)?;
        Ok(Arc::clone(pane.insert(created)))
    }
}

struct PaneCookieJar {
    jars: Arc<Jars>,
    profile: Result<ProfileName, CookieJarError>,
}

impl PaneCookieJar {
    fn ask(&self, method: &'static str, params: Value) -> JarReply<Value> {
        let (jars, profile) = (Arc::clone(&self.jars), self.profile.clone());
        Box::pin(async move { jars.ask(profile?, method, params).await })
    }
}

/// Not `Storage.getCookies`, which answers for the browser's first profile whichever page asks.
const READ_COOKIES: &str = "Network.getAllCookies";

fn read_cookies(answer: &Value) -> Result<Vec<Cookie>, CookieJarError> {
    let cookies = answer["cookies"].as_array();
    let cookies = cookies.ok_or_else(|| jar_error("the browser sent no cookies"))?;
    Ok(cookies.iter().filter_map(read_cookie).collect())
}

/// A cookie as the protocol writes it, in Electron's words.
fn read_cookie(cookie: &Value) -> Option<Cookie> {
    let text = |name: &str| cookie.get(name).and_then(Value::as_str).map(str::to_owned);
    let flag = |name: &str| {
        cookie
            .get(name)
            .and_then(Value::as_bool)
            .unwrap_or_default()
    };
    let domain = text("domain");
    Some(Cookie {
        name: text("name")?,
        value: text("value")?,
        host_only: domain
            .as_deref()
            .is_some_and(|domain| !domain.starts_with('.')),
        domain,
        path: text("path"),
        secure: flag("secure"),
        http_only: flag("httpOnly"),
        same_site: match cookie.get("sameSite").and_then(Value::as_str) {
            Some("None") => CookieSameSite::NoRestriction,
            Some("Lax") => CookieSameSite::Lax,
            Some("Strict") => CookieSameSite::Strict,
            _ => CookieSameSite::Unspecified,
        },
        // -1 for a cookie of this run only.
        expiration_date: cookie
            .get("expires")
            .and_then(Value::as_f64)
            .filter(|expires| *expires >= 0.0),
    })
}

fn write_cookie(details: CookieDetails) -> Value {
    // The command makes every cookie of an https address secure, whatever it is told. Electron does not.
    let url = match details.url.strip_prefix("https://") {
        Some(rest) if !details.secure => format!("http://{rest}"),
        _ => details.url,
    };
    let mut cookie = json!({
        "url": url,
        "name": details.name,
        "value": details.value,
        "path": details.path,
        "secure": details.secure,
        "httpOnly": details.http_only,
    });
    let same_site = match details.same_site {
        CookieSameSite::Unspecified => None,
        CookieSameSite::NoRestriction => Some("None"),
        CookieSameSite::Lax => Some("Lax"),
        CookieSameSite::Strict => Some("Strict"),
    };
    if let Some(same_site) = same_site {
        cookie["sameSite"] = same_site.into();
    }
    // Without one it goes to this host only.
    if let Some(domain) = details.domain {
        cookie["domain"] = domain.into();
    }
    if let Some(expires) = details.expiration_date {
        cookie["expires"] = expires.into();
    }
    cookie
}

impl CookieJar for PaneCookieJar {
    fn is_open(&self) -> bool {
        let profile = self.profile.as_ref().ok();
        profile.is_some_and(|profile| self.jars.pages.pane_in(profile).is_some())
    }

    fn until_ready(&self) -> Pin<Box<dyn Future<Output = ()> + Send>> {
        let (jars, profile) = (Arc::clone(&self.jars), self.profile.clone());
        Box::pin(async move {
            if let Ok(profile) = profile {
                // After the limit the caller goes on, and a page that is needed is made.
                let _ = timeout(COOKIE_LIMIT, jars.pages.page_has_come(&profile)).await;
            }
        })
    }

    fn cookies(&self) -> JarReply<Vec<Cookie>> {
        let answer = self.ask(READ_COOKIES, json!({}));
        Box::pin(async move { read_cookies(&answer.await?) })
    }

    fn ask_cookies(&self) -> JarReply<JarReply<Vec<Cookie>>> {
        let (jars, profile, cookies) =
            (Arc::clone(&self.jars), self.profile.clone(), self.cookies());
        Box::pin(async move {
            let profile = profile?;
            // After the limit the hidden page below reads them.
            let _ = timeout(COOKIE_LIMIT, jars.pages.page_has_come(&profile)).await;
            let Some(pane) = jars.pages.pane_in(&profile) else {
                // The hidden page that reads them has to be made first.
                let cookies = cookies.await;
                return Ok(Box::pin(std::future::ready(cookies)) as JarReply<_>);
            };
            // Sent here, and a page takes what it is sent in order.
            let answer = timeout(COOKIE_LIMIT, pane.send(None, READ_COOKIES, json!({})));
            Ok(Box::pin(async move {
                match answer.await.map_err(jar_error)? {
                    // It closed before it answered, and the jar is still there.
                    Err(PaneError::Closed | PaneError::PageCrashed) => cookies.await,
                    answer => read_cookies(&answer.map_err(jar_error)?),
                }
            }) as JarReply<_>)
        })
    }

    fn set(&self, details: CookieDetails) -> JarReply<()> {
        let answer = self.ask("Network.setCookie", write_cookie(details));
        Box::pin(async move {
            if answer.await?["success"] != true {
                return Err(jar_error("the browser refused the cookie"));
            }
            Ok(())
        })
    }

    /// The browser offers no way to ask. It writes by itself: a cookie from 35 s before a crash was kept, and
    /// one from 0.1 s before was lost.
    fn flush(&self) -> JarReply<()> {
        Box::pin(std::future::ready(Ok(())))
    }
}

/// The jars on disk.
pub struct PaneSavedJars(pub Arc<dyn PaneSystem>);

impl SavedJars for PaneSavedJars {
    fn saved(&self) -> Result<Vec<SavedJar>, CookieJarError> {
        let saved = self.0.saved_profiles().map_err(jar_error)?;
        Ok(saved
            .into_iter()
            .map(|profile| SavedJar {
                name: profile.name.jar().to_owned(),
                modified_at: profile
                    .modified
                    .and_then(|modified| modified.duration_since(UNIX_EPOCH).ok())
                    .and_then(|since| i64::try_from(since.as_millis()).ok()),
            })
            .collect())
    }

    fn delete(&self, name: &str) -> JarReply<()> {
        let deleted = ProfileName::from_jar(name)
            .map(|profile| self.0.delete_profile(&profile))
            .map_err(jar_error);
        Box::pin(async move { deleted?.await.map_err(jar_error) })
    }
}
