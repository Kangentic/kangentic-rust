//! The comments of an issue, written under its text.

use jiff::Timestamp;
use jiff::tz::TimeZone;
use kangentic_i18n::{DateForm, Locale, format_date};

use super::html_to_markdown::convert_html_to_markdown;
use crate::js::trim;
use crate::js_date::parse_date;

/// One comment, as a service sends it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportedComment {
    /// Who wrote it.
    pub author: Option<String>,
    /// When, as the service writes it.
    pub created_at: String,
    /// Its text.
    pub html: String,
}

/// `formatCommentsSection`, with the dates on the clock of `zone`. The app passes the computer's own.
#[must_use]
pub fn format_comments_section(comments: &[ImportedComment], zone: &TimeZone) -> String {
    let mut lines = vec!["## Comments".to_owned(), String::new()];
    for comment in comments {
        let author = comment
            .author
            .as_deref()
            .map(trim)
            .filter(|author| !author.is_empty())
            .unwrap_or("Unknown");
        let date = comment_date(&comment.created_at, zone);
        lines.push(if date.is_empty() {
            format!("### {author}")
        } else {
            format!("### {author} - {date}")
        });
        lines.push(String::new());
        lines.push(convert_html_to_markdown(&comment.html));
        lines.push(String::new());
    }
    trim(&lines.join("\n")).to_owned()
}

fn comment_date(written: &str, zone: &TimeZone) -> String {
    parse_date(written, zone)
        .and_then(|moment| Timestamp::from_millisecond(moment).ok())
        .map_or_else(
            || trim(written).to_owned(),
            |moment| {
                let moment = zone.to_datetime(moment);
                format_date(Locale::En, DateForm::YearMonthDayTwoDigitTime, moment)
            },
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_the_section_as_the_original_does() {
        for (recording, zone) in [
            ("comments-section", "UTC"),
            ("comments-section-new-york", "America/New_York"),
        ] {
            let zone = TimeZone::get(zone).unwrap();
            for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), recording) {
                let comments: Vec<ImportedComment> = case.argument(0);
                case.assert_returns(&format_comments_section(&comments, &zone));
            }
        }
    }
}
