//! Which of an agent's first screens it stopped on.

use kangentic_shared_domain::terminal::readable_terminal_text;
use kangentic_shared_types::AgentStartupScreen;

use super::FINAL_OUTPUT_TAIL_CHARACTERS;
use crate::js;

/// A screen, and the words on it in their order. The first is its title.
#[derive(Debug, Clone, Copy)]
pub struct StartupScreenWords<'a> {
    pub screen: AgentStartupScreen,
    pub words: &'a [&'a str],
}

/// The text without its spaces, because an agent draws them by moving the cursor.
fn squeezed(text: &str) -> String {
    let kept: String = text
        .chars()
        .filter(|character| !js::is_space(*character))
        .collect();
    kept.to_lowercase()
}

/// Where the last title starts that has all the other words after it, in order.
fn title_index(text: &str, words: &[String]) -> Option<usize> {
    let (title, rest) = words.split_first()?;
    let title_index = text.rfind(title.as_str())?;
    let mut after = &text[title_index + title.len()..];
    for word in rest {
        after = &after[after.find(word.as_str())? + word.len()..];
    }
    Some(title_index)
}

fn squeezed_words(words: &[&str]) -> Vec<String> {
    words.iter().map(|word| squeezed(word)).collect()
}

/// The newest of these screens in the last output.
#[must_use]
pub fn named_startup_screen(
    final_output: &str,
    screens: &[StartupScreenWords<'_>],
) -> Option<AgentStartupScreen> {
    let tail = js::last_units(final_output, FINAL_OUTPUT_TAIL_CHARACTERS);
    let text = squeezed(&readable_terminal_text(&tail));
    let mut newest: Option<(AgentStartupScreen, usize)> = None;
    for StartupScreenWords { screen, words } in screens {
        let Some(index) = title_index(&text, &squeezed_words(words)) else {
            continue;
        };
        // Of two screens with one title the first in the list stays.
        if newest.is_none_or(|(_, newest_index)| index > newest_index) {
            newest = Some((*screen, index));
        }
    }
    newest.map(|(screen, _)| screen)
}

/// Whether the screen shows these words in order and nothing after the last of them.
#[must_use]
pub fn screen_ends_with_prompt(screen: &str, words: &[&str]) -> bool {
    let text = squeezed(&readable_terminal_text(screen));
    let words = squeezed_words(words);
    title_index(&text, &words).is_some()
        && words
            .last()
            .is_some_and(|last| text.ends_with(last.as_str()))
}
