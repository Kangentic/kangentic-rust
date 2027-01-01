//! `src/shared/artifacts/artifact-platforms.ts`: which links are artifacts, and what each is called.

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use kangentic_shared_types::{TaskArtifactInput, TaskArtifactNameFrom};
use regress::Match;
use url::Url;

use crate::js::{self, Pattern, is_space};
use kangentic_shared_types::text_enum;

text_enum! {
    /// What a platform's links hold.
    pub enum ArtifactPlatformKind {
        Design = "design",
        Ai = "ai",
        Whiteboard = "whiteboard",
        Document = "document",
        DesignSystem = "design-system",
        Tracker = "tracker",
    }
}

text_enum! {
    /// Where a link to the platform is picked up by itself.
    pub enum ArtifactDetection {
        /// In an agent's messages, and in a task's description.
        Messages = "messages",
        /// In a task's description only.
        Description = "description",
        /// Nowhere: a person or an agent adds it.
        Manual = "manual",
    }
}

/// One shape of a platform's links. A host that starts with `*.` stands for any host below that domain.
#[derive(Debug)]
pub struct ArtifactLinkPattern {
    pub host: &'static str,
    path: Option<Pattern>,
    /// Tested against the query, with its `?`.
    search: Option<Pattern>,
    hash: Option<Pattern>,
}

impl ArtifactLinkPattern {
    const fn host(host: &'static str) -> Self {
        Self {
            host,
            path: None,
            search: None,
            hash: None,
        }
    }

    fn path(host: &'static str, path: &'static str) -> Self {
        Self {
            path: Some(Pattern::new(path)),
            ..Self::host(host)
        }
    }

    fn path_and_search(host: &'static str, path: &'static str, search: &'static str) -> Self {
        Self {
            path: Some(Pattern::new(path)),
            search: Some(Pattern::new(search)),
            ..Self::host(host)
        }
    }

    fn hash(host: &'static str, hash: &'static str) -> Self {
        Self {
            hash: Some(Pattern::new(hash)),
            ..Self::host(host)
        }
    }

    fn path_and_hash(host: &'static str, path: &'static str, hash: &'static str) -> Self {
        Self {
            path: Some(Pattern::new(path)),
            hash: Some(Pattern::new(hash)),
            ..Self::host(host)
        }
    }

    /// `host` is lower case and has no `www.`.
    fn matches(&self, host: &str, url: &Url) -> bool {
        let host_matches = match self.host.strip_prefix('*') {
            Some(domain) => host.ends_with(domain) && host.len() > domain.len(),
            None => host == self.host,
        };
        host_matches
            && self
                .path
                .as_ref()
                .is_none_or(|path| path.matches(url.path()))
            && self
                .search
                .as_ref()
                .is_none_or(|search| search.matches(&search_of(url)))
            && self
                .hash
                .as_ref()
                .is_none_or(|hash| hash.matches(&hash_of(url)))
    }
}

/// A service whose links are artifacts.
#[derive(Debug)]
pub struct ArtifactPlatform {
    pub id: &'static str,
    pub name: &'static str,
    pub kind: ArtifactPlatformKind,
    pub detection: ArtifactDetection,
    pub patterns: Vec<ArtifactLinkPattern>,
    name_from_url: Option<fn(&Url) -> Option<String>>,
    /// The part after `#` only points at a place inside the artifact, so it is not part of its key.
    pub fragment_is_anchor: bool,
    /// The parts of the query that say which page a link opens, when the path is the same for every page. The short
    /// link keeps the first one the link has.
    pub identity_parameters: &'static [&'static str],
}

/// `url.hostname` in lower case, with no `www.`.
fn plain_host(url: &Url) -> String {
    let host = url.host_str().unwrap_or_default().to_lowercase();
    host.strip_prefix("www.").map(str::to_owned).unwrap_or(host)
}

/// `url.hash`: empty for a link that ends in a bare `#`.
fn hash_of(url: &Url) -> String {
    js::filled(url.fragment()).map_or_else(String::new, |fragment| format!("#{fragment}"))
}

/// `url.search`: empty for a link that ends in a bare `?`.
fn search_of(url: &Url) -> String {
    js::filled(url.query()).map_or_else(String::new, |query| format!("?{query}"))
}

/// `decodeURIComponent`, or `None` where it throws: a `%` with no two hex digits, or bytes that are not UTF-8.
fn decode_component(text: &str) -> Option<String> {
    let mut decoded = Vec::with_capacity(text.len());
    let mut rest = text.as_bytes();
    while let [first, after @ ..] = rest {
        rest = after;
        if *first != b'%' {
            decoded.push(*first);
            continue;
        }
        let [high, low, after @ ..] = rest else {
            return None;
        };
        let digit = |byte: u8| char::from(byte).to_digit(16);
        decoded.push(u8::try_from(digit(*high)? * 16 + digit(*low)?).ok()?);
        rest = after;
    }
    String::from_utf8(decoded).ok()
}

/// A slug as words, or `None` when nothing is left of it.
fn words(slug: &str) -> Option<String> {
    let text = decode_component(slug).unwrap_or_else(|| slug.to_owned());
    let spaced = js::collapse(&text, |character| matches!(character, '-' | '_'));
    js::filled(Some(js::trim(&spaced))).map(str::to_owned)
}

/// The parts of the path that are not empty.
fn segments(url: &Url) -> impl DoubleEndedIterator<Item = &str> {
    url.path().split('/').filter(|part| !part.is_empty())
}

fn figma_name(url: &Url) -> Option<String> {
    words(segments(url).nth(2)?)
}

fn slug_before_id(url: &Url) -> Option<String> {
    let (slug, id) = segments(url).next_back()?.rsplit_once('-')?;
    let is_id = id.len() >= 20 && id.bytes().all(|byte| byte.is_ascii_alphanumeric());
    if is_id && !slug.is_empty() {
        words(slug)
    } else {
        None
    }
}

fn github_name(url: &Url) -> Option<String> {
    if plain_host(url) != "github.com" {
        return None;
    }
    let mut parts = segments(url);
    let (owner, repository, kind, number) =
        (parts.next()?, parts.next()?, parts.next()?, parts.next()?);
    matches!(kind, "issues" | "pull" | "discussions")
        .then(|| format!("{owner}/{repository} #{number}"))
}

fn substack_name(url: &Url) -> Option<String> {
    static SLUG: Pattern = Pattern::new(r"^(?:\/pub\/[^/]+)?\/p\/([^/]+)");
    words(SLUG.capture(url.path(), 1)?)
}

fn outline_name(url: &Url) -> Option<String> {
    static SLUG: Pattern = Pattern::new(r"^(?:\/s\/[^/]+)?\/doc\/([^/]+)-[A-Za-z0-9]{10}(?:\/|$)");
    let slug = SLUG.capture(url.path(), 1)?;
    if slug == "untitled" {
        None
    } else {
        words(slug)
    }
}

fn jira_name(url: &Url) -> Option<String> {
    static KEY: Pattern = Pattern::new(r"^\/browse\/([A-Z][A-Z0-9]*-\d+)");
    KEY.capture(url.path(), 1).map(str::to_owned)
}

