//! Changing a part of a description.

use kangentic_shared_content::board::task_description_limit::{
    TASK_DESCRIPTION_MAX_LENGTH, task_description_overage,
};
use kangentic_shared_domain::js::length;
use serde_json::{Value, json};

use crate::error::{Result, decline};
use crate::js::{quoted_cut, to_text};

/// How much of a text that was not found is shown.
const MAX_ECHO_LENGTH: usize = 200;

/// `DescriptionEdit`
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DescriptionEdit {
    pub(crate) find: String,
    pub(crate) replace: String,
}

/// The edits of a call. `None` when it has none.
pub(super) fn edits_of(value: Option<&Value>) -> Option<Vec<DescriptionEdit>> {
    let edits = value?.as_array()?.iter().map(|edit| {
        let find = edit.get("find").and_then(Value::as_str);
        DescriptionEdit {
            find: find.unwrap_or_default().to_owned(),
            // `text.split(find).join(replace)`, which puts a comma where there is no replacement.
            replace: match edit.get("replace") {
                None => ",".to_owned(),
                replace => to_text(replace),
            },
        }
    });
    Some(edits.collect())
}

fn describe_find(find: &str) -> String {
    let units = length(find);
    if units <= MAX_ECHO_LENGTH {
        return json!(find).to_string();
    }
    let shown = quoted_cut(find, MAX_ECHO_LENGTH, "");
    format!("{shown} (truncated, {units} chars total)")
}

/// `computeUpdatedDescription`: each edit has to find its text exactly once.
pub(crate) fn updated_description(
    current: &str,
    edits: &[DescriptionEdit],
    append: Option<&str>,
) -> Result<String> {
    let mut text = current.to_owned();
    for (index, DescriptionEdit { find, replace }) in edits.iter().enumerate() {
        let found = if find.is_empty() {
            0
        } else {
            text.matches(find.as_str()).count()
        };
        match found {
            0 => {
                return decline(format!(
                    "descriptionEdits[{index}]: text to find was not present in the description: {}",
                    describe_find(find)
                ));
            }
            1 => text = text.replacen(find.as_str(), replace, 1),
            found => {
                return decline(format!(
                    "descriptionEdits[{index}]: text to find appears {found} times in the description; it must be unique: {}",
                    describe_find(find)
                ));
            }
        }
    }
    text.push_str(append.unwrap_or_default());
    if task_description_overage(&text, Some(current)) > 0 {
        return decline(format!(
            "Resulting description would be {} characters, over the {TASK_DESCRIPTION_MAX_LENGTH} character limit.",
            length(&text)
        ));
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::{edits_of, updated_description};

    #[test]
    fn a_part_of_a_description_is_changed() {
        for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "updated-description")
        {
            let (current, options): (String, Value) = (case.argument(0), case.argument(1));
            let edits = edits_of(options.get("edits")).unwrap_or_default();
            let answer = updated_description(&current, &edits, options["append"].as_str());
            case.assert_returns(&match answer {
                Ok(text) => json!({ "success": true, "text": text }),
                Err(error) => json!({ "success": false, "error": error.to_string() }),
            });
        }
    }
}
