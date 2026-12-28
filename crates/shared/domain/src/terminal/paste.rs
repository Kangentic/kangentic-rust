//! A file or an image pasted or dropped into a terminal, as the text the shell or the agent reads.

use kangentic_shared_types::PastedImageCapability;

use crate::utils::{
    escape_for_double_quoted_shell, is_bare_shell_token, is_cmd_shell, is_fish_shell,
    is_nushell_shell, is_unix_like_shell, quote_for_fish, quote_for_nushell,
};

/// A Windows path as the shell names it: `/mnt/c/x` in WSL, `/c/x` in Git Bash.
#[must_use]
pub fn convert_path_for_shell(file_path: &str, shell_name: &str, platform: &str) -> String {
    if platform != "win32" || !is_unix_like_shell(shell_name) || is_nushell_shell(shell_name) {
        return file_path.to_owned();
    }
    let Some((drive, rest)) = file_path.split_once(':').filter(|(drive, _)| {
        drive.len() == 1 && drive.starts_with(|letter: char| letter.is_ascii_alphabetic())
    }) else {
        return file_path.to_owned();
    };
    let prefix = if shell_name.to_lowercase().starts_with("wsl") {
        "/mnt/"
    } else {
        "/"
    };
    // The original's `.` stops at the end of a line, so a path with a line break keeps its later backslashes.
    let line_end = rest
        .find(['\n', '\r', '\u{2028}', '\u{2029}'])
        .unwrap_or(rest.len());
    let (line, later) = rest.split_at(line_end);
    format!(
        "{prefix}{}{}{later}",
        drive.to_ascii_lowercase(),
        line.replace('\\', "/")
    )
}

/// The path in the shell's own quotes, or as it is when it needs none. With no shell known, only a space
/// gets quotes.
#[must_use]
pub fn quote_for_shell(file_path: &str, shell_name: Option<&str>) -> String {
    if is_bare_shell_token(file_path) {
        return file_path.to_owned();
    }
    let Some(shell_name) = shell_name.filter(|name| !name.is_empty()) else {
        return if file_path.contains(' ') {
            format!("\"{file_path}\"")
        } else {
            file_path.to_owned()
        };
    };
    if is_nushell_shell(shell_name) {
        quote_for_nushell(file_path)
    } else if is_fish_shell(shell_name) {
        quote_for_fish(file_path)
    } else if is_unix_like_shell(shell_name) {
        format!("'{}'", file_path.replace('\'', r"'\''"))
    } else {
        format!(
            "\"{}\"",
            escape_for_double_quoted_shell(file_path, is_cmd_shell(shell_name))
        )
    }
}

/// The path put in the agent's sentence about an image, at `{path}` or at its end.
#[must_use]
pub fn format_image_reference(quoted_path: &str, template: Option<&str>) -> String {
    match template {
        None | Some("") => quoted_path.to_owned(),
        Some(template) if template.contains("{path}") => template.replace("{path}", quoted_path),
        Some(template) => format!("{template} {quoted_path}"),
    }
}

/// The extension in lower case, without its dot. A name that starts with its only dot has none.
fn file_extension(file_path: &str) -> String {
    let name = file_path.rsplit(['/', '\\']).next().unwrap_or_default();
    match name.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() => extension.to_lowercase(),
        _ => String::new(),
    }
}

fn is_native_image(file_path: &str, extensions: &[String]) -> bool {
    extensions.contains(&file_extension(file_path))
}

/// The text to paste for an image: its path alone when the agent attaches such a file itself, and else the
/// agent's sentence about it.
#[must_use]
pub fn resolve_image_paste_text(
    quoted_path: &str,
    file_path: &str,
    capability: Option<&PastedImageCapability>,
) -> String {
    let Some(capability) = capability else {
        return quoted_path.to_owned();
    };
    match &capability.pasted_image_native_extensions {
        Some(extensions) if is_native_image(file_path, extensions) => quoted_path.to_owned(),
        _ => format_image_reference(
            quoted_path,
            capability.pasted_image_reference_template.as_deref(),
        ),
    }
}

/// Whether to turn the image into a PNG first, because the agent attaches that and not this.
#[must_use]
pub fn needs_image_normalization(
    file_path: &str,
    capability: Option<&PastedImageCapability>,
) -> bool {
    capability
        .and_then(|capability| capability.pasted_image_native_extensions.as_ref())
        .is_some_and(|extensions| {
            extensions.iter().any(|extension| extension == "png")
                && !is_native_image(file_path, extensions)
        })
}

/// Several dropped files as one paste each, with a space between them.
#[must_use]
pub fn drop_paste_packets(items: &[String]) -> Vec<String> {
    let mut packets = items.to_vec();
    if let Some((_, earlier)) = packets.split_last_mut() {
        earlier.iter_mut().for_each(|packet| packet.push(' '));
    }
    packets
}
