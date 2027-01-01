//! Copies cookies from one jar to another. Nothing else moves a cookie between jars, so that nothing gets past
//! [`is_local_cookie_domain`]: the sign-in of one task's dev server must not reach another task.

pub mod jar_seeder;
pub mod jar_sweep;
pub mod loopback;
pub mod pane_jars;

use std::future::Future;
use std::pin::Pin;

use futures_util::{StreamExt, stream};
use serde::{Deserialize, Serialize};
use tokio::task::unconstrained;

use crate::cookies::loopback::is_loopback_host;

/// In the original's words, which are Electron's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CookieSameSite {
    #[default]
    Unspecified,
    NoRestriction,
    Lax,
    Strict,
}

/// A cookie as a jar holds it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Cookie {
    pub name: String,
    pub value: String,
    /// With a dot in front when it goes to subdomains too.
    pub domain: Option<String>,
    pub path: Option<String>,
    #[serde(default)]
    pub secure: bool,
    #[serde(default)]
    pub http_only: bool,
    #[serde(default)]
    pub host_only: bool,
    #[serde(default)]
    pub same_site: CookieSameSite,
    /// Seconds since 1970. `None` for one that goes when the browser closes.
    pub expiration_date: Option<f64>,
}

/// What writes a cookie into a jar.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CookieDetails {
    pub url: String,
    pub name: String,
    pub value: String,
    pub path: String,
    pub secure: bool,
    pub http_only: bool,
    pub same_site: CookieSameSite,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub domain: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expiration_date: Option<f64>,
}

/// Why a jar did not answer.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct CookieJarError(pub String);

pub type JarReply<Output> = Pin<Box<dyn Future<Output = Result<Output, CookieJarError>> + Send>>;

/// The cookies of one browser profile.
pub trait CookieJar: Send + Sync {
    /// Whether a page uses this jar now, so that reading it opens nothing.
    fn is_open(&self) -> bool;
    /// Until the jar takes writes at once. Many that wait for one page by themselves go on in any order.
    fn until_ready(&self) -> Pin<Box<dyn Future<Output = ()> + Send>> {
        Box::pin(std::future::ready(()))
    }
    fn cookies(&self) -> JarReply<Vec<Cookie>>;
    /// Answers once the browser has the question, with the answer still to come. What a page changes after that is not
    /// in it, so a page can load without waiting for it.
    fn ask_cookies(&self) -> JarReply<JarReply<Vec<Cookie>>> {
        let cookies = self.cookies();
        Box::pin(async move {
            let cookies = cookies.await;
            Ok(Box::pin(std::future::ready(cookies)) as JarReply<_>)
        })
    }
    fn set(&self, details: CookieDetails) -> JarReply<()>;
    /// Writes what is in memory to disk, where the browser lets an app ask for that.
    fn flush(&self) -> JarReply<()>;
}

/// The domain with no dot in front.
fn cookie_host(domain: &str) -> &str {
    domain.strip_prefix('.').unwrap_or(domain)
}

/// Whether a cookie belongs to a server on this computer, so it stays in its task's jar.
#[must_use]
pub fn is_local_cookie_domain(domain: &str) -> bool {
    is_loopback_host(cookie_host(domain))
}

/// Whether a domain is one of `domains` or below one. With none given everything matches.
#[must_use]
pub fn cookie_domain_matches(cookie_domain: &str, domains: &[String]) -> bool {
    let host = cookie_host(cookie_domain).to_lowercase();
    domains.is_empty()
        || domains.iter().any(|domain| {
            let wanted = cookie_host(domain).to_lowercase();
            host.strip_suffix(&wanted)
                .is_some_and(|before| before.is_empty() || before.ends_with('.'))
        })
}

