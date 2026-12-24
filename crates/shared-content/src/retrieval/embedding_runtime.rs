//! `src/shared/retrieval/embedding-runtime.ts`: the computers the embedding model does not run on.

use kangentic_i18n::{Locale, msg};

/// `embedding-runtime-gaps.json`: platform and processor, as Node names them.
pub const EMBEDDING_RUNTIME_GAP_TARGETS: [&str; 1] = ["darwin-x64"];

#[must_use]
pub fn is_embedding_runtime_supported(platform: &str, arch: &str) -> bool {
    !EMBEDDING_RUNTIME_GAP_TARGETS.contains(&format!("{platform}-{arch}").as_str())
}

/// What to call a kind of computer the model does not run on.
#[must_use]
pub fn embedding_runtime_gap_name(platform: &str, arch: &str, locale: Locale) -> String {
    match (platform, arch) {
        ("darwin", "x64") => msg!("Intel Macs").in_language(locale),
        _ => format!("{platform} {arch}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::load;

    #[test]
    fn has_the_same_gaps() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "embedding-runtime-gaps") {
            case.assert_returns(&EMBEDDING_RUNTIME_GAP_TARGETS);
        }
    }

    #[test]
    fn names_a_gap() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "embedding-runtime") {
            let (platform, arch): (String, String) = (case.argument(0), case.argument(1));
            case.assert_returns(&(
                is_embedding_runtime_supported(&platform, &arch),
                embedding_runtime_gap_name(&platform, &arch, Locale::En),
            ));
        }
    }
}
