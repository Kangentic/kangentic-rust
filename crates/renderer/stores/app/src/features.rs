//! Which pages are used.

/// Counts the pages that are opened.
pub trait FeatureWindow {
    /// `analytics.trackFeatureUsed`
    fn track_feature_used(&self, feature: &'static str);
}