/// What writes this cookie into another jar.
///
/// # Errors
/// With the reason, when the copy would not be the same cookie.
pub fn cookie_to_set_details(
    cookie: &Cookie,
    now_seconds: i64,
) -> Result<CookieDetails, &'static str> {
    let domain = cookie.domain.as_deref().unwrap_or_default();
    if domain.is_empty() {
        return Err("no-domain");
    }
    #[expect(clippy::cast_precision_loss, reason = "seconds stay far below 2^52")]
    let now = now_seconds as f64;
    if cookie.expiration_date.is_some_and(|expires| expires < now) {
        return Err("expired");
    }
    // A browser accepts these two names from a secure page only.
    let is_host_prefix = cookie.name.starts_with("__Host-");
    if (is_host_prefix || cookie.name.starts_with("__Secure-")) && !cookie.secure {
        return Err("prefix-requires-secure");
    }
    let is_host_only = is_host_prefix || cookie.host_only || !domain.starts_with('.');
    let path = if is_host_prefix {
        "/"
    } else {
        cookie.path.as_deref().unwrap_or("/")
    };
    // The browser refuses this pair, so the cookie goes over without its rule.
    let same_site = match cookie.same_site {
        CookieSameSite::NoRestriction if !cookie.secure => CookieSameSite::Unspecified,
        same_site => same_site,
    };
    Ok(CookieDetails {
        // Always https, which may also set a cookie that is not secure.
        url: format!("https://{}{path}", cookie_host(domain)),
        name: cookie.name.clone(),
        value: cookie.value.clone(),
        path: path.to_owned(),
        secure: cookie.secure,
        http_only: cookie.http_only,
        same_site,
        domain: (!is_host_only).then(|| domain.to_owned()),
        expiration_date: cookie.expiration_date,
    })
}

/// Which cookies [`copy_cookies`] takes.
#[derive(Debug, Clone, Default)]
pub struct CookieCopyFilter {
    /// Every domain when empty.
    pub include_domains: Vec<String>,
    /// Takes the cookies of servers on this computer too.
    pub include_local: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SkippedCookie {
    pub name: String,
    pub domain: String,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CookieCopyResult {
    pub source_total: usize,
    pub copied: usize,
    pub skipped: Vec<SkippedCookie>,
}

/// How many cookies are on their way to a jar at once. One at a time, 200 of them took most of a second.
const WRITTEN_AT_ONCE: usize = 64;

/// Copies one jar into another. A cookie that cannot be copied is skipped, with its reason.
///
/// # Errors
/// When the source cannot be read.
pub async fn copy_cookies(
    source: &dyn CookieJar,
    target: &dyn CookieJar,
    filter: &CookieCopyFilter,
    now_seconds: i64,
) -> Result<CookieCopyResult, CookieJarError> {
    let all = source.cookies().await?;
    Ok(write_cookies(all, target, filter, now_seconds).await)
}

/// The writing half of [`copy_cookies`].
pub(crate) async fn write_cookies(
    all: Vec<Cookie>,
    target: &dyn CookieJar,
    filter: &CookieCopyFilter,
    now_seconds: i64,
) -> CookieCopyResult {
    let source_total = all.len();
    let mut skipped = Vec::new();
    let mut copied = 0;
    let wanted = all.into_iter().filter(|cookie| {
        let domain = cookie.domain.as_deref().unwrap_or_default();
        (!filter.include_local && is_local_cookie_domain(domain))
            || cookie_domain_matches(domain, &filter.include_domains)
    });
    let copies = wanted.map(|cookie| async move {
        let domain = cookie.domain.clone().unwrap_or_default();
        let reason = if !filter.include_local && is_local_cookie_domain(&domain) {
            "local-domain".to_owned()
        } else {
            match cookie_to_set_details(&cookie, now_seconds) {
                Err(reason) => reason.to_owned(),
                Ok(details) => format!("set-failed: {}", target.set(details).await.err()?),
            }
        };
        Some(SkippedCookie {
            name: cookie.name,
            domain,
            reason,
        })
    });
    // In their order, so that the last of two with one name wins, as it did.
    target.until_ready().await;
    let mut copies = stream::iter(copies).buffered(WRITTEN_AT_ONCE);
    // A task that has done much at once has to pause, and tokio then wakes what waits in it the last first.
    unconstrained(async {
        while let Some(copy) = copies.next().await {
            match copy {
                Some(cookie) => skipped.push(cookie),
                None => copied += 1,
            }
        }
    })
    .await;
    // The copies serve this run also when they do not reach the disk now.
    let _ = target.flush().await;
    CookieCopyResult {
        source_total,
        copied,
        skipped,
    }
}
