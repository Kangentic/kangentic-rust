//! What issues are imported from: a project or a group, and maybe one of its boards. `url-parser.ts`.

use std::sync::LazyLock;

use kangentic_boards_shared::error::BoardError;
use kangentic_boards_shared::shared::source_store::SourceUrlParser;
use kangentic_shared_domain::js::{decode_uri_component, is_space};
use regex::Regex;
use url::Url;

use crate::js::pattern;
use crate::service::{has_scheme, host_of, to_web_url};

pub(super) const GITLAB_COM: &str = "https://gitlab.com";
const BOARD_FIELD: &str = "board=";
/// Pages of GitLab itself. No project or group can have these names.
const RESERVED: [&str; 8] = [
    "-",
    "explore",
    "dashboard",
    "users",
    "help",
    "admin",
    "search",
    "api",
];

/// Reads a link.
pub const URL_PARSER: SourceUrlParser = SourceUrlParser {
    parse: |text| parse(text).map(|source| source.encode()),
    build_label: |repository| {
        GitLabSource::decode(repository)
            .map_or_else(|_| repository.to_owned(), |source| source.path)
    },
};

pub(super) fn not_a_link() -> BoardError {
    BoardError::refusal("Paste a GitLab project, group or board link.")
}

/// `GitLabSourceRef`
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct GitLabSource {
    /// The address of the server.
    pub(super) base: String,
    /// The project or group on it.
    pub(super) path: String,
    /// The board a link named.
    pub(super) board: Option<String>,
}

impl GitLabSource {
    /// `encodeGitLabRepository`
    pub(super) fn encode(&self) -> String {
        let board = self.board.as_deref().filter(|board| !board.is_empty());
        let board = board.map_or_else(String::new, |board| format!("|{BOARD_FIELD}{board}"));
        format!("{}|{}{board}", self.base, self.path)
    }

    /// `decodeGitLabRepository`
    pub(super) fn decode(repository: &str) -> Result<Self, BoardError> {
        let mut fields = repository.split('|');
        let base = fields.next().filter(|base| has_scheme(base));
        let path = fields.next().filter(|path| !path.is_empty());
        let (Some(base), Some(path)) = (base, path) else {
            return Err(not_a_link());
        };
        let board = fields.find_map(|field| field.strip_prefix(BOARD_FIELD));
        Ok(Self {
            base: base.to_owned(),
            path: path.to_owned(),
            board: board.filter(|board| !board.is_empty()).map(str::to_owned),
        })
    }

    /// What the user asks about: a saved source, or a link.
    pub(super) fn read(target: &str) -> Result<Self, BoardError> {
        if is_source(target) {
            Self::decode(target)
        } else {
            parse(target)
        }
    }

    /// The address of the project or group.
    pub(super) fn url(&self) -> String {
        format!("{}/{}", self.base, self.path)
    }
}

/// `isGitLabRepository`: whether this is a saved source, not a link.
fn is_source(text: &str) -> bool {
    let Some((base, path)) = text.split_once('|') else {
        return false;
    };
    let host_at = base.find("://").map_or(0, |at| at + "://".len());
    has_scheme(base)
        && base.len() > host_at
        && !base[host_at..].contains(is_space)
        && path.starts_with(|first| !is_space(first) && first != '|')
}

/// `isGitLabCom`
pub(super) fn is_gitlab_com(base: &str) -> bool {
    base.eq_ignore_ascii_case(GITLAB_COM)
}

/// `originOf`
pub(super) fn origin_of(url: &Url) -> String {
    let host = host_of(url).to_lowercase();
    let scheme = if host == "gitlab.com" {
        "https"
    } else {
        url.scheme()
    };
    format!("{scheme}://{host}")
}

/// `parseGitLabUrl`
pub(super) fn parse(text: &str) -> Result<GitLabSource, BoardError> {
    static BOARD: LazyLock<Regex> = LazyLock::new(|| pattern("(?:^|/)-/boards/([0-9]+)"));
    let url = to_web_url(text).ok_or_else(not_a_link)?;
    let path = decode_uri_component(url.path()).ok_or_else(not_a_link)?;
    let path = path.trim_start_matches('/');
    let board = BOARD.captures(path).map(|found| found[1].to_owned());
    let path = path.split_once("/-/").map_or(path, |(path, _)| path);
    let path = path
        .strip_suffix("/-")
        .unwrap_or(path)
        .trim_end_matches('/');
    let path = path.strip_prefix("groups/").unwrap_or(path);
    let segments: Vec<&str> = path
        .split('/')
        .filter(|segment| !segment.is_empty())
        .collect();
    let is_reserved = |first: &str| RESERVED.contains(&first.to_lowercase().as_str());
    if segments.first().is_none_or(|first| is_reserved(first))
        || path.contains(|letter| is_space(letter) || letter == '|')
    {
        return Err(not_a_link());
    }
    Ok(GitLabSource {
        base: origin_of(&url),
        path: segments.join("/"),
        board,
    })
}