/// Every platform, in the order a link is tried against them.
pub static ARTIFACT_PLATFORMS: LazyLock<[ArtifactPlatform; 52]> = LazyLock::new(|| {
    [
        ArtifactPlatform {
            id: "figma",
            name: "Figma",
            kind: ArtifactPlatformKind::Design,
            detection: ArtifactDetection::Messages,
            name_from_url: Some(figma_name),
            fragment_is_anchor: false,
            identity_parameters: &[],
            patterns: vec![
                ArtifactLinkPattern::path(
                    "figma.com",
                    r"^\/[a-z]+\/(?=[a-z]*[A-Z0-9])[A-Za-z0-9]{6,}",
                ),
                ArtifactLinkPattern::host("*.figma.site"),
            ],
        },
        ArtifactPlatform {
            id: "penpot",
            name: "Penpot",
            kind: ArtifactPlatformKind::Design,
            detection: ArtifactDetection::Messages,
            name_from_url: None,
            fragment_is_anchor: false,
            identity_parameters: &[],
            patterns: vec![ArtifactLinkPattern::hash(
                "design.penpot.app",
                r"^#\/(view|workspace)",
            )],
        },
        ArtifactPlatform {
            id: "sketch",
            name: "Sketch",
            kind: ArtifactPlatformKind::Design,
            detection: ArtifactDetection::Messages,
            name_from_url: None,
            fragment_is_anchor: false,
            identity_parameters: &[],
            patterns: vec![ArtifactLinkPattern::path("sketch.com", r"^\/(s|preview)\/")],
        },
        ArtifactPlatform {
            id: "framer",
            name: "Framer",
            kind: ArtifactPlatformKind::Design,
            detection: ArtifactDetection::Messages,
            name_from_url: None,
            fragment_is_anchor: false,
            identity_parameters: &[],
            patterns: vec![
                ArtifactLinkPattern::path("framer.com", r"^\/(projects|share)\/"),
                ArtifactLinkPattern::host("*.framer.app"),
                ArtifactLinkPattern::host("*.framer.website"),
            ],
        },
        ArtifactPlatform {
            id: "zeplin",
            name: "Zeplin",
            kind: ArtifactPlatformKind::Design,
            detection: ArtifactDetection::Messages,
            name_from_url: None,
            fragment_is_anchor: false,
            identity_parameters: &[],
            patterns: vec![
                ArtifactLinkPattern::path("app.zeplin.io", r"^\/(project|styleguide)\/"),
                ArtifactLinkPattern::path("zpl.io", r"^\/\w+"),
            ],
        },
        ArtifactPlatform {
            id: "canva",
            name: "Canva",
            kind: ArtifactPlatformKind::Design,
            detection: ArtifactDetection::Messages,
            name_from_url: None,
            fragment_is_anchor: false,
            identity_parameters: &[],
            patterns: vec![
                ArtifactLinkPattern::path("canva.com", r"^\/design\/[^/]+"),
                ArtifactLinkPattern::path("canva.link", r"^\/\w+"),
            ],
        },
        ArtifactPlatform {
            id: "uxpin",
            name: "UXPin",
            kind: ArtifactPlatformKind::Design,
            detection: ArtifactDetection::Messages,
            name_from_url: None,
            fragment_is_anchor: false,
            identity_parameters: &[],
            patterns: vec![ArtifactLinkPattern::path("preview.uxpin.com", r"^\/\w+")],
        },
        ArtifactPlatform {
            id: "axure",
            name: "Axure",
            kind: ArtifactPlatformKind::Design,
            detection: ArtifactDetection::Messages,
            name_from_url: None,
            fragment_is_anchor: false,
            identity_parameters: &[],
            patterns: vec![
                ArtifactLinkPattern::host("*.axshare.com"),
                ArtifactLinkPattern::path("app.axure.cloud", r"^\/\w+"),
            ],
        },
        ArtifactPlatform {
            id: "protopie",
            name: "ProtoPie",
            kind: ArtifactPlatformKind::Design,
            detection: ArtifactDetection::Messages,
            name_from_url: None,
            fragment_is_anchor: false,
            identity_parameters: &[],
            patterns: vec![ArtifactLinkPattern::path("cloud.protopie.io", r"^\/p\/")],
        },
        ArtifactPlatform {
            id: "balsamiq",
            name: "Balsamiq",
            kind: ArtifactPlatformKind::Design,
            detection: ArtifactDetection::Messages,
            name_from_url: None,
            fragment_is_anchor: false,
            identity_parameters: &[],
            patterns: vec![ArtifactLinkPattern::path("balsamiq.cloud", r"^\/\w+")],
        },
        ArtifactPlatform {
            id: "uizard",
            name: "Uizard",
            kind: ArtifactPlatformKind::Design,
            detection: ArtifactDetection::Messages,
            name_from_url: None,
            fragment_is_anchor: false,
            identity_parameters: &[],
            patterns: vec![ArtifactLinkPattern::path("app.uizard.io", r"^\/p\/")],
        },
        ArtifactPlatform {
            id: "stitch",
            name: "Stitch",
            kind: ArtifactPlatformKind::Design,
            detection: ArtifactDetection::Messages,
            name_from_url: None,
            fragment_is_anchor: false,
            identity_parameters: &[],
            patterns: vec![ArtifactLinkPattern::path(
                "stitch.withgoogle.com",
                r"^\/(projects|preview)\/",
            )],
        },
        ArtifactPlatform {
            id: "adobexd",
            name: "Adobe XD",
            kind: ArtifactPlatformKind::Design,
            detection: ArtifactDetection::Messages,
            name_from_url: None,
            fragment_is_anchor: false,
            identity_parameters: &[],
            patterns: vec![ArtifactLinkPattern::path("xd.adobe.com", r"^\/view\/")],
        },
        ArtifactPlatform {
            id: "claude",
            name: "Claude",
            kind: ArtifactPlatformKind::Ai,
            detection: ArtifactDetection::Messages,
            name_from_url: None,
            fragment_is_anchor: true,
            identity_parameters: &[],
            patterns: vec![
                ArtifactLinkPattern::path(
                    "claude.ai",
                    r"^\/(artifact|public\/artifacts|code\/artifact)\/",
                ),
                ArtifactLinkPattern::path("claude.site", r"^\/artifacts\/"),
            ],
        },
        ArtifactPlatform {
            id: "chatgpt",
            name: "ChatGPT",
            kind: ArtifactPlatformKind::Ai,
            detection: ArtifactDetection::Messages,
            name_from_url: None,
            fragment_is_anchor: false,
            identity_parameters: &[],
            patterns: vec![ArtifactLinkPattern::path(
                "chatgpt.com",
                r"^\/canvas\/shared\/",
            )],
        },
        ArtifactPlatform {
            id: "gemini",
            name: "Gemini",
            kind: ArtifactPlatformKind::Ai,
            detection: ArtifactDetection::Messages,
            name_from_url: None,
            fragment_is_anchor: false,
            identity_parameters: &[],
            patterns: vec![
                ArtifactLinkPattern::path("g.co", r"^\/gemini\/share\/"),
                ArtifactLinkPattern::path("gemini.google.com", r"^\/share\/"),
            ],
        },
        ArtifactPlatform {
            id: "v0",
            name: "v0",
            kind: ArtifactPlatformKind::Ai,
            detection: ArtifactDetection::Messages,
            name_from_url: None,
            fragment_is_anchor: false,
            identity_parameters: &[],
            patterns: vec![
                ArtifactLinkPattern::path("v0.app", r"^\/chat\/"),
                ArtifactLinkPattern::path("v0.dev", r"^\/(chat|t)\/"),
            ],
        },
        ArtifactPlatform {
            id: "lovable",
            name: "Lovable",
            kind: ArtifactPlatformKind::Ai,
            detection: ArtifactDetection::Messages,
            name_from_url: None,
            fragment_is_anchor: false,
            identity_parameters: &[],
            patterns: vec![
                ArtifactLinkPattern::path("lovable.dev", r"^\/projects\/"),
                ArtifactLinkPattern::host("*.lovable.app"),
            ],
        },
        ArtifactPlatform {
            id: "bolt",
            name: "Bolt",
            kind: ArtifactPlatformKind::Ai,
            detection: ArtifactDetection::Messages,
            name_from_url: None,
            fragment_is_anchor: false,
            identity_parameters: &[],
            patterns: vec![
                ArtifactLinkPattern::path("bolt.new", r"^\/~\/"),
                ArtifactLinkPattern::host("*.bolt.host"),
            ],
        },
        ArtifactPlatform {
            id: "miro",
            name: "Miro",
            kind: ArtifactPlatformKind::Whiteboard,
            detection: ArtifactDetection::Messages,
            name_from_url: None,
            fragment_is_anchor: false,
            identity_parameters: &[],
            patterns: vec![ArtifactLinkPattern::path(
                "miro.com",
                r"^\/app\/(board|live-embed)\/",
            )],
        },
        ArtifactPlatform {
            id: "excalidraw",
            name: "Excalidraw",
            kind: ArtifactPlatformKind::Whiteboard,
            detection: ArtifactDetection::Messages,
            name_from_url: None,
            fragment_is_anchor: false,
            identity_parameters: &[],
            patterns: vec![
                ArtifactLinkPattern::hash("excalidraw.com", r"^#(json|room)="),
                ArtifactLinkPattern::path("link.excalidraw.com", r"^\/p\/readonly\/"),
            ],
        },
        ArtifactPlatform {
            id: "tldraw",
            name: "tldraw",
            kind: ArtifactPlatformKind::Whiteboard,
            detection: ArtifactDetection::Messages,
            name_from_url: None,
            fragment_is_anchor: false,
            identity_parameters: &[],
            patterns: vec![ArtifactLinkPattern::path(
                "tldraw.com",
                r"^\/(f|p|r|ro|v|s)\/",
            )],
        },
        ArtifactPlatform {
            id: "whimsical",
            name: "Whimsical",
            kind: ArtifactPlatformKind::Whiteboard,
            detection: ArtifactDetection::Messages,
            name_from_url: Some(slug_before_id),
            fragment_is_anchor: false,
            identity_parameters: &[],
            patterns: vec![ArtifactLinkPattern::path(
                "whimsical.com",
                r"-[A-Za-z0-9]{22}$",
            )],
        },
        ArtifactPlatform {
            id: "lucid",
            name: "Lucid",
            kind: ArtifactPlatformKind::Whiteboard,
            detection: ArtifactDetection::Messages,
            name_from_url: None,
            fragment_is_anchor: false,
            identity_parameters: &[],
            patterns: vec![
                ArtifactLinkPattern::path("lucid.app", r"^\/(lucidchart|publicSegments)\/"),
                ArtifactLinkPattern::path(
                    "lucidchart.com",
                    r"^\/(documents|lucidchart|publicSegments)\/",
                ),
            ],
        },
        ArtifactPlatform {
            id: "drawio",
            name: "draw.io",
            kind: ArtifactPlatformKind::Whiteboard,
            detection: ArtifactDetection::Messages,
            name_from_url: None,
            fragment_is_anchor: false,
            identity_parameters: &[],
            patterns: vec![
                ArtifactLinkPattern::hash("app.diagrams.net", r"^#[GWHAUR]"),
                ArtifactLinkPattern::hash("app.draw.io", r"^#[GWHAUR]"),
                ArtifactLinkPattern::host("viewer.diagrams.net"),
            ],
        },
        ArtifactPlatform {
            id: "mermaid",
            name: "Mermaid",
            kind: ArtifactPlatformKind::Whiteboard,
            detection: ArtifactDetection::Messages,
            name_from_url: None,
            fragment_is_anchor: false,
            identity_parameters: &[],
            patterns: vec![ArtifactLinkPattern::path_and_hash(
                "mermaid.live",
                r"^\/(edit|view)",
                r"^#(pako|base64):",
            )],
        },
        // Google: never `*.google.com`, which would make every help page and console link in a description an
        // artifact. `/u/<n>/` names one of several accounts that are signed in.
        ArtifactPlatform {
            id: "googledocs",
            name: "Google Docs",
            kind: ArtifactPlatformKind::Document,
            detection: ArtifactDetection::Description,
            name_from_url: None,
            fragment_is_anchor: false,
            identity_parameters: &[],
            patterns: vec![ArtifactLinkPattern::path(
                "docs.google.com",
                r"^\/document\/(u\/\d+\/)?d\/",
            )],
        },
        ArtifactPlatform {
            id: "googleslides",
            name: "Google Slides",
            kind: ArtifactPlatformKind::Document,
            detection: ArtifactDetection::Description,
            name_from_url: None,
            fragment_is_anchor: false,
            identity_parameters: &[],
            patterns: vec![ArtifactLinkPattern::path(
                "docs.google.com",
                r"^\/presentation\/(u\/\d+\/)?d\/",
            )],
        },
        ArtifactPlatform {
            id: "googlesheets",
            name: "Google Sheets",
            kind: ArtifactPlatformKind::Document,
            detection: ArtifactDetection::Description,
            name_from_url: None,
            fragment_is_anchor: false,
            identity_parameters: &[],
            patterns: vec![ArtifactLinkPattern::path(
                "docs.google.com",
                r"^\/spreadsheets\/(u\/\d+\/)?d\/",
            )],
        },
        // Nothing of Google shows a form's own link with an account number, so that one is left out.
        ArtifactPlatform {
            id: "googleforms",
            name: "Google Forms",
            kind: ArtifactPlatformKind::Document,
            detection: ArtifactDetection::Description,
            name_from_url: None,
            fragment_is_anchor: false,
            identity_parameters: &[],
            patterns: vec![ArtifactLinkPattern::path(
                "docs.google.com",
                r"^\/forms\/d\/",
            )],
        },
        ArtifactPlatform {
            id: "googledrawings",
            name: "Google Drawings",
            kind: ArtifactPlatformKind::Document,
            detection: ArtifactDetection::Description,
            name_from_url: None,
            fragment_is_anchor: false,
            identity_parameters: &[],
            patterns: vec![ArtifactLinkPattern::path(
                "docs.google.com",
                r"^\/drawings\/(u\/\d+\/)?d\/",
            )],
        },
        ArtifactPlatform {
            id: "googledrive",
            name: "Google Drive",
            kind: ArtifactPlatformKind::Document,
            detection: ArtifactDetection::Description,
            name_from_url: None,
            fragment_is_anchor: false,
            identity_parameters: &["id"],
            // A file, a folder, and the older link that has its id in the query.
            patterns: vec![
                ArtifactLinkPattern::path("drive.google.com", r"^\/file\/d\/"),
                ArtifactLinkPattern::path(
                    "drive.google.com",
                    r"^\/drive\/(u\/\d+\/)?folders\/[\w-]+",
                ),
                ArtifactLinkPattern::path_and_search(
                    "drive.google.com",
                    r"^\/open$",
                    r"[?&]id=[\w-]+",
                ),
            ],
        },
        ArtifactPlatform {
            id: "notion",
            name: "Notion",
            kind: ArtifactPlatformKind::Document,
            detection: ArtifactDetection::Description,
            name_from_url: Some(slug_before_id),
            fragment_is_anchor: false,
            identity_parameters: &[],
            patterns: vec![
                ArtifactLinkPattern::path("app.notion.com", r"^\/p\/"),
                ArtifactLinkPattern::path("notion.so", r"^\/.+"),
                ArtifactLinkPattern::path("*.notion.site", r"^\/.+"),
            ],
        },
        ArtifactPlatform {
            id: "confluence",
            name: "Confluence",
            kind: ArtifactPlatformKind::Document,
            detection: ArtifactDetection::Description,
            name_from_url: None,
            fragment_is_anchor: false,
            identity_parameters: &[],
            patterns: vec![ArtifactLinkPattern::path("*.atlassian.net", r"^\/wiki\/")],
        },
        ArtifactPlatform {
            id: "outline",
            name: "Outline",
            kind: ArtifactPlatformKind::Document,
            detection: ArtifactDetection::Description,
            name_from_url: Some(outline_name),
            fragment_is_anchor: false,
            identity_parameters: &[],
            patterns: vec![
                ArtifactLinkPattern::path(
                    "*.getoutline.com",
                    r"^\/doc\/[^/]*-[A-Za-z0-9]{10}(?:\/|$)",
                ),
                ArtifactLinkPattern::path("*.getoutline.com", r"^\/s\/[^/]+"),
            ],
        },
        ArtifactPlatform {
            id: "microsoft365",
            name: "Microsoft 365",
            kind: ArtifactPlatformKind::Document,
            detection: ArtifactDetection::Description,
            name_from_url: None,
            fragment_is_anchor: false,
            identity_parameters: &[],
            patterns: vec![
                ArtifactLinkPattern::path("*.sharepoint.com", r"^\/:[wxpbf]:\/"),
                ArtifactLinkPattern::path("1drv.ms", r"^\/\w"),
            ],
        },
        ArtifactPlatform {
            id: "loom",
            name: "Loom",
            kind: ArtifactPlatformKind::Document,
            detection: ArtifactDetection::Description,
            name_from_url: None,
            fragment_is_anchor: false,
            identity_parameters: &[],
            patterns: vec![ArtifactLinkPattern::path("loom.com", r"^\/(share|embed)\/")],
        },
        ArtifactPlatform {
            id: "youtube",
            name: "YouTube",
            kind: ArtifactPlatformKind::Document,
            detection: ArtifactDetection::Description,
            name_from_url: None,
            fragment_is_anchor: false,
            identity_parameters: &["v", "list"],
            patterns: vec![
                ArtifactLinkPattern::path(
                    "youtube.com",
                    r"^\/(watch$|playlist$|(shorts|live|embed)\/[\w-]+)",
                ),
                ArtifactLinkPattern::path(
                    "m.youtube.com",
                    r"^\/(watch$|playlist$|(shorts|live|embed)\/[\w-]+)",
                ),
                ArtifactLinkPattern::path("youtu.be", r"^\/[\w-]{6,}"),
            ],
        },
        ArtifactPlatform {
            id: "coda",
            name: "Coda",
            kind: ArtifactPlatformKind::Document,
            detection: ArtifactDetection::Description,
            name_from_url: None,
            fragment_is_anchor: false,
            identity_parameters: &[],
            patterns: vec![
                ArtifactLinkPattern::path("coda.io", r"^\/d\/"),
                ArtifactLinkPattern::path("docs.superhuman.com", r"^\/d\/"),
            ],
        },
        ArtifactPlatform {
            id: "obsidian",
            name: "Obsidian",
            kind: ArtifactPlatformKind::Document,
            detection: ArtifactDetection::Description,
            name_from_url: None,
            fragment_is_anchor: false,
            identity_parameters: &[],
            patterns: vec![ArtifactLinkPattern::path(
                "publish.obsidian.md",
                r"^\/[^/]+",
            )],
        },
        ArtifactPlatform {
            id: "granola",
            name: "Granola",
            kind: ArtifactPlatformKind::Document,
            detection: ArtifactDetection::Description,
            name_from_url: None,
            fragment_is_anchor: false,
            identity_parameters: &[],
            patterns: vec![ArtifactLinkPattern::path(
                "notes.granola.ai",
                r"^\/d\/[\w-]+",
            )],
        },
        ArtifactPlatform {
            id: "substack",
            name: "Substack",
            kind: ArtifactPlatformKind::Document,
            detection: ArtifactDetection::Description,
            name_from_url: Some(substack_name),
            fragment_is_anchor: false,
            identity_parameters: &[],
            patterns: vec![
                ArtifactLinkPattern::path("open.substack.com", r"^\/pub\/[^/]+\/p\/[^/]+"),
                ArtifactLinkPattern::path("*.substack.com", r"^\/p\/[^/]+"),
            ],
        },
        ArtifactPlatform {
            id: "storybook",
            name: "Storybook",
            kind: ArtifactPlatformKind::DesignSystem,
            detection: ArtifactDetection::Messages,
            name_from_url: None,
            fragment_is_anchor: false,
            identity_parameters: &[],
            patterns: vec![ArtifactLinkPattern::host("*.chromatic.com")],
        },
        ArtifactPlatform {
            id: "zeroheight",
            name: "zeroheight",
            kind: ArtifactPlatformKind::DesignSystem,
            detection: ArtifactDetection::Messages,
            name_from_url: None,
            fragment_is_anchor: false,
            identity_parameters: &[],
            patterns: vec![
                ArtifactLinkPattern::path("zeroheight.com", r"^\/\w+\/(v|p)\/"),
                ArtifactLinkPattern::path("*.zeroheight.com", r"^\/\w+\/(v|p)\/"),
            ],
        },
        ArtifactPlatform {
            id: "github",
            name: "GitHub",
            kind: ArtifactPlatformKind::Tracker,
            detection: ArtifactDetection::Manual,
            name_from_url: Some(github_name),
            fragment_is_anchor: false,
            identity_parameters: &[],
            patterns: vec![
                ArtifactLinkPattern::path(
                    "github.com",
                    r"^\/[^/]+\/[^/]+\/(issues|pull|discussions)\/\d+",
                ),
                ArtifactLinkPattern::path("github.com", r"^\/[^/]+\/[^/]+\/(blob|tree)\/"),
                ArtifactLinkPattern::path("github.com", r"^\/[^/]+\/[^/]+\/wiki(\/|$)"),
                ArtifactLinkPattern::path(
                    "github.com",
                    r"^\/[^/]+\/[^/]+\/releases\/(tag\/[^/]+|latest)",
                ),
                ArtifactLinkPattern::path("github.com", r"^\/(orgs|users)\/[^/]+\/projects\/\d+"),
                ArtifactLinkPattern::path("gist.github.com", r"^\/([^/]+\/)?[0-9a-f]{20,}"),
                ArtifactLinkPattern::host("*.github.io"),
            ],
        },
        ArtifactPlatform {
            id: "azuredevops",
            name: "Azure DevOps",
            kind: ArtifactPlatformKind::Tracker,
            detection: ArtifactDetection::Manual,
            name_from_url: None,
            fragment_is_anchor: false,
            identity_parameters: &[],
            patterns: vec![ArtifactLinkPattern::path(
                "dev.azure.com",
                r"\/_(workitems|boards|wiki)\/",
            )],
        },
        ArtifactPlatform {
            id: "jira",
            name: "Jira",
            kind: ArtifactPlatformKind::Tracker,
            detection: ArtifactDetection::Manual,
            name_from_url: Some(jira_name),
            fragment_is_anchor: false,
            identity_parameters: &[],
            patterns: vec![ArtifactLinkPattern::path(
                "*.atlassian.net",
                r"^\/browse\/[A-Z][A-Z0-9]*-\d+",
            )],
        },
        ArtifactPlatform {
            id: "linear",
            name: "Linear",
            kind: ArtifactPlatformKind::Tracker,
            detection: ArtifactDetection::Manual,
            name_from_url: None,
            fragment_is_anchor: false,
            identity_parameters: &[],
            patterns: vec![ArtifactLinkPattern::path(
                "linear.app",
                r"^\/[^/]+\/(issue|project)\/",
            )],
        },
        ArtifactPlatform {
            id: "sentry",
            name: "Sentry",
            kind: ArtifactPlatformKind::Tracker,
            detection: ArtifactDetection::Manual,
            name_from_url: None,
            fragment_is_anchor: false,
            identity_parameters: &[],
            patterns: vec![
                ArtifactLinkPattern::path(
                    "*.sentry.io",
                    r"^\/(?!api\/)(?:[^/]+\/){0,2}issues\/(\d+|[A-Z0-9][A-Z0-9_-]*-[A-Z0-9]+)(\/|$)",
                ),
                ArtifactLinkPattern::path(
                    "sentry.io",
                    r"^\/(?!api\/)(?:[^/]+\/){0,2}issues\/(\d+|[A-Z0-9][A-Z0-9_-]*-[A-Z0-9]+)(\/|$)",
                ),
            ],
        },
        ArtifactPlatform {
            id: "trello",
            name: "Trello",
            kind: ArtifactPlatformKind::Tracker,
            detection: ArtifactDetection::Manual,
            name_from_url: None,
            fragment_is_anchor: false,
            identity_parameters: &[],
            patterns: vec![ArtifactLinkPattern::path("trello.com", r"^\/[bc]\/")],
        },
        ArtifactPlatform {
            id: "gitlab",
            name: "GitLab",
            kind: ArtifactPlatformKind::Tracker,
            detection: ArtifactDetection::Manual,
            name_from_url: None,
            fragment_is_anchor: false,
            identity_parameters: &[],
            patterns: vec![ArtifactLinkPattern::path(
                "gitlab.com",
                r"^\/.+\/-\/(issues|work_items|boards|merge_requests)\/\d+",
            )],
        },
        ArtifactPlatform {
            id: "bitbucket",
            name: "Bitbucket",
            kind: ArtifactPlatformKind::Tracker,
            detection: ArtifactDetection::Manual,
            name_from_url: None,
            fragment_is_anchor: false,
            identity_parameters: &[],
            patterns: vec![ArtifactLinkPattern::path(
                "bitbucket.org",
                r"^\/[^/]+\/[^/]+\/pull-requests\/\d+",
            )],
        },
    ]
});

