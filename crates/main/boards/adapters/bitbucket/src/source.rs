//! What pull requests are imported from: a repository. `url-parser.ts`.

use std::sync::LazyLock;

use kangentic_boards_shared::error::BoardError;
use kangentic_boards_shared::shared::source_store::SourceUrlParser;
use kangentic_shared_domain::js::{SPACE, decode_uri_component, encode_uri_component, is_space};
use regex::Regex;
use url::Url;

use crate::js::pattern;
use crate::service::{has_scheme, host_of, to_web_url};

pub(super) const CLOUD_SITE: &str = "https://bitbucket.org";
/// Pages of bitbucket.org itself. No workspace can have these names.
const RESERVED: [&str; 12] = [
    "account",
    "dashboard",
    "site",
    "repo",
    "product",
    "support",
    "blog",
    "socialauth",
    "oauth",
    "api",
    "login",
    "workspace",
];

/// Reads a link.
pub const URL_PARSER: SourceUrlParser = SourceUrlParser {
    parse: |text| parse(text).map(|source| source.encode()),
    build_label: |repository| {
        BitbucketSource::decode(repository)
            .map_or_else(|_| repository.to_owned(), |source| source.full_name())
    },
};

fn not_a_link() -> BoardError {
    BoardError::refusal("Paste a Bitbucket repository or pull request link.")
}

/// `BitbucketSourceRef`: a repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BitbucketSource {
    /// The address of the server.
    pub base: String,
    /// The workspace, the key of the project, or `~` and a user.
    pub owner: String,
    /// The name of the repository.
    pub repo: String,
}

impl BitbucketSource {
    /// `encodeBitbucketRepository`
    pub(super) fn encode(&self) -> String {
        format!("{}|{}", self.base, self.full_name())
    }

    pub(super) fn full_name(&self) -> String {
        format!("{}/{}", self.owner, self.repo)
    }

    /// `decodeBitbucketRepository`
    pub(super) fn decode(repository: &str) -> Result<Self, BoardError> {
        let mut fields = repository.split('|');
        let base = fields.next().filter(|base| has_scheme(base));
        let path: Vec<_> = fields.next().unwrap_or_default().split('/').collect();
        match (base, path.as_slice()) {
            (Some(base), &[owner, repo]) if !owner.is_empty() && !repo.is_empty() => Ok(Self {
                base: base.to_owned(),
                owner: owner.to_owned(),
                repo: repo.to_owned(),
            }),
            _ => Err(not_a_link()),
        }
    }

    /// What the user asks about: a saved source, or a link.
    pub(super) fn read(target: &str) -> Result<Self, BoardError> {
        // `isBitbucketRepository`
        static SOURCE: LazyLock<Regex> = LazyLock::new(|| {
            pattern(&format!(
                r"^(?i-u:https?)://[^|{SPACE}]+\|[^|/{SPACE}]+/[^|/{SPACE}]+$"
            ))
        });
        if SOURCE.is_match(target) {
            Self::decode(target)
        } else {
            // The original reads its own source again, which can turn a link down.
            Self::decode(&parse(target)?.encode())
        }
    }

    /// `repositoryWebUrlOf`: its page.
    #[must_use]
    pub fn web_url(&self) -> String {
        let Self { base, owner, repo } = self;
        if is_cloud(base) {
            return format!("{base}/{owner}/{repo}");
        }
        let owner = match owner.strip_prefix('~') {
            Some(user) => format!("users/{}", encode_uri_component(user)),
            None => format!("projects/{}", encode_uri_component(owner)),
        };
        format!("{base}/{owner}/repos/{}", encode_uri_component(repo))
    }

    /// `repositoryRouteOf`: its place in the API.
    #[must_use]
    pub fn route(&self) -> String {
        let (owner, repo) = (
            encode_uri_component(&self.owner),
            encode_uri_component(&self.repo),
        );
        if is_cloud(&self.base) {
            format!("/repositories/{owner}/{repo}")
        } else {
            format!("/projects/{owner}/repos/{repo}")
        }
    }
}

/// `isBitbucketCloud`
pub(super) fn is_cloud(base: &str) -> bool {
    base.eq_ignore_ascii_case(CLOUD_SITE)
}

/// `originOf`
pub(super) fn origin_of(url: &Url) -> String {
    let host = host_of(url).to_lowercase();
    if matches!(host.as_str(), "bitbucket.org" | "www.bitbucket.org") {
        CLOUD_SITE.to_owned()
    } else {
        format!("{}://{host}", url.scheme())
    }
}

/// `projectKeyOf`: the key of a project as the server writes it.
#[must_use]
pub fn project_key_of(segment: &str) -> String {
    if segment.starts_with('~') {
        segment.to_lowercase()
    } else {
        segment.to_uppercase()
    }
}

/// `parseBitbucketUrl`
pub(super) fn parse(text: &str) -> Result<BitbucketSource, BoardError> {
    let url = to_web_url(text).ok_or_else(not_a_link)?;
    let base = origin_of(&url);
    let path = decode_uri_component(url.path()).ok_or_else(not_a_link)?;
    if path.contains(|letter| is_space(letter) || letter == '|') {
        return Err(not_a_link());
    }
    let segments: Vec<&str> = path
        .split('/')
        .filter(|segment| !segment.is_empty())
        .collect();
    if is_cloud(&base) {
        let [workspace, repo, ..] = segments[..] else {
            return Err(not_a_link());
        };
        let owner = workspace.to_lowercase();
        if RESERVED.contains(&owner.as_str()) {
            return Err(not_a_link());
        }
        let repo = repo.to_lowercase();
        let repo = repo.strip_suffix(".git").unwrap_or(&repo).to_owned();
        return Ok(BitbucketSource { base, owner, repo });
    }
    for (index, window) in segments.windows(4).enumerate() {
        let is_user = window[0].eq_ignore_ascii_case("users");
        if !(is_user || window[0].eq_ignore_ascii_case("projects"))
            || !window[2].eq_ignore_ascii_case("repos")
        {
            continue;
        }
        // The server can be in a folder.
        let folders = segments[..index].iter().map(|folder| format!("/{folder}"));
        return Ok(BitbucketSource {
            base: base + &folders.collect::<String>(),
            owner: if is_user {
                format!("~{}", window[1].to_lowercase())
            } else {
                project_key_of(window[1])
            },
            repo: window[3].to_owned(),
        });
    }
    Err(not_a_link())
}
