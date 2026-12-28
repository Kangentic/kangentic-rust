//! Asks one Bitbucket: `client.ts`.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use kangentic_boards_shared::error::{BoardError, ServiceError};
use kangentic_shared_types::Number;
use serde_json::Value;
use url::Url;

use super::accounts::{BITBUCKET, BitbucketAccounts, BitbucketCredential, BitbucketMethod};
use super::source::is_cloud;
use crate::answer::{filled, number};
use crate::service::host_label;
use crate::site_service::{SiteAnswer, SiteClient, address};

const CLOUD_API: &str = "https://api.bitbucket.org/2.0";
pub(super) const CLOUD_MAX_PAGE: f64 = 50.0;
pub(super) const DATA_CENTER_MAX_PAGE: f64 = 100.0;
const MAX_PAGES: usize = 50;

/// `BitbucketHttpError`: Bitbucket's own answer that something is wrong. Its code is what Bitbucket says.
#[must_use]
pub fn http_error_of(error: &BoardError) -> Option<&ServiceError> {
    BITBUCKET.refusal(error)
}

/// `BitbucketClient`
pub struct BitbucketClient {
    site: SiteClient,
}

impl BitbucketClient {
    /// A client with this sign-in, which it does not renew.
    #[must_use]
    pub fn new(accounts: &BitbucketAccounts, credential: &BitbucketCredential) -> Self {
        let secret = &credential.secret.0;
        let authorization = if credential.method == BitbucketMethod::ApiToken {
            let email = credential.email.as_deref().unwrap_or_default();
            format!("Basic {}", STANDARD.encode(format!("{email}:{secret}")))
        } else {
            format!("Bearer {secret}")
        };
        Self {
            site: SiteClient {
                service: &BITBUCKET,
                http: accounts.http.clone(),
                clock: accounts.clock.clone(),
                site: credential.site.clone(),
                authorization,
            },
        }
    }

    /// The address of the server.
    #[must_use]
    pub fn site(&self) -> &str {
        &self.site.site
    }

    /// Whether this is bitbucket.org, whose API is not that of a server of the user's own.
    #[must_use]
    pub fn is_cloud(&self) -> bool {
        is_cloud(self.site())
    }

    /// The address of the API.
    #[must_use]
    pub fn api_base(&self) -> String {
        if self.is_cloud() {
            CLOUD_API.to_owned()
        } else {
            format!("{}/rest/api/1.0", self.site())
        }
    }

    /// The server as the user reads it.
    #[must_use]
    pub fn host_label(&self) -> String {
        host_label(self.site())
    }

    fn url(&self, path: &str, query: &[(&str, String)]) -> Result<Url, BoardError> {
        address(&self.api_base(), path, query)
    }

    /// Reads one page of Bitbucket's API. A name of the query can come more than once.
    ///
    /// # Errors
    ///
    /// When Bitbucket refuses or does not answer.
    pub async fn request(
        &self,
        path: &str,
        query: &[(&str, String)],
    ) -> Result<SiteAnswer, BoardError> {
        self.site.get(&self.url(path, query)?).await
    }

    /// `requestOnSite`: reads a page of the server that is not in that API.
    ///
    /// # Errors
    ///
    /// When Bitbucket refuses or does not answer.
    pub async fn request_on_site(
        &self,
        path: &str,
        query: &[(&str, String)],
    ) -> Result<SiteAnswer, BoardError> {
        self.site.get(&address(self.site(), path, query)?).await
    }

    /// Reads a text, such as the log of a step. `None` when there is none.
    ///
    /// # Errors
    ///
    /// When Bitbucket refuses or does not answer.
    pub async fn request_text(&self, path: &str) -> Result<Option<String>, BoardError> {
        let url = self.url(path, &[])?;
        self.site.get_text(&url, "application/octet-stream").await
    }

    /// Sends something new.
    ///
    /// # Errors
    ///
    /// When Bitbucket refuses or does not answer.
    pub async fn send(&self, path: &str, body: &Value) -> Result<Value, BoardError> {
        self.site.post(&self.url(path, &[])?, body).await
    }

    /// The rows of a page.
    pub(super) fn values(&self, page: &mut Value) -> Result<Vec<Value>, BoardError> {
        match page.get_mut("values").map(Value::take) {
            Some(Value::Array(values)) => Ok(values),
            _ => Err(self.site.unlike()),
        }
    }

    /// Reads the pages of a list, up to so many rows. The query has no page and no page size.
    ///
    /// # Errors
    ///
    /// When Bitbucket refuses or does not answer.
    pub async fn paginate(
        &self,
        path: &str,
        query: &[(&str, String)],
        max_items: Option<usize>,
    ) -> Result<Vec<Value>, BoardError> {
        let mut items = Vec::new();
        let is_full = |items: &Vec<Value>| max_items.is_some_and(|most| items.len() >= most);
        let sized = |name: &'static str, size: f64| {
            let mut sized = vec![(name, Number::new(size).to_string())];
            sized.extend(query.iter().cloned());
            sized
        };
        if self.is_cloud() {
            let mut next = Some(self.url(path, &sized("pagelen", CLOUD_MAX_PAGE))?);
            for _ in 0..MAX_PAGES {
                let Some(url) = next.filter(|_| !is_full(&items)) else {
                    break;
                };
                let mut page = self.site.get(&url).await?.data;
                items.extend(self.values(&mut page)?);
                next = match page["next"].as_str() {
                    Some(next) => Some(
                        Url::parse(next)
                            .map_err(|_| BoardError::unexpected_shape("Invalid URL"))?,
                    ),
                    None => None,
                };
                // The sign-in goes nowhere else.
                next = next.filter(|next| next.origin() == url_origin());
            }
        } else {
            let mut start = Number::new(0.0);
            for _ in 0..MAX_PAGES {
                if is_full(&items) {
                    break;
                }
                let mut query = sized("limit", DATA_CENTER_MAX_PAGE);
                query.push(("start", start.to_string()));
                let mut page = self.request(path, &query).await?.data;
                items.extend(self.values(&mut page)?);
                match number(&page["nextPageStart"]) {
                    Some(next) if page["isLastPage"] == false => start = next,
                    _ => break,
                }
            }
        }
        items.truncate(max_items.unwrap_or(usize::MAX));
        Ok(items)
    }

    /// `currentUser`: the name of who is signed in.
    pub(super) async fn current_user(&self) -> Result<String, BoardError> {
        let name = if self.is_cloud() {
            let user = self.request("/user", &[]).await?.data;
            let names = ["display_name", "nickname", "username"];
            names
                .iter()
                .find_map(|name| filled(&user[*name]))
                .map(str::to_owned)
        } else {
            let answer = self.request("/inbox/pull-requests/count", &[]).await?;
            answer.header("x-ausername").map(str::to_owned)
        };
        Ok(name.unwrap_or_else(|| self.host_label()))
    }
}

/// `new URL(BITBUCKET_CLOUD_API).origin`
fn url_origin() -> url::Origin {
    url::Origin::Tuple(
        "https".to_owned(),
        url::Host::Domain("api.bitbucket.org".to_owned()),
        443,
    )
}
