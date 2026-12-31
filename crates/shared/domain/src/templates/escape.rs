use crate::js;
use crate::utils::POWERSHELL_CURLY_DOUBLE_QUOTES;
use kangentic_shared_types::text_enum;

/// The value without any character a shell gives a meaning.
#[must_use]
pub fn strip_shell_metacharacters(value: &str) -> String {
    let is_kept = |character: &char| {
        !"`$%\\!\"&|;<>(){}[]\r\n".contains(*character)
            && !POWERSHELL_CURLY_DOUBLE_QUOTES.contains(character)
    };
    value.chars().filter(is_kept).collect()
}

/// The value as it stands between the quotes of a JSON text.
#[must_use]
pub fn escape_for_json_string(value: &str) -> String {
    let quoted = js::stringify(&value.into());
    quoted[1..quoted.len() - 1].to_owned()
}

/// The value as one part of an address.
#[must_use]
pub fn escape_for_url(value: &str) -> String {
    js::encode_uri_component(value)
}

text_enum! {
    /// Where a template's values go.
    pub enum TemplateEscape {
        None = "none",
        Shell = "shell",
        Json = "json",
        Url = "url",
    }
}

#[must_use]
pub fn apply_template_escape(value: &str, escape: TemplateEscape) -> String {
    match escape {
        TemplateEscape::None => value.to_owned(),
        TemplateEscape::Shell => strip_shell_metacharacters(value),
        TemplateEscape::Json => escape_for_json_string(value),
        TemplateEscape::Url => escape_for_url(value),
    }
}