/// The link as a URL, or `None` when it is not one http(s) address with nothing unsafe inside.
///
/// One difference to the original: a `..` right after a part such as `c:` does not remove that part, because
/// `url` takes it for a Windows drive.
#[must_use]
pub fn parse_artifact_url(text: &str) -> Option<Url> {
    let link = js::trim(text);
    if link.contains(|character| is_space(character) || character.is_control()) {
        return None;
    }
    let url = Url::parse(link).ok()?;
    matches!(url.scheme(), "https" | "http").then_some(url)
}

/// The platform a link belongs to, or `None` for a link to anywhere else.
#[must_use]
pub fn artifact_platform_of(link: &str) -> Option<&'static ArtifactPlatform> {
    platform_of_url(&parse_artifact_url(link)?)
}

/// [`artifact_platform_of`] for a link that is parsed already.
#[must_use]
pub fn platform_of_url(url: &Url) -> Option<&'static ArtifactPlatform> {
    let host = plain_host(url);
    ARTIFACT_PLATFORMS.iter().find(|platform| {
        platform
            .patterns
            .iter()
            .any(|pattern| pattern.matches(&host, url))
    })
}

/// One key per artifact, so the same link added twice is one row.
///
/// The scheme and the host are in lower case, and a slash at the end is dropped. The query stays: for Figma
/// it names the frame. The fragment stays too, except on a platform where it only points inside the page.
///
/// A bug of the original, kept: `http://a.com:443` has the key `https://a.com:443`, whose own key is
/// `https://a.com`. So a removed link of that form is not known again once its key was stored.
#[must_use]
pub fn artifact_key(link: &str) -> String {
    let Some(url) = parse_artifact_url(link) else {
        return js::trim(link).to_owned();
    };
    let hash = hash_of(&url);
    let is_anchor = !hash.is_empty()
        && platform_of_url(&url).is_some_and(|platform| platform.fragment_is_anchor);
    format!(
        "https://{}{}{}{}{}",
        plain_host(&url),
        url.port()
            .map_or_else(String::new, |port| format!(":{port}")),
        url.path().trim_end_matches('/'),
        search_of(&url),
        if is_anchor { "" } else { &hash },
    )
}

