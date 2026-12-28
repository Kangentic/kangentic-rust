//! Asks one GitLab: `client.ts`.

use kangentic_boards_shared::error::{BoardError, ServiceError};
use kangentic_shared_domain::js::{encode_uri_component, trim};
use kangentic_shared_types::{ImportSourceScopeKind, Number};
use serde_json::Value;

use super::accounts::{GITLAB, GitLabAccounts, GitLabCredential, GitLabMethod};
use crate::answer::{field, id_text, strings};
use crate::site_service::{SiteAnswer, SiteClient, address};

const PER_PAGE: usize = 100;

/// `GitLabHttpError`: GitLab's own answer that something is wrong. Its code is what GitLab says.
#[must_use]
pub fn http_error_of(error: &BoardError) -> Option<&ServiceError> {
    GITLAB.refusal(error)
}

/// A project or a group.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Namespace {
    pub(super) kind: ImportSourceScopeKind,
    pub(super) id: String,
    pub(super) full_path: String,
}

impl Namespace {
    fn read(kind: ImportSourceScopeKind, answer: &Value, asked: &str) -> Result<Self, BoardError> {
        let path_key = match kind {
            ImportSourceScopeKind::Project => "path_with_namespace",
            ImportSourceScopeKind::Group => "full_path",
        };
        Ok(Self {
            kind,
            id: id_text(field(answer, "id")?),
            full_path: answer[path_key].as_str().unwrap_or(asked).to_owned(),
        })
    }

    /// `scopePath`
    fn route(&self) -> String {
        let kind = match self.kind {
            ImportSourceScopeKind::Project => "projects",
            ImportSourceScopeKind::Group => "groups",
        };
        format!("/{kind}/{}", self.id)
    }
}

/// `hasNextPage`: a GitLab that does not say has another page when this one is full.
pub(super) fn has_next_page(next_page: Option<&str>, count: usize, per_page: f64) -> bool {
    next_page.map_or(count as f64 >= per_page, |next| !trim(next).is_empty())
}

/// `GitLabClient`
pub struct GitLabClient {
    site: SiteClient,
}

impl GitLabClient {
    /// A client with this sign-in, which it does not renew.
    #[must_use]
    pub fn new(accounts: &GitLabAccounts, credential: &GitLabCredential) -> Self {
        Self {
            site: SiteClient {
                service: &GITLAB,
                http: accounts.http.clone(),
                clock: accounts.clock.clone(),
                site: credential.site.clone(),
                authorization: format!("Bearer {}", credential.secret.0),
            },
        }
    }

    /// The address of the server.
    #[must_use]
    pub fn base(&self) -> &str {
        &self.site.site
    }

    /// The headers that sign a request in.
    pub(super) fn authorization_headers(&self) -> Vec<(String, String)> {
        vec![("Authorization".to_owned(), self.site.authorization.clone())]
    }

    fn api(&self) -> String {
        format!("{}/api/v4", self.base())
    }

    /// Reads one page of GitLab's API.
    ///
    /// # Errors
    ///
    /// When GitLab refuses or does not answer.
    pub async fn request(
        &self,
        path: &str,
        query: &[(&str, String)],
    ) -> Result<SiteAnswer, BoardError> {
        self.site.get(&address(&self.api(), path, query)?).await
    }

    /// Sends something new.
    ///
    /// # Errors
    ///
    /// When GitLab refuses or does not answer.
    pub async fn send(&self, path: &str, body: &Value) -> Result<Value, BoardError> {
        self.site
            .post(&address(&self.api(), path, &[])?, body)
            .await
    }

    /// Reads a text, such as the log of a job. `None` when there is none.
    ///
    /// # Errors
    ///
    /// When GitLab refuses or does not answer.
    pub async fn request_text(&self, path: &str) -> Result<Option<String>, BoardError> {
        let url = address(&self.api(), path, &[])?;
        self.site.get_text(&url, "text/plain").await
    }

    /// Reads every page of a list.
    ///
    /// # Errors
    ///
    /// When GitLab refuses or does not answer.
    pub async fn paginate(
        &self,
        path: &str,
        query: &[(&str, String)],
    ) -> Result<Vec<Value>, BoardError> {
        let mut items = Vec::new();
        for page in 1_u32.. {
            let mut query = query.to_vec();
            query.push(("per_page", PER_PAGE.to_string()));
            query.push(("page", page.to_string()));
            let answer = self.request(path, &query).await?;
            let next_page = answer.header("x-next-page").map(str::to_owned);
            let Value::Array(rows) = answer.data else {
                return Err(self.site.unlike());
            };
            let has_next = has_next_page(next_page.as_deref(), rows.len(), PER_PAGE as f64);
            items.extend(rows);
            if !has_next {
                break;
            }
        }
        Ok(items)
    }

