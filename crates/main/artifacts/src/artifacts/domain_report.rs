//! Tells which sites hold artifacts that the app does not know. Only the site's name is sent.

use std::collections::HashSet;
use std::sync::Arc;

use kangentic_analytics::analytics::error_reporting::ErrorReporting;
use kangentic_analytics::analytics::run_state::Tags;
use kangentic_shared_content::artifacts::platforms::{
    artifact_platform_of, is_private_host, parse_artifact_url,
};
use kangentic_shared_types::{TaskArtifact, TaskArtifactSource};

/// Messages about the app that are no error.
pub trait MessageReports: Send + Sync {
    /// `isErrorReportingActive()`
    fn is_active(&self) -> bool;

    /// `reportHandledMessage(message, tags, fingerprint)`: whether it was sent.
    fn report_message(&self, message: &str, tags: Tags, fingerprint: Vec<String>) -> bool;
}

impl MessageReports for ErrorReporting {
    fn is_active(&self) -> bool {
        Self::is_active(self)
    }

    fn report_message(&self, message: &str, tags: Tags, fingerprint: Vec<String>) -> bool {
        Self::report_message(self, message, tags, Some(fingerprint), Default::default())
    }
}

/// `unrecognisedArtifactDomain(link)`: the site of a link to somewhere the app does not know. `None` for a
/// known platform and for a private address.
#[must_use]
pub fn unrecognised_artifact_domain(link: &str) -> Option<String> {
    let url = parse_artifact_url(link)?;
    if artifact_platform_of(url.as_str()).is_some() {
        return None;
    }
    let host = url.host_str().unwrap_or_default().to_lowercase();
    let host = host.strip_prefix("www.").unwrap_or(&host);
    let host = host.strip_suffix('.').unwrap_or(host);
    (!is_private_host(host)).then(|| host.to_owned())
}

/// Endings of two labels that many sites share.
const TWO_LABEL_SUFFIXES: [&str; 16] = [
    "co.uk", "org.uk", "ac.uk", "gov.uk", "com.au", "net.au", "org.au", "co.nz", "co.jp", "co.in",
    "co.za", "com.br", "com.mx", "com.cn", "com.tw", "co.kr",
];

/// `collapseTenantLabels(host)`: the site without the part in front of it, which often names a customer.
#[must_use]
pub fn collapse_tenant_labels(host: &str) -> String {
    let labels: Vec<&str> = host.split('.').collect();
    let last = |count: usize| labels[labels.len().saturating_sub(count)..].join(".");
    let site_labels = if TWO_LABEL_SUFFIXES.contains(&last(2).as_str()) {
        3
    } else {
        2
    };
    if labels.len() <= site_labels {
        host.to_owned()
    } else {
        format!("*.{}", last(site_labels))
    }
}

/// Reports each unknown site once in the life of an install.
pub struct ArtifactDomainReports {
    reports: Arc<dyn MessageReports>,
    claim: Box<dyn Fn(&str) -> bool + Send + Sync>,
}

impl ArtifactDomainReports {
    /// `claim` is `UsageAnalytics::claim_artifact_domain_report`: true the first time it is asked for a site.
    #[must_use]
    pub fn new(
        reports: Arc<dyn MessageReports>,
        claim: impl Fn(&str) -> bool + Send + Sync + 'static,
    ) -> Self {
        Self {
            reports,
            claim: Box::new(claim),
        }
    }

    /// `reportAddedArtifactDomains(before, after, source)`: the rows a write added.
    pub fn report_added(
        &self,
        before: &[TaskArtifact],
        after: &[TaskArtifact],
        source: TaskArtifactSource,
    ) {
        let known: HashSet<&str> = before
            .iter()
            .map(|artifact| artifact.url.as_str())
            .collect();
        let added = after.iter().map(|artifact| artifact.url.as_str());
        self.report(added.filter(|url| !known.contains(url)), source);
    }

    /// `reportUnrecognisedArtifactDomains(links, source)`
    pub fn report<'a>(&self, links: impl IntoIterator<Item = &'a str>, source: TaskArtifactSource) {
        if !self.reports.is_active() {
            return;
        }
        for host in links.into_iter().filter_map(unrecognised_artifact_domain) {
            let domain = collapse_tenant_labels(&host);
            if domain.is_empty() || !(self.claim)(&domain) {
                continue;
            }
            let tags = Tags::from([
                ("artifact_domain".to_owned(), domain.clone()),
                ("artifact_source".to_owned(), source.as_str().to_owned()),
            ]);
            let fingerprint = vec!["unrecognised-artifact-domain".to_owned(), domain];
            self.reports
                .report_message("Unrecognised artifact domain", tags, fingerprint);
        }
    }
}