/// The name a link carries for itself, when its platform knows how to read one.
#[must_use]
pub fn artifact_name_from_url(link: &str) -> Option<String> {
    let url = parse_artifact_url(link)?;
    platform_of_url(&url)?
        .name_from_url
        .and_then(|read| read(&url))
}

/// The link cut down to its host and path, for a row with no name: `docs.google.com/document/d/1xR4`. What names
/// the page in the query stays, or every open link of Drive would read `drive.google.com/open`.
#[must_use]
pub fn artifact_short_link(link: &str) -> String {
    let Some(url) = parse_artifact_url(link) else {
        return link.to_owned();
    };
    let host = url.host_str().unwrap_or_default();
    let path = if url.path() == "/" { "" } else { url.path() };
    let short = format!("{}{path}", host.strip_prefix("www.").unwrap_or(host));
    let parameters = platform_of_url(&url).map_or(&[][..], |platform| platform.identity_parameters);
    let identity = parameters.iter().find_map(|parameter| {
        // As it is written: a decoded value could put a new line in a name that an agent reads.
        let value = url.query()?.split(['?', '&']).find_map(|part| {
            let value = part.strip_prefix(parameter)?.strip_prefix('=')?;
            let end = value.bytes().position(|byte| !may_end_id(byte));
            js::filled(Some(&value[..end.unwrap_or(value.len())]))
        })?;
        Some(format!("?{parameter}={value}"))
    });
    short + &identity.unwrap_or_default()
}

