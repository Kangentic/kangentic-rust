//! Files made into artifacts, with a report when the app itself failed at one.

use std::sync::Arc;

use crate::pictures::picture::PictureThreads;
use kangentic_agent_common::Platform;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::handled_report::{
    ChokepointDetails, ChokepointReporter, ErrorReports,
};

use super::file::{ConvertedFile, FileAtPath, convert_file_at, convert_file_with_pictures};
use crate::error::Result;

/// The app makes one and shares it, so that a failure is reported once.
pub struct FileConversions {
    pub platform: Platform,
    pictures: Arc<PictureThreads>,
    reporter: ChokepointReporter,
}

impl FileConversions {
    #[must_use]
    pub fn new(
        platform: Platform,
        pictures: Arc<PictureThreads>,
        reports: Arc<dyn ErrorReports>,
    ) -> Self {
        Self {
            platform,
            pictures,
            reporter: ChokepointReporter::new("artifact_file_conversion", reports),
        }
    }

    fn reported(&self, converted: ConvertedFile) -> ConvertedFile {
        if let Some(defect) = converted.defect {
            let mut tags = defect.tags();
            tags.insert("file_kind".to_owned(), "heic".to_owned());
            let details = ChokepointDetails {
                tags,
                ..ChokepointDetails::default()
            };
            let error = Caught::named("PictureThreadError", &defect.to_string());
            self.reporter.report(&error, details);
        }
        converted
    }

    /// `convertFileReporting(fileName, bytes)`
    ///
    /// # Errors
    /// Only when the app is ending.
    pub async fn convert(&self, file_name: &str, bytes: Vec<u8>) -> Result<ConvertedFile> {
        let converted =
            convert_file_with_pictures(self.platform, file_name, bytes, &self.pictures).await?;
        Ok(self.reported(converted))
    }

    /// `convertFileAtReporting(file)`
    ///
    /// # Errors
    /// When the file cannot be read.
    pub async fn convert_at(&self, file: &dyn FileAtPath) -> Result<ConvertedFile> {
        let converted = convert_file_at(self.platform, file, Some(&self.pictures)).await?;
        Ok(self.reported(converted))
    }
}
