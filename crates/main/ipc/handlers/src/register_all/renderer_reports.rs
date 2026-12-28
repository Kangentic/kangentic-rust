//! What the pages tell the usage counts. What a page sends is checked here, because a page can send anything.

use std::fmt;
use std::sync::Arc;

use kangentic_analytics::analytics::client::{
    Analytics, MAX_ANALYTICS_STRING_LENGTH, sanitize_error_message,
};
use kangentic_analytics::analytics::umami::UmamiProps;
use kangentic_analytics::analytics::usage::{AnalyticsFeature, UsageAnalytics};
use kangentic_shared_domain::js;
use kangentic_shared_types::Number;
use serde_json::Value;

/// The usage counts.
pub trait UsageCounts {
    /// `trackEvent`
    fn track_event(&self, name: &str, props: UmamiProps);

    /// `trackFeatureUsed`
    fn track_feature_used(&self, feature: AnalyticsFeature);

    /// `getAnalyticsClientId`: `None` until the start of the app has found it.
    fn client_id(&self) -> Option<String>;
}

/// The real [`UsageCounts`].
#[derive(Clone)]
pub struct CountsInApp {
    pub analytics: Arc<Analytics>,
    pub usage: Arc<UsageAnalytics>,
}

impl UsageCounts for CountsInApp {
    fn track_event(&self, name: &str, props: UmamiProps) {
        self.analytics.track_event(name, Some(props));
    }

    fn track_feature_used(&self, feature: AnalyticsFeature) {
        self.usage.track_feature_used(feature);
    }

    fn client_id(&self) -> Option<String> {
        self.analytics.client_id()
    }
}

impl fmt::Debug for CountsInApp {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CountsInApp")
            .finish_non_exhaustive()
    }
}

/// `String(value)`
fn text_of(value: &Value) -> String {
    match value {
        Value::Null => "null".to_owned(),
        Value::Bool(value) => value.to_string(),
        Value::Number(number) => Number::new(number.as_f64().unwrap_or(f64::NAN)).to_string(),
        Value::String(text) => text.clone(),
        Value::Array(items) => {
            let texts = items.iter().map(|item| match item {
                Value::Null => String::new(),
                item => text_of(item),
            });
            texts.collect::<Vec<_>>().join(",")
        }
        Value::Object(_) => "[object Object]".to_owned(),
    }
}

/// `TRACK_RENDERER_ERROR`: a page failed. `context` is a `RendererErrorContext`, and says which part of the page did.
pub fn track_renderer_error(counts: &dyn UsageCounts, message: &Value, context: Option<&Value>) {
    let message = match message {
        // A component can throw something that is no error, and has no message.
        Value::Null => "Unknown error".to_owned(),
        message => text_of(message),
    };
    let mut props = UmamiProps::from_iter([
        ("source".to_owned(), "error_boundary".into()),
        (
            "message".to_owned(),
            sanitize_error_message(&message).into(),
        ),
    ]);
    let member = |name: &str| context?.get(name)?.as_str();
    if let Some(boundary) = member("boundary") {
        props.insert("boundary".to_owned(), boundary.into());
    }
    if let Some(panel) = member("panel") {
        let panel = js::first_units(panel, MAX_ANALYTICS_STRING_LENGTH);
        props.insert("panel".to_owned(), panel.into());
    }
    counts.track_event("app_error", props);
}

/// `TRACK_FEATURE_USED`. A name that is not in the list counts nothing.
pub fn track_feature_used(counts: &dyn UsageCounts, feature: &Value) {
    if let Some(feature) = feature.as_str().and_then(AnalyticsFeature::from_text) {
        counts.track_feature_used(feature);
    }
}