/// A letter, a digit, an underscore or a dash, which the id of a page can hold.
const fn may_end_id(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-')
}

/// The characters that end a link are spaces, quotes, angle brackets and control characters, which a
/// terminal's escape sequences begin with. So does `](`, so an address that is its own link text is two.
static URL_IN_TEXT: Pattern =
    Pattern::with_flags(r#"https?:\/\/(?:[^\s<>"'`\p{Cc}\]]|\](?!\())+"#, "u");

/// A text as units of one size, so that a place in it is found at once: bytes, or UTF-16 as the original counts.
trait Units {
    /// The unit at a place. Each part of a character that is not ASCII is above 127.
    fn unit(&self, at: usize) -> Option<u32>;

    /// The character that ends right before a place.
    fn before(&self, at: usize) -> Option<char>;

    /// The character that begins at a place.
    fn after(&self, at: usize) -> Option<char>;
}

/// What the original sees of a character that is two units of UTF-16: neither a letter nor a space.
const HALF: char = char::REPLACEMENT_CHARACTER;

impl Units for str {
    fn unit(&self, at: usize) -> Option<u32> {
        self.as_bytes().get(at).map(|byte| u32::from(*byte))
    }

    fn before(&self, at: usize) -> Option<char> {
        let character = self.get(..at)?.chars().next_back()?;
        Some(if character.len_utf16() == 1 {
            character
        } else {
            HALF
        })
    }

    fn after(&self, at: usize) -> Option<char> {
        let character = self.get(at..)?.chars().next()?;
        Some(if character.len_utf16() == 1 {
            character
        } else {
            HALF
        })
    }
}

impl Units for [u16] {
    fn unit(&self, at: usize) -> Option<u32> {
        self.get(at).map(|unit| u32::from(*unit))
    }

    fn before(&self, at: usize) -> Option<char> {
        self.after(at.checked_sub(1)?)
    }

    fn after(&self, at: usize) -> Option<char> {
        Some(char::from_u32(self.unit(at)?).unwrap_or(HALF))
    }
}

/// Reads how many underscores of emphasis are open at a place: 1 inside `_see https://...`, and 0 where none
/// opened or the last was closed.
///
/// It goes forward only, so a text full of links is read once, and it is asked in the order of the text. The
/// answer depends on the text and the place alone, so each reader of one text cuts a link the same way.
struct OpenUnderscores<'text, Text: Units + ?Sized> {
    text: &'text Text,
    read: usize,
    open: usize,
}

impl<'text, Text: Units + ?Sized> OpenUnderscores<'text, Text> {
    const fn new(text: &'text Text) -> Self {
        Self {
            text,
            read: 0,
            open: 0,
        }
    }

    fn holds(&self, at: usize, character: char) -> bool {
        self.text.unit(at) == Some(u32::from(character))
    }

    /// The first place from `at` on that is no space and no tab.
    fn past_blanks(&self, mut at: usize) -> usize {
        while self.holds(at, ' ') || self.holds(at, '\t') {
            at += 1;
        }
        at
    }

    /// Where the blank line ends that a new line at `at` begins. It ends a paragraph, and all emphasis in it.
    fn blank_line_end(&self, at: usize) -> Option<usize> {
        let end = self.past_blanks(at + 1);
        let end = end + usize::from(self.holds(end, '\r'));
        self.holds(end, '\n').then_some(end + 1)
    }

    fn at(&mut self, place: usize) -> usize {
        while self.read < place {
            let start = self.read;
            self.read += 1;
            if self.holds(start, '\n') {
                if let Some(end) = self.blank_line_end(start) {
                    (self.read, self.open) = (end, 0);
                }
            } else if self.holds(start, '_') {
                while self.holds(self.read, '_') {
                    self.read += 1;
                }
                let before = self.text.before(start).unwrap_or(' ');
                let after = self.text.after(self.read).unwrap_or(' ');
                if !is_space(after) && !is_before_no_emphasis(before) {
                    self.open = self.read - start;
                } else if !is_space(before) && !is_letter_or_digit(after) {
                    self.open = 0;
                }
            }
        }
        if self.is_markdown_address(place) {
            0
        } else {
            self.open
        }
    }

    /// The address of a Markdown link begins here: after `](`, and a space or a `<` at most. Emphasis cannot
    /// close inside of it.
    fn is_markdown_address(&self, place: usize) -> bool {
        let ends_with = |at: usize, character| at > 0 && self.holds(at - 1, character);
        let mut at = place - usize::from(ends_with(place, '<'));
        while ends_with(at, ' ') || ends_with(at, '\t') {
            at -= 1;
            // The original looks at four characters, and two of them are the brackets.
            if place - at > 2 {
                return false;
            }
        }
        ends_with(at, '(') && ends_with(at - 1, ']')
    }
}

