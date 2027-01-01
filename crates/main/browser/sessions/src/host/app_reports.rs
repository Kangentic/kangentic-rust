//! Hands what this crate reports to the app's own usage and error reports, which send nothing.

use std::collections::HashMap;
use std::sync::Arc;

use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::handled_report::{
    ChokepointDetails, ChokepointReporter, ErrorReports, ReportLevel,
};
use kangentic_analytics::analytics::renderer_classification::RendererClassification;
use kangentic_analytics::analytics::usage::{AnalyticsFeature, UsageAnalytics, UsageEvents};

use crate::host::outside::{FailureLevel, FailureSource, HandledFailure, Reports};
use crate::registry::guest_stores::GuestId;

pub struct AppReportsParts {
    pub errors: Arc<dyn ErrorReports>,
    pub events: Arc<dyn UsageEvents>,
    pub usage: Arc<UsageAnalytics>,
    pub pages: Arc<RendererClassification>,
}

pub struct AppReports {
    parts: AppReportsParts,
    /// Each part of the app reports the same failure once a run, whatever the others reported.
    reporters: HashMap<FailureSource, ChokepointReporter>,
}

impl AppReports {
    #[must_use]
    pub fn new(parts: AppReportsParts) -> Self {
        let reporters = FailureSource::ALL.map(|source| {
            let reporter = ChokepointReporter::new(source.as_str(), Arc::clone(&parts.errors));
            (source, reporter)
        });
        Self {
            parts,
            reporters: HashMap::from(reporters),
        }
    }
}

fn owned(tags: Vec<(&'static str, String)>) -> impl Iterator<Item = (String, String)> {
    tags.into_iter()
        .map(|(name, value)| (name.to_owned(), value))
}

impl Reports for AppReports {
    fn failure(&self, failure: HandledFailure) {
        let Some(reporter) = self.reporters.get(&failure.source) else {
            return;
        };
        // The name alone, because a report never has an error's own words in it.
        let error = Caught::named(&failure.name, "");
        reporter.report(
            &error,
            ChokepointDetails {
                tags: owned(failure.tags).collect(),
                detail_tags: owned(failure.detail_tags).collect(),
                level: match failure.level {
                    FailureLevel::Warning => ReportLevel::Warning,
                    FailureLevel::Error => ReportLevel::Error,
                },
                ..ChokepointDetails::default()
            },
        );
    }

    fn event(&self, name: &'static str, props: &[(&'static str, &'static str)]) {
        let props = props
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).into()))
            .collect();
        self.parts.events.track_event(name, Some(props));
    }

    fn browser_pane_used(&self) {
        self.parts
            .usage
            .track_feature_used(AnalyticsFeature::BrowserPane);
    }

    fn mark_browser_guest(&self, guest: GuestId) {
        self.parts.pages.mark_browser_guest(guest);
    }

    fn mark_artifact_viewer(&self, guest: GuestId) {
        self.parts.pages.mark_artifact_viewer(guest);
    }
}