    /// `tokenScopes`: what the sign-in may do. `None` when this GitLab cannot tell.
    pub(super) async fn token_scopes(
        &self,
        method: GitLabMethod,
    ) -> Result<Option<Vec<String>>, BoardError> {
        let answer = match method {
            GitLabMethod::Token => {
                let answer = self.request("/personal_access_tokens/self", &[]).await;
                answer.map(|answer| strings(&answer.data["scopes"]))
            }
            GitLabMethod::Oauth => {
                let url = address(self.base(), "/oauth/token/info", &[])?;
                let answer = self.site.get_once(&url, "application/json").await;
                answer.map(|answer| strings(&answer.json().unwrap_or_default()["scope"]))
            }
        };
        match answer {
            Err(error) if GITLAB.has_status(&error, &[403, 404]) => Ok(None),
            answer => answer,
        }
    }

    pub(super) async fn current_user(&self) -> Result<Value, BoardError> {
        Ok(self.request("/user", &[]).await?.data)
    }

    /// `resolveNamespace`: the project with this path, or else the group. `None` when this account sees
    /// neither.
    pub(super) async fn resolve_namespace(
        &self,
        full_path: &str,
    ) -> Result<Option<Namespace>, BoardError> {
        let encoded = encode_uri_component(full_path);
        for (kind, route) in [
            (ImportSourceScopeKind::Project, "projects"),
            (ImportSourceScopeKind::Group, "groups"),
        ] {
            match self.request(&format!("/{route}/{encoded}"), &[]).await {
                Err(error) if GITLAB.has_status(&error, &[404]) => {}
                answer => return Namespace::read(kind, &answer?.data, full_path).map(Some),
            }
        }
        Ok(None)
    }

    pub(super) async fn project_id(&self, full_path: &str) -> Result<String, BoardError> {
        let path = format!("/projects/{}", encode_uri_component(full_path));
        let answer = self.request(&path, &[]).await?;
        Ok(id_text(field(&answer.data, "id")?))
    }

    /// `issueTitle` and `mergeRequestTitle`: `None` when there is no such thing.
    pub(super) async fn title(
        &self,
        project_path: &str,
        is_merge_request: bool,
        number: &str,
    ) -> Result<Option<String>, BoardError> {
        let kind = if is_merge_request {
            "merge_requests"
        } else {
            "issues"
        };
        let (project, number) = (
            encode_uri_component(project_path),
            encode_uri_component(number),
        );
        let item = match self
            .request(&format!("/projects/{project}/{kind}/{number}"), &[])
            .await
        {
            Err(error) if GITLAB.has_status(&error, &[404]) => return Ok(None),
            answer => answer?.data,
        };
        match item["title"].as_str() {
            Some(title) => Ok(Some(title.to_owned())),
            None => Err(BoardError::Other(
                "GitLab answered an item with no title".to_owned(),
            )),
        }
    }

    /// `issuesPage`: the issues, and whether there are more.
    pub(super) async fn issues_page(
        &self,
        namespace: &Namespace,
        page: Number,
        per_page: Number,
        updated_after: Option<&str>,
    ) -> Result<(Vec<Value>, bool), BoardError> {
        let mut query = vec![
            ("state", "all".to_owned()),
            ("scope", "all".to_owned()),
            ("order_by", "updated_at".to_owned()),
            ("sort", "desc".to_owned()),
            ("per_page", per_page.to_string()),
            ("page", page.to_string()),
        ];
        query.extend(updated_after.map(|since| ("updated_after", since.to_owned())));
        let path = format!("{}/issues", namespace.route());
        let answer = self.request(&path, &query).await?;
        let next_page = answer.header("x-next-page").map(str::to_owned);
        let Value::Array(issues) = answer.data else {
            return Err(BoardError::unexpected_shape("the issues are not a list"));
        };
        let has_next = has_next_page(next_page.as_deref(), issues.len(), per_page.get());
        Ok((issues, has_next))
    }

    pub(super) async fn boards(&self, namespace: &Namespace) -> Result<Vec<Value>, BoardError> {
        self.paginate(&format!("{}/boards", namespace.route()), &[])
            .await
    }

    /// Whether the project or group has this board. It fails when it does not.
    pub(super) async fn check_board(
        &self,
        namespace: &Namespace,
        id: &str,
    ) -> Result<(), BoardError> {
        let path = format!("{}/boards/{}", namespace.route(), encode_uri_component(id));
        self.request(&path, &[]).await.map(|_| ())
    }
}