fn is_letter_or_digit(character: char) -> bool {
    static LETTER_OR_DIGIT: Pattern = Pattern::with_flags(r"[\p{L}\p{N}]", "u");
    if character.is_ascii() {
        return character.is_ascii_alphanumeric();
    }
    LETTER_OR_DIGIT.matches(character.encode_utf8(&mut [0; 4]))
}

/// Underscores that open emphasis never follow a word or the middle of an address.
fn is_before_no_emphasis(character: char) -> bool {
    "/=&?#%+.-".contains(character) || is_letter_or_digit(character)
}

/// The link without the punctuation that ends a sentence or wraps it. A closing bracket stays when the link
/// opened it. An underscore can be the last character of an id, and a link without it opens another page. So
/// after a character that an id can hold, only those go that close emphasis opened before `start`, where the link
/// stands in its text.
///
/// One pass to count and one to cut, because agent output can hold a link of many kilobytes.
fn trim_link_tail<'link>(
    candidate: &'link str,
    start: usize,
    open_underscores: &mut OpenUnderscores<'_, impl Units + ?Sized>,
) -> &'link str {
    let mut closable = if candidate.contains('_') {
        open_underscores.at(start)
    } else {
        0
    };
    let count = |bracket: u8| candidate.bytes().filter(|byte| *byte == bracket).count();
    let mut unopened = [(b')', b'('), (b']', b'['), (b'}', b'{')]
        .map(|(close, open)| (close, count(close).saturating_sub(count(open))));
    let mut end = candidate.len();
    while let Some(&last) = candidate.as_bytes()[..end].last() {
        if last == b'_' {
            let rest = candidate[..end].trim_end_matches('_');
            let underscores = end - rest.len();
            let ends_an_id = rest.bytes().next_back().is_some_and(may_end_id);
            let trimmed = if ends_an_id {
                underscores.min(closable)
            } else {
                underscores
            };
            closable = closable.saturating_sub(trimmed);
            end -= trimmed;
            if trimmed < underscores {
                break;
            }
            continue;
        }
        if !b".,;:!?*~".contains(&last) {
            let stray = unopened
                .iter_mut()
                .find(|(close, left)| *close == last && *left > 0);
            let Some((_, left)) = stray else { break };
            *left -= 1;
        }
        end -= 1;
    }
    &candidate[..end]
}

/// Every run of text that has the shape of a link, in the order written.
fn link_candidates(text: &str) -> impl Iterator<Item = &str> {
    let mut open_underscores = OpenUnderscores::new(text);
    URL_IN_TEXT.regex().find_iter(text).map(move |found| {
        trim_link_tail(&text[found.range()], found.start(), &mut open_underscores)
    })
}

/// The artifact links in a text, in the order written, each once.
///
/// Without `documents`, a document platform's links are left out, as for an agent's messages. A task's
/// description keeps them. A tracker's links are never returned.
#[must_use]
pub fn find_artifact_links(text: &str, documents: bool) -> Vec<String> {
    let mut seen = HashSet::new();
    link_candidates(text)
        .filter(|link| {
            let detected =
                artifact_platform_of(link).is_some_and(|platform| match platform.detection {
                    ArtifactDetection::Messages => true,
                    ArtifactDetection::Description => documents,
                    ArtifactDetection::Manual => false,
                });
            detected && seen.insert(artifact_key(link))
        })
        .map(str::to_owned)
        .collect()
}

/// A Markdown link's text and address: `[Pricing page](https://...)`. The text may hold one level of
/// brackets. A bracket after `!` opens an image and one after `\` is plain text.
static MARKDOWN_LINK: Pattern = Pattern::with_flags(
    r#"(?<![!\\])\[((?:[^[\]\n]|\[[^[\]\n]*\]){1,200})\]\(\s*<?(https?:\/\/[^\s<>"'`\p{Cc}]+)"#,
    "u",
);

/// `[label]: https://...`, at most three spaces in, in a block quote too.
static LINK_DEFINITION: Pattern = Pattern::with_flags(
    r#"^(?:[ \t]*>)*[ \t]{0,3}\[([^[\]\n]{1,200})\]:[ \t]*<?(https?:\/\/[^\s<>"'`\p{Cc}]+)"#,
    "mu",
);

/// `[text][label]`, `[text][]` or `[text]`.
static REFERENCE_LINK: Pattern = Pattern::with_flags(
    r"(?<![!\\\]])\[((?:[^[\]\n]|\[[^[\]\n]*\]){1,200})\](?:\[([^[\]\n]{0,200})\])?(?![(:[])",
    "u",
);

/// A code fence, inside a list or a block quote too, and the rest of its line.
static FENCE_LINE: Pattern = Pattern::new(r"^(?:[ \t]*>)*[ \t]*(`{3,}|~{3,})([^\n]*)$");

/// A blank line: where a paragraph ends, and with it a code span.
static BLANK_LINE: Pattern = Pattern::new(r"\n[ \t]*\r?\n");

const NEWLINE: u16 = b'\n' as u16;
const BACKTICK: u16 = b'`' as u16;
const TILDE: u16 = b'~' as u16;

/// A link label as CommonMark matches it.
fn normalize_link_label(label: &str) -> String {
    js::join_spaces(js::trim(label)).to_lowercase()
}

/// A Markdown text in UTF-16, which is what the original counts in. Code is blanked in place, one space for
/// each unit, so a match in the blanked text has the same place in the text as it was written.
struct MarkdownText {
    written: Vec<u16>,
    blanked: Vec<u16>,
}

/// A link in a Markdown text: where it stands, the words it shows, and its address.
struct Mention {
    index: usize,
    text: String,
    url: String,
}

fn holds(units: &[u16], wanted: &str) -> bool {
    let wanted: Vec<u16> = wanted.encode_utf16().collect();
    units.windows(wanted.len()).any(|window| window == wanted)
}

impl MarkdownText {
    fn new(text: &str) -> Self {
        let written: Vec<u16> = text.encode_utf16().collect();
        let mut blanked = written.clone();
        if text.contains("```") || text.contains("~~~") {
            let ranges = fenced_code_ranges(&blanked);
            blank(&mut blanked, &ranges);
        }
        if blanked.contains(&BACKTICK) {
            let ranges = code_span_ranges(&blanked);
            blank(&mut blanked, &ranges);
        }
        Self { written, blanked }
    }

    /// The blanked text a group matched.
    fn group(&self, found: &Match, group: usize) -> Option<String> {
        found
            .group(group)
            .map(|range| String::from_utf16_lossy(&self.blanked[range]))
    }

    /// The link text as it was written, code included, without its backticks.
    fn written_text(&self, found: &Match) -> String {
        let range = found.group(1).unwrap_or_default();
        String::from_utf16_lossy(&self.written[range]).replace('`', "")
    }

    fn matches<'text>(
        &'text self,
        pattern: &'static Pattern,
    ) -> impl Iterator<Item = Match> + 'text {
        pattern.regex().find_from_utf16(&self.blanked, 0)
    }

    fn mentions(&self) -> Vec<Mention> {
        let mut mentions = Vec::new();
        // Cut as `link_candidates` cuts it, or a name would be kept for a link that nobody found.
        let address = |found: &Match, open_underscores: &mut OpenUnderscores<'_, [u16]>| {
            let url = self.group(found, 2).unwrap_or_default();
            let start = found.group(2).unwrap_or_default().start;
            trim_link_tail(&url, start, open_underscores).to_owned()
        };
        if holds(&self.blanked, "](") {
            let mut open_underscores = OpenUnderscores::new(&*self.written);
            mentions.extend(self.matches(&MARKDOWN_LINK).map(|found| Mention {
                index: found.start(),
                text: self.written_text(&found),
                url: address(&found, &mut open_underscores),
            }));
        }
        if holds(&self.blanked, "]:") {
            let mut open_underscores = OpenUnderscores::new(&*self.written);
            let mut definitions = HashMap::new();
            for found in self.matches(&LINK_DEFINITION) {
                let label = normalize_link_label(&self.group(&found, 1).unwrap_or_default());
                let url = || address(&found, &mut open_underscores);
                definitions.entry(label).or_insert_with(url);
            }
            if !definitions.is_empty() {
                mentions.extend(self.matches(&REFERENCE_LINK).filter_map(|found| {
                    let text = self.written_text(&found);
                    let label = self.group(&found, 2).filter(|label| !label.is_empty());
                    let url =
                        definitions.get(&normalize_link_label(label.as_ref().unwrap_or(&text)))?;
                    Some(Mention {
                        index: found.start(),
                        url: url.clone(),
                        text,
                    })
                }));
            }
        }
        mentions.sort_by_key(|mention| mention.index);
        mentions
    }
}

