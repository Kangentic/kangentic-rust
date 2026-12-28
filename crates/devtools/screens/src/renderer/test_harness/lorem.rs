//! The made-up words of a test task. They mean nothing, so an agent that gets the task has nothing to do.

use kangentic_shared_domain::js;
use kangentic_shared_types::Number;

/// `Math.random()`
pub type Random<'random> = &'random dyn Fn() -> f64;

const LOREM_WORDS: [&str; 46] = [
    "lorem",
    "ipsum",
    "dolor",
    "sit",
    "amet",
    "consectetur",
    "adipiscing",
    "elit",
    "sed",
    "do",
    "eiusmod",
    "tempor",
    "incididunt",
    "ut",
    "labore",
    "et",
    "dolore",
    "magna",
    "aliqua",
    "enim",
    "ad",
    "minim",
    "veniam",
    "quis",
    "nostrud",
    "exercitation",
    "ullamco",
    "laboris",
    "nisi",
    "aliquip",
    "ex",
    "ea",
    "commodo",
    "consequat",
    "duis",
    "aute",
    "irure",
    "reprehenderit",
    "voluptate",
    "velit",
    "esse",
    "cillum",
    "fugiat",
    "nulla",
    "pariatur",
    "excepteur",
];

const LABEL_POOL: [&str; 12] = [
    "frontend", "backend", "bug", "feature", "docs", "test", "chore", "refactor", "urgent",
    "design", "infra", "ux",
];

/// Longer than a title bar at any window size, so the title of a test task is always cut.
const TITLE_LENGTH: usize = 260;

/// Without this an agent takes the words for a real task that got garbled, and searches the repository for its
/// meaning.
const TEST_TASK_DIRECTIVE: &str = "IMPORTANT: This is an automated UI test fixture, not a real task. Do nothing. Do not read files, run any tools, or make any changes, and do not ask questions. Respond with only \"Test task acknowledged, no action taken.\" and then stop.";

/// A whole number from `min` to `max`, both included.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a small whole number that is never negative"
)]
pub fn random_int(random: Random, min: u32, max: u32) -> u32 {
    min + (random() * f64::from(max - min + 1)).floor() as u32
}

fn word(random: Random) -> &'static str {
    let last = u32::try_from(LOREM_WORDS.len() - 1).unwrap_or_default();
    LOREM_WORDS[random_int(random, 0, last) as usize]
}

pub fn title(random: Random) -> String {
    let mut words = Vec::new();
    let mut length = 0;
    while length < TITLE_LENGTH {
        let word = word(random);
        words.push(word);
        length += word.len() + 1;
    }
    js::capitalize(&words.join(" "))
}

pub fn description(random: Random) -> String {
    let sentence = || {
        let count = random_int(random, 6, 14);
        let words: Vec<&str> = (0..count).map(|_| word(random)).collect();
        format!("{}.", js::capitalize(&words.join(" ")))
    };
    let count = random_int(random, 2, 4);
    let sentences: Vec<String> = (0..count).map(|_| sentence()).collect();
    format!("{}\n\n{TEST_TASK_DIRECTIVE}", sentences.join(" "))
}

/// `[...items].sort(() => Math.random() - 0.5)`.
///
/// Rust's own sort may panic when the answers contradict each other. This is what the V8 of Node 24 does with a
/// short list, which is where the recording ran: it takes the part that is in order already, and puts each of the rest
/// in its place by halves. A newer V8, such as the one in the window of the original, can shuffle in another way.
fn shuffled<Item: Copy>(items: &[Item], random: Random) -> Vec<Item> {
    let goes_before = || random() - 0.5 < 0.0;
    let mut items = items.to_vec();
    if items.len() < 2 {
        return items;
    }
    let is_descending = goes_before();
    let mut in_order = 2;
    while in_order < items.len() && goes_before() == is_descending {
        in_order += 1;
    }
    if is_descending {
        items[..in_order].reverse();
    }
    for index in in_order..items.len() {
        let (mut left, mut right) = (0, index);
        while left < right {
            let middle = left + (right - left) / 2;
            if goes_before() {
                right = middle;
            } else {
                left = middle + 1;
            }
        }
        items[left..=index].rotate_right(1);
    }
    items
}

pub fn labels(random: Random) -> Vec<String> {
    let shuffled = shuffled(&LABEL_POOL, random);
    let count = random_int(random, 1, 3) as usize;
    shuffled
        .into_iter()
        .take(count)
        .map(str::to_owned)
        .collect()
}

pub fn priority(random: Random) -> Number {
    random_int(random, 0, 4).into()
}
