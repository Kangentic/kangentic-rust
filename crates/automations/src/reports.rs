//! The failures this crate reports, each through its own chokepoint of
//! [`handled-report.ts`](kangentic_analytics_push).

use std::cell::RefCell;
use std::collections::HashMap;
use std::error::Error;
use std::fmt;
use std::rc::Rc;
use std::sync::Arc;

use kangentic_agent_common::shared::abort_utils::is_abort_error;
use kangentic_analytics_push::analytics::handled_report::{
    ChokepointDetails, ChokepointReporter, ErrorReports,
};
use kangentic_analytics_push::analytics::{caught::Caught, run_state::Tags};

use crate::app::{ErrorFacts, FixedTags, Reports};
use crate::errors::AutomationError;

/// [`Reports`] with one [`ChokepointReporter`] for each source.
pub struct ChokepointReports {
    reports: Arc<dyn ErrorReports>,
    facts: Rc<dyn ErrorFacts>,
    reporters: RefCell<HashMap<&'static str, Rc<ChokepointReporter>>>,
}

impl ChokepointReports {
    #[must_use]
    pub fn new(reports: Arc<dyn ErrorReports>, facts: Rc<dyn ErrorFacts>) -> Self {
        Self {
            reports,
            facts,
            reporters: RefCell::default(),
        }
    }

    /// What a report says of an error: this crate knows its own, and the owner of any other knows that one.
    fn caught(&self, error: &(dyn Error + 'static)) -> Caught {
        if let Some(caught) = error.downcast_ref::<Caught>() {
            return caught.clone();
        }
        if is_abort_error(error) {
            return Caught::named("AbortError", &error.to_string());
        }
        let own = error.downcast_ref::<AutomationError>();
        match own.and_then(AutomationError::name) {
            Some(name) => Caught::named(name, &error.to_string()),
            None => self.facts.caught(error),
        }
    }
}

impl Reports for ChokepointReports {
    fn report(
        &self,
        source: &'static str,
        error: &(dyn Error + 'static),
        tags: FixedTags<'_>,
        detail_tags: FixedTags<'_>,
    ) {
        let reporter = {
            let mut reporters = self.reporters.borrow_mut();
            let new = || Rc::new(ChokepointReporter::new(source, self.reports.clone()));
            reporters.entry(source).or_insert_with(new).clone()
        };
        let owned = |tags: FixedTags<'_>| -> Tags {
            let tags = tags.iter();
            tags.map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
                .collect()
        };
        let details = ChokepointDetails {
            tags: owned(tags),
            detail_tags: owned(detail_tags),
            ..ChokepointDetails::default()
        };
        reporter.report(&self.caught(error), details);
    }
}

impl fmt::Debug for ChokepointReports {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ChokepointReports")
            .finish_non_exhaustive()
    }
}
