//! What issues are imported from: a board, a project, a filter or a search. `url-parser.ts`.

use std::sync::LazyLock;

use kangentic_boards_shared::error::BoardError;
use kangentic_boards_shared::shared::source_store::SourceUrlParser;
use kangentic_shared_domain::js::{is_digits, is_space, trim};
use regex::Regex;
use url::Url;

use super::site::base_of;
use crate::js::pattern;
use crate::service::has_scheme;

/// Reads a link, or a search typed as text.
pub const URL_PARSER: SourceUrlParser = SourceUrlParser {
    parse: |text| parse(text).map(|source| source.encode()),
    build_label: |repository| {
        // Only what `parse` made comes here, and that can always be read.
        JiraSource::decode(repository)
            .map_or_else(|_| repository.to_owned(), |source| source.label())
    },
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SourceKind {
    Board,
    Project,
    Filter,
    Jql,
}

impl SourceKind {
    const ALL: [Self; 4] = [Self::Board, Self::Project, Self::Filter, Self::Jql];

    pub(super) const fn as_str(self) -> &'static str {
        match self {
            Self::Board => "board",
            Self::Project => "project",
            Self::Filter => "filter",
            Self::Jql => "jql",
        }
    }
}

/// `JiraSourceRef`
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct JiraSource {
    /// The address of the Jira. Empty for a typed search, until it is known.
    pub(super) site: String,
    pub(super) kind: SourceKind,
    pub(super) value: String,
}

/// Where the kind of a saved source is in its text, and which it is.
fn kind_in(repository: &str) -> Option<(usize, usize, SourceKind)> {
    let places = SourceKind::ALL.iter().filter_map(|kind| {
        let mark = format!("::{}::", kind.as_str());
        let start = repository.find(&mark)?;
        Some((start, start + mark.len(), *kind))
    });
    places.min_by_key(|(start, ..)| *start)
}

/// `isJiraRepository`: whether this is a saved source, not a link.
pub(super) fn is_source(text: &str) -> bool {
    kind_in(text).is_some()
}

impl JiraSource {
    /// `encodeJiraRepository`
    pub(super) fn encode(&self) -> String {
        format!("{}::{}::{}", self.site, self.kind.as_str(), self.value)
    }

    /// `decodeJiraRepository`
    pub(super) fn decode(repository: &str) -> Result<Self, BoardError> {
        let (start, end, kind) = kind_in(repository)
            .ok_or_else(|| BoardError::refusal(format!("Not a Jira source: {repository}")))?;
        Ok(Self {
            site: repository[..start].to_owned(),
            kind,
            value: repository[end..].to_owned(),
        })
    }

    /// `buildJiraLabel`
    pub(super) fn label(&self) -> String {
        match self.kind {
            SourceKind::Board => format!("Board {}", self.value),
            SourceKind::Filter => format!("Filter {}", self.value),
            SourceKind::Project | SourceKind::Jql => self.value.clone(),
        }
    }
}

fn looks_like_link(text: &str) -> bool {
    static HOST: LazyLock<Regex> = LazyLock::new(|| {
        pattern(r"^(?i-u:[a-z0-9-]+(?:\.[a-z0-9-]+)+(?::[0-9]+)?|[a-z0-9-]+:[0-9]+|localhost)/")
    });
    has_scheme(text) || (!text.contains(is_space) && HOST.is_match(text))
}

/// `parseJiraInput`
pub(super) fn parse(text: &str) -> Result<JiraSource, BoardError> {
    static BOARD: LazyLock<Regex> = LazyLock::new(|| pattern("/boards/([0-9]+)"));
    static ISSUE: LazyLock<Regex> =
        LazyLock::new(|| pattern("/browse/([A-Za-z][A-Za-z0-9_]*)(?:-[0-9]+)?(?:/|$)"));
    static PROJECT: LazyLock<Regex> =
        LazyLock::new(|| pattern("/projects/([A-Za-z][A-Za-z0-9_]*)(?:/|$)"));
    let text = trim(text);
    if text.is_empty() {
        return Err(BoardError::refusal("Paste a Jira link, or type JQL."));
    }
    if !looks_like_link(text) {
        return Ok(JiraSource {
            site: String::new(),
            kind: SourceKind::Jql,
            value: text.to_owned(),
        });
    }
    let with_scheme = if has_scheme(text) {
        text.to_owned()
    } else {
        format!("https://{text}")
    };
    let names_nothing =
        || BoardError::refusal("That link doesn't name a Jira board, project, filter or search.");
    let url = Url::parse(&with_scheme).map_err(|_| names_nothing())?;
    let parameter = |name: &str| {
        let mut pairs = url.query_pairs();
        pairs
            .find(|(given, _)| given == name)
            .map(|(_, value)| value.into_owned())
    };
    let number = |name: &str| parameter(name).filter(|value| is_digits(value));
    let named = |pattern: &Regex| {
        pattern
            .captures(url.path())
            .map(|found| found[1].to_owned())
    };
    let jql = || {
        let jql = parameter("jql")?;
        Some(trim(&jql).to_owned()).filter(|jql| !jql.is_empty())
    };
    let project = || named(&ISSUE).or_else(|| named(&PROJECT));
    let (kind, value) = if let Some(board) = named(&BOARD).or_else(|| number("rapidView")) {
        (SourceKind::Board, board)
    } else if let Some(filter) = number("filter") {
        (SourceKind::Filter, filter)
    } else if let Some(jql) = jql() {
        (SourceKind::Jql, jql)
    } else {
        (
            SourceKind::Project,
            project().ok_or_else(names_nothing)?.to_ascii_uppercase(),
        )
    };
    Ok(JiraSource {
        site: base_of(&url),
        kind,
        value,
    })
}
