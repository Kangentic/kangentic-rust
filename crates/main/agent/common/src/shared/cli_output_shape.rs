//! `cli-output-shape.ts`: what is wrong with a CLI's output, in words that hold none of it, for a report.

use serde::Serialize;
use serde::de::IgnoredAny;

use kangentic_shared_domain::js;
use kangentic_shared_types::text_enum;

text_enum! {
    /// Why a CLI's output is not the JSON it should be.
    pub enum CliOutputShape {
        Empty = "empty",
        AnsiEscape = "ansi_escape",
        LeadingText = "leading_text",
        TruncatedJson = "truncated_json",
        TrailingText = "trailing_text",
        Other = "other",
    }
}

text_enum! {
    /// [`CliOutputShape`], or JSON that holds no answer.
    pub enum CliAnswerShape {
        Empty = "empty",
        AnsiEscape = "ansi_escape",
        LeadingText = "leading_text",
        TruncatedJson = "truncated_json",
        TrailingText = "trailing_text",
        Other = "other",
        JsonWithoutAnswer = "json_without_answer",
    }
}

text_enum! {
    /// How long an output was, roughly.
    pub enum CliOutputLengthBucket {
        Zero = "0",
        Under100 = "<100",
        Under10K = "<10k",
        TenKOrMore = "10k+",
    }
}

/// An output no answer could be read from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct UnreadableCliOutput {
    pub shape: CliAnswerShape,
    pub length: CliOutputLengthBucket,
}

impl From<CliOutputShape> for CliAnswerShape {
    fn from(shape: CliOutputShape) -> Self {
        match shape {
            CliOutputShape::Empty => Self::Empty,
            CliOutputShape::AnsiEscape => Self::AnsiEscape,
            CliOutputShape::LeadingText => Self::LeadingText,
            CliOutputShape::TruncatedJson => Self::TruncatedJson,
            CliOutputShape::TrailingText => Self::TrailingText,
            CliOutputShape::Other => Self::Other,
        }
    }
}

/// Where the JSON list or object at the start of `text` ends, or `None` when it is cut off.
fn json_value_end(text: &str) -> Option<usize> {
    let mut depth = 0_i64;
    let mut in_string = false;
    let mut escaped = false;
    for (index, byte) in text.bytes().enumerate() {
        if in_string {
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                in_string = false;
            }
            continue;
        }
        match byte {
            b'"' => in_string = true,
            b'[' | b'{' => depth += 1,
            b']' | b'}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(index + 1);
                }
            }
            _ => {}
        }
    }
    None
}

/// `classifyCliOutputShape(output)`
#[must_use]
pub fn classify_cli_output_shape(output: &str) -> CliOutputShape {
    let text = js::trim(output);
    if text.is_empty() {
        return CliOutputShape::Empty;
    }
    if output.contains("\u{1b}[") {
        return CliOutputShape::AnsiEscape;
    }
    if !text.starts_with(['[', '{']) {
        return CliOutputShape::LeadingText;
    }
    match json_value_end(text) {
        None => CliOutputShape::TruncatedJson,
        Some(end) if end < text.len() => CliOutputShape::TrailingText,
        Some(_) => CliOutputShape::Other,
    }
}

/// `cliOutputLengthBucket(output)`
#[must_use]
pub fn cli_output_length_bucket(output: &str) -> CliOutputLengthBucket {
    match js::length(output) {
        0 => CliOutputLengthBucket::Zero,
        1..100 => CliOutputLengthBucket::Under100,
        100..10_000 => CliOutputLengthBucket::Under10K,
        _ => CliOutputLengthBucket::TenKOrMore,
    }
}

/// `describeUnreadableCliOutput(output)`
#[must_use]
pub fn describe_unreadable_cli_output(output: &str) -> UnreadableCliOutput {
    // Not a `Value`: that refuses deep nesting, half an emoji and a number too large, which `JSON.parse` takes.
    let is_json = serde_json::from_str::<IgnoredAny>(output).is_ok();
    UnreadableCliOutput {
        shape: if is_json {
            CliAnswerShape::JsonWithoutAnswer
        } else {
            classify_cli_output_shape(output).into()
        },
        length: cli_output_length_bucket(output),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::load;

    #[test]
    fn describes_an_output_as_the_original() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "cli-output-shape") {
            let output: String = case.argument(0);
            case.assert_returns(&(
                classify_cli_output_shape(&output),
                describe_unreadable_cli_output(&output),
            ));
        }
    }

    #[test]
    fn counts_a_long_output_as_the_original() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "cli-output-length-bucket") {
            let text: String = case.argument(0);
            case.assert_returns(&cli_output_length_bucket(&text.repeat(case.argument(1))));
        }
        for case in load(env!("CARGO_MANIFEST_DIR"), "cli-output-length-buckets") {
            case.assert_returns(&CliOutputLengthBucket::ALL);
        }
    }
}
