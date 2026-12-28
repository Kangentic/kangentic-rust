//! Lists and copies the cookies of the Browser panes, to find out what a copied sign-in is worth.
//!
//! A cookie is a credential, so the server answers these routes only while unsafe operations are allowed.

use std::sync::Arc;

use kangentic_agent_common::Platform;
use kangentic_agent_common::clock::Clock;
use kangentic_agent_common::files::Files;
use kangentic_browser_sessions::cookies::{
    Cookie, CookieCopyFilter, CookieCopyResult, CookieJar, CookieJarError, CookieSameSite,
    cookie_domain_matches, copy_cookies,
};
use kangentic_shared_domain::browser::partition_dir_name;
use kangentic_shared_domain::js;
use kangentic_shared_types::Number;
use serde::Serialize;
use serde_json::Value;

use crate::blocking;
use crate::reply::Reply;

/// `session.fromPartition(partition)`: opening a jar that is not there makes it.
pub trait BrowserProfiles: Send + Sync {
    /// # Errors
    /// When the browser cannot open it.
    fn open(&self, partition: &str) -> Result<Arc<dyn CookieJar>, CookieJarError>;
}

/// What the routes are built from.
#[derive(Clone)]
pub struct CookieJars {
    pub profiles: Arc<dyn BrowserProfiles>,
    pub files: Arc<dyn Files>,
    pub clock: Arc<dyn Clock>,
    pub platform: Platform,
    /// The folder of the browser: `app.getPath('userData')`.
    pub user_data: String,
}

/// A cookie, with its value only when it was asked for.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ListedCookie {
    name: String,
    domain: Option<String>,
    path: Option<String>,
    secure: bool,
    http_only: bool,
    same_site: CookieSameSite,
    session: bool,
    expiration_date: Option<Number>,
    host_only: bool,
    value_length: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    value: Option<String>,
}

impl ListedCookie {
    fn new(cookie: Cookie, include_values: bool) -> Self {
        Self {
            name: cookie.name,
            domain: cookie.domain,
            path: cookie.path,
            secure: cookie.secure,
            http_only: cookie.http_only,
            same_site: cookie.same_site,
            session: cookie.expiration_date.is_none(),
            expiration_date: cookie.expiration_date.map(Number::new),
            host_only: cookie.host_only,
            value_length: js::length(&cookie.value),
            value: include_values.then_some(cookie.value),
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct JarList {
    ok: bool,
    partition: String,
    existed_on_disk: bool,
    count: usize,
    cookies: Vec<ListedCookie>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct JarCopy {
    ok: bool,
    source_partition: String,
    target_partition: String,
    source_existed: bool,
    target_existed: bool,
    #[serde(flatten)]
    result: CookieCopyResult,
}

/// Why a route did not do it.
enum Failure {
    /// The request is wrong: `CookieJarRequestError`.
    Request {
        kind: &'static str,
        detail: String,
    },
    Jar(CookieJarError),
}

impl From<CookieJarError> for Failure {
    fn from(error: CookieJarError) -> Self {
        Self::Jar(error)
    }
}

impl Failure {
    fn reply(self) -> Reply {
        match self {
            Self::Request { kind, detail } => Reply::error(400, kind, &detail),
            Self::Jar(error) => Reply::error(500, "cookie-jar-failed", &error.to_string()),
        }
    }
}

/// `resolvePartition(input, partitionKey, label)`
fn partition(input: &Value, key: &str, label: &str) -> Result<String, Failure> {
    let partition = input.get(key).and_then(Value::as_str);
    let partition = partition.filter(|partition| !partition.is_empty());
    partition
        .map(str::to_owned)
        .ok_or_else(|| Failure::Request {
            kind: "missing-target",
            detail: format!("Provide \"{key}\" (a persist:... partition string) for the {label}."),
        })
}

fn domains(input: &Value) -> Result<Vec<String>, Failure> {
    let Some(domains) = input.get("domains") else {
        return Ok(Vec::new());
    };
    let texts = |domains: &Vec<Value>| {
        let texts = domains
            .iter()
            .map(|domain| domain.as_str().map(str::to_owned));
        texts.collect::<Option<Vec<_>>>()
    };
    (domains.as_array().and_then(texts)).ok_or_else(|| Failure::Request {
        kind: "invalid-domains",
        detail: "\"domains\" must be an array of strings.".to_owned(),
    })
}

fn is_on(input: &Value, key: &str) -> bool {
    input.get(key) == Some(&Value::Bool(true))
}

impl CookieJars {
    /// `POST /cookie-jar-list`
    pub async fn list(&self, input: &Value) -> Reply {
        let listed = self.try_list(input).await;
        listed.map_or_else(Failure::reply, |list| Reply::ok(&list))
    }

    /// `POST /cookie-jar-copy`
    pub async fn copy(&self, input: &Value) -> Reply {
        let copied = self.try_copy(input).await;
        copied.map_or_else(Failure::reply, |copy| Reply::ok(&copy))
    }

    async fn try_list(&self, input: &Value) -> Result<JarList, Failure> {
        let partition = partition(input, "partition", "jar to list")?;
        let include_values = is_on(input, "includeValues");
        let domains = domains(input)?;
        let existed_on_disk = self.exists_on_disk(&partition).await;
        let mut cookies = self.profiles.open(&partition)?.cookies().await?;
        cookies.retain(|cookie| {
            cookie_domain_matches(cookie.domain.as_deref().unwrap_or_default(), &domains)
        });
        Ok(JarList {
            ok: true,
            partition,
            existed_on_disk,
            count: cookies.len(),
            cookies: (cookies.into_iter())
                .map(|cookie| ListedCookie::new(cookie, include_values))
                .collect(),
        })
    }

    async fn try_copy(&self, input: &Value) -> Result<JarCopy, Failure> {
        let source_partition = partition(input, "sourcePartition", "copy source")?;
        let target_partition = partition(input, "targetPartition", "copy target")?;
        let include_domains = domains(input)?;
        if include_domains.is_empty() {
            return Err(Failure::Request {
                kind: "missing-domains",
                detail: "\"domains\" is required for a copy so a full-jar copy can never happen by accident."
                    .to_owned(),
            });
        }
        let source_existed = self.exists_on_disk(&source_partition).await;
        let target_existed = self.exists_on_disk(&target_partition).await;
        let source = self.profiles.open(&source_partition)?;
        let target = self.profiles.open(&target_partition)?;
        let filter = CookieCopyFilter {
            include_domains,
            include_local: is_on(input, "includeLocal"),
        };
        let now_seconds = self.clock.now_ms().div_euclid(1000);
        let result = copy_cookies(&*source, &*target, &filter, now_seconds).await?;
        Ok(JarCopy {
            ok: true,
            source_partition,
            target_partition,
            source_existed,
            target_existed,
            result,
        })
    }

    /// Asked before the jar is opened, because opening one makes its folder.
    async fn exists_on_disk(&self, partition: &str) -> bool {
        let folder = partition_dir_name(partition);
        let folder = (self.platform).join(&[&self.user_data, "Partitions", folder]);
        let files = Arc::clone(&self.files);
        blocking(move || files.exists(&folder)).await
    }
}