/// Turns the ranges to spaces, and keeps their newlines.
fn blank(units: &mut [u16], ranges: &[(usize, usize)]) {
    for (start, end) in ranges {
        for unit in &mut units[*start..*end] {
            if *unit != NEWLINE {
                *unit = b' '.into();
            }
        }
    }
}

/// The fenced code blocks. A fence that never closes is text, because a cut message is not a whole document,
/// and code up to its end would take the name of every link after it.
fn fenced_code_ranges(text: &[u16]) -> Vec<(usize, usize)> {
    let mut ranges = Vec::new();
    let mut open: Option<(usize, u16, usize)> = None;
    let mut start = 0;
    for line in text.split(|unit| *unit == NEWLINE) {
        let end = start + line.len();
        let fence = FENCE_LINE.regex().find_from_ucs2(line, 0).next();
        let groups = fence.and_then(|fence| Some((fence.group(1)?, fence.group(2)?)));
        if let Some((marks, rest)) = groups {
            let mark = line[marks.start];
            let rest = &line[rest];
            match open {
                // A backtick fence has no backtick after it: "```js```" is a code span.
                None if mark == TILDE || !rest.contains(&BACKTICK) => {
                    open = Some((start, mark, marks.len()))
                }
                None => {}
                Some((opened, open_mark, length)) => {
                    let is_blank = String::from_utf16_lossy(rest).chars().all(is_space);
                    if mark == open_mark && marks.len() >= length && is_blank {
                        ranges.push((opened, end));
                        open = None;
                    }
                }
            }
        }
        start = end + 1;
    }
    ranges
}

/// The code spans: a run of backticks up to the next run of the same length in the same paragraph. Each run
/// is read once, so a message full of stray backticks costs no more than one with none.
fn code_span_ranges(text: &[u16]) -> Vec<(usize, usize)> {
    let mut runs: Vec<(usize, usize)> = Vec::new();
    for (at, _) in text
        .iter()
        .enumerate()
        .filter(|(_, unit)| **unit == BACKTICK)
    {
        match runs.last_mut() {
            Some((_, end)) if *end == at => *end += 1,
            _ => runs.push((at, at + 1)),
        }
    }
    if runs.len() < 2 {
        return Vec::new();
    }
    let blanks: Vec<usize> = BLANK_LINE
        .regex()
        .find_from_ucs2(text, 0)
        .map(|found| found.start())
        .collect();
    let mut next_same_length = vec![None; runs.len()];
    let mut latest_by_length = HashMap::new();
    for (index, (start, end)) in runs.iter().enumerate().rev() {
        next_same_length[index] = latest_by_length.insert(end - start, index);
    }
    let mut ranges = Vec::new();
    let mut index = 0;
    while let Some((start, end)) = runs.get(index) {
        let first_blank = blanks.get(blanks.partition_point(|blank| blank < end));
        let partner = next_same_length[index]
            .filter(|partner: &usize| first_blank.is_none_or(|blank| *blank > runs[*partner].0));
        if let Some(partner) = partner {
            ranges.push((*start, runs[partner].1));
            index = partner;
        }
        index += 1;
    }
    ranges
}

const GENERIC_LINK_TEXT: [&str; 17] = [
    "here",
    "click here",
    "link",
    "this link",
    "the link",
    "this",
    "that",
    "it",
    "open",
    "open it",
    "view",
    "view it",
    "see",
    "url",
    "page",
    "this page",
    "the page",
];

const PLATFORM_NOUNS: [&str; 16] = [
    "board",
    "canvas",
    "deck",
    "design",
    "diagram",
    "doc",
    "document",
    "file",
    "folder",
    "link",
    "page",
    "project",
    "prototype",
    "sheet",
    "site",
    "whiteboard",
];

/// The text says only which platform the link is on, as in "the Figma files", which its logo says already.
fn names_only_platform(lowered: &str, platform_name: &str) -> bool {
    let text = match lowered.split_once(is_space) {
        Some(("the" | "a" | "an" | "my" | "our" | "this", rest)) => rest,
        _ => lowered,
    };
    let platform = platform_name.to_lowercase();
    let platform = platform.strip_suffix('s').unwrap_or(&platform);
    let Some(rest) = js::trim(text).strip_prefix(platform) else {
        return false;
    };
    let is_noun = |word: &str| {
        let endings = |noun: &str| {
            word.strip_prefix(noun)
                .is_some_and(|end| matches!(end, "" | "s" | "es"))
        };
        PLATFORM_NOUNS.into_iter().any(endings)
    };
    [Some(rest), rest.strip_prefix('s')]
        .into_iter()
        .flatten()
        .any(|rest| {
            rest.is_empty()
                || (rest.starts_with(is_space) && is_noun(rest.trim_start_matches(is_space)))
        })
}

const MAX_LINK_TEXT_NAME: usize = 120;

/// The link text as a name, or `None` when it says nothing: "here", an address, a whole sentence.
fn name_from_link_text(text: &str, url: &str) -> Option<String> {
    static IMAGE: Pattern = Pattern::new(r"!\[[^[\]\n]*\]\([^()\n]*\)");
    static ADDRESS: Pattern = Pattern::with_flags(r"\.[a-z]{2,}(?:[/:?#]|$)", "i");
    let without_images = IMAGE.regex().replace_all(text, "");
    let wraps = |character: char| matches!(character, '*' | '_' | '`') || is_space(character);
    let name = js::join_spaces(without_images.trim_matches(wraps));
    if name.is_empty() || js::length(&name) > MAX_LINK_TEXT_NAME {
        return None;
    }
    let lowered = name.to_lowercase();
    let lowered = lowered.trim_end_matches(['.', ',', ';', ':', '!', '?']);
    if GENERIC_LINK_TEXT.contains(&lowered) {
        return None;
    }
    if artifact_platform_of(url).is_some_and(|platform| names_only_platform(lowered, platform.name))
    {
        return None;
    }
    let is_address = name.contains("://") || (!name.contains(is_space) && ADDRESS.matches(&name));
    (!is_address).then_some(name)
}

/// [`find_artifact_links`], each named by its Markdown link text when that names the page.
#[must_use]
pub fn find_named_artifact_links(text: &str, documents: bool) -> Vec<TaskArtifactInput> {
    let links = find_artifact_links(text, documents);
    if links.is_empty() {
        return Vec::new();
    }
    let mut names: HashMap<String, String> = HashMap::new();
    if text.contains("](") || text.contains("]:") {
        for mention in MarkdownText::new(text).mentions() {
            let key = artifact_key(&mention.url);
            if names.contains_key(&key) {
                continue;
            }
            if let Some(name) = name_from_link_text(&mention.text, &mention.url) {
                names.insert(key, name);
            }
        }
    }
    let named = |url: String| {
        let name = names.get(&artifact_key(&url)).cloned();
        TaskArtifactInput {
            url,
            name_from: name.as_ref().map(|_| TaskArtifactNameFrom::Link.into()),
            name: name.map(Some),
            account_id: None,
        }
    };
    links.into_iter().map(named).collect()
}

/// Every http(s) link in a text, of a platform or not, each once.
#[must_use]
pub fn find_links(text: &str) -> Vec<String> {
    let mut seen = HashSet::new();
    link_candidates(text)
        .filter(|link| parse_artifact_url(link).is_some() && seen.insert(*link))
        .map(str::to_owned)
        .collect()
}

const PRIVATE_SUFFIXES: [&str; 12] = [
    ".local",
    ".localhost",
    ".internal",
    ".intranet",
    ".lan",
    ".home",
    ".home.arpa",
    ".corp",
    ".test",
    ".example",
    ".invalid",
    ".ts.net",
];

/// Whether a host is on this computer or a private network, so no service outside can open it.
#[must_use]
pub fn is_private_host(hostname: &str) -> bool {
    let lowered = hostname.to_lowercase();
    let host = lowered.strip_suffix('.').unwrap_or(&lowered);
    let is_address = host.contains(':')
        || host
            .bytes()
            .all(|byte| byte.is_ascii_digit() || byte == b'.');
    !host.contains('.')
        || is_address
        || PRIVATE_SUFFIXES.iter().any(|suffix| host.ends_with(suffix))
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::load;
    use proptest::prelude::*;
    use serde_json::json;

    const CRATE: &str = env!("CARGO_MANIFEST_DIR");

    #[test]
    fn has_the_same_platforms() {
        for case in load(CRATE, "newer/artifact-platforms") {
            let source =
                |pattern: &Option<Pattern>| pattern.as_ref().map(|pattern| pattern.source());
            let platforms: Vec<_> = ARTIFACT_PLATFORMS
                .iter()
                .map(|platform| {
                    json!({
                        "id": platform.id,
                        "name": platform.name,
                        "kind": platform.kind,
                        "detection": platform.detection,
                        "readsName": platform.name_from_url.is_some(),
                        "fragmentIsAnchor": platform.fragment_is_anchor,
                        "identityParameters": platform.identity_parameters,
                        "patterns": platform.patterns.iter().map(|pattern| {
                            json!([pattern.host, source(&pattern.path), source(&pattern.search), source(&pattern.hash)])
                        }).collect::<Vec<_>>(),
                    })
                })
                .collect();
            case.assert_returns(&platforms);
        }
    }

    #[test]
    fn a_slug_that_cannot_be_decoded_stays_as_it_is_written() {
        // `decodeURIComponent` throws for each of these.
        for slug in ["half%4", "alone%", "not%zz", "not-utf8%ff"] {
            assert_eq!(decode_component(slug), None, "{slug}");
        }
        assert_eq!(words("plan%4").as_deref(), Some("plan%4"));
        assert_eq!(words("caf%C3%A9-plan").as_deref(), Some("café plan"));
    }

    #[test]
    fn reads_a_link() {
        for case in load(CRATE, "newer/artifact-link") {
            let link: String = case.argument(0);
            case.assert_returns(&json!({
                "href": parse_artifact_url(&link).map(String::from),
                "platform": artifact_platform_of(&link).map(|platform| platform.id),
                "key": artifact_key(&link),
                "name": artifact_name_from_url(&link),
                "short": artifact_short_link(&link),
            }));
        }
    }

    #[test]
    fn finds_the_links_in_a_text() {
        for case in load(CRATE, "newer/artifact-links-in-text") {
            let text: String = case.argument(0);
            case.assert_returns(&json!({
                "messages": find_named_artifact_links(&text, false),
                "description": find_named_artifact_links(&text, true),
                "links": find_links(&text),
            }));
            let named = find_named_artifact_links(&text, true);
            let urls: Vec<String> = named.into_iter().map(|link| link.url).collect();
            assert_eq!(urls, find_artifact_links(&text, true));
        }
    }

    /// The original's own test, whose texts are too long to record. Each is quick only when the scan is linear.
    #[test]
    fn reads_hostile_markdown_in_linear_time() {
        let figma = "https://www.figma.com/design/AbC123xyz/My-File";
        for text in [
            format!("{}[x]({figma})", "```\n".repeat(50_000)),
            format!("{}[x]({figma})", "`a\n\n".repeat(200_000)),
            format!("{}[x]({figma})", "``a` ".repeat(200_000)),
            format!("{}{figma}", "[a](".repeat(20_000)),
            format!("{}{figma} [a]", "[a]: ".repeat(20_000)),
            format!("{}]({figma})", "[a [b] ".repeat(30_000)),
            format!("{}[1]: {figma}\n[x][1]", "> ".repeat(100_000)),
            format!("{figma}{}", ")".repeat(200_000)),
            format!("{}see {figma}{}", "_".repeat(200_000), "_".repeat(200_000)),
            format!("{}{figma}_", "\n \t".repeat(200_000)),
        ] {
            assert_eq!(find_named_artifact_links(&text, false).len(), 1);
        }
    }

    /// Eight times the text takes about eight times as long, and 64 times when a part of the scan reads all of
    /// it again for each link. The best of three runs counts, because the computer has other work too.
    #[test]
    fn eight_times_the_hostile_markdown_takes_about_eight_times_as_long() {
        let figma = "https://www.figma.com/design/AbC123xyz/My-File";
        let took = |text: &str| {
            let started = std::time::Instant::now();
            assert_eq!(find_named_artifact_links(text, false).len(), 1);
            started.elapsed()
        };
        for (repeated, end) in [
            ("```\n", format!("[x]({figma})")),
            ("`a\n\n", format!("[x]({figma})")),
            ("``a` ", format!("[x]({figma})")),
            ("[a](", figma.to_owned()),
            ("[a]: ", format!("{figma} [a]")),
            ("[a [b] ", format!("]({figma})")),
            ("> ", format!("[1]: {figma}\n[x][1]")),
        ] {
            let text = |count: usize| format!("{}{end}", repeated.repeat(count));
            let (short, long) = (text(5_000), text(40_000));
            let short = (0..3).map(|_| took(&short)).min().unwrap();
            let is_linear = (0..3).any(|_| took(&long) < short * 24);
            assert!(
                is_linear,
                "{repeated:?} eight times as often: {short:?} before"
            );
        }
    }

    /// Twenty thousand links that end in an underscore are read in one go, by name and without. A reader that began
    /// again for each link would read the text as often as there are links.
    #[test]
    fn eight_times_the_links_that_end_in_an_underscore_take_about_eight_times_as_long() {
        let folder = "https://drive.google.com/drive/folders/1xR4abc";
        let bare = |index: usize| format!("{folder}{index}_ ");
        let named = |index: usize| format!("[Assets {index}]({folder}{index}_) ");
        let took = |text: &str, count: usize| {
            let started = std::time::Instant::now();
            assert_eq!(find_named_artifact_links(text, true).len(), count);
            started.elapsed()
        };
        for link in [&bare as &dyn Fn(usize) -> String, &named] {
            let text = |count: usize| (0..count).map(link).collect::<String>();
            let (short, long) = (text(2_500), text(20_000));
            let short = (0..3).map(|_| took(&short, 2_500)).min().unwrap();
            let is_linear = (0..3).any(|_| took(&long, 20_000) < short * 24);
            assert!(is_linear, "{:?}: {short:?} before", link(0));
        }
    }

    #[test]
    fn knows_a_private_host() {
        for case in load(CRATE, "is-private-host") {
            case.assert_returns(&is_private_host(&case.argument::<String>(0)));
        }
    }

    proptest! {
        #[test]
        fn a_key_is_its_own_key(link in "https?://(www\\.)?[a-z]{1,8}\\.com(:[1-9][0-9]{2})?/[a-zA-Z0-9/%é ?#-]{0,20}") {
            // The key of `http://a.com:443` keeps the port, and the key of that key does not. The recording has both.
            prop_assume!(!link.contains(":443"));
            let key = artifact_key(&link);
            prop_assert_eq!(artifact_key(&key), key);
        }

        /// Bytes and UTF-16 are two ways to count, and both cut a link at the same place.
        #[test]
        fn a_link_is_cut_the_same_in_bytes_and_in_utf16(before in "[_ \\n\\ta.é\u{1d504}😀<(\\]-]{0,12}", tail in "[_.a)]{0,6}") {
            let text = format!("{before}https://example.org/a{tail}");
            let units: Vec<u16> = text.encode_utf16().collect();
            let link = format!("https://example.org/a{tail}");
            let in_bytes = trim_link_tail(&link, before.len(), &mut OpenUnderscores::new(&*text));
            let place = before.encode_utf16().count();
            prop_assert_eq!(in_bytes, trim_link_tail(&link, place, &mut OpenUnderscores::new(&*units)));
        }

        #[test]
        fn any_text_is_read(text in "([\\[\\]()`~:!> \n]|https://miro\\.com/app/board/a|é|😀|a){0,40}") {
            let _ = find_named_artifact_links(&text, true);
        }
    }
}
