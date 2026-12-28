//! What a terminal printed and the phone was not sent yet.

use kangentic_shared_domain::js::{last_units, length};
use kangentic_shared_domain::terminal::{HyperlinkStripper, skip_truncated_string_sequence};

/// A piece of output, and how much the session had printed after it, in UTF-16 units.
pub(super) struct StampedChunk {
    pub(super) data: String,
    pub(super) end_offset: f64,
}

/// The screen the phone was given.
pub(super) struct Seed {
    /// How much the session had printed when it was taken.
    pub(super) barrier: u64,
    /// What was printed while it was taken.
    pub(super) raced: Vec<StampedChunk>,
}

#[derive(Default)]
pub(super) struct PendingOutput {
    text: String,
    /// The length of the text, in UTF-16 units.
    length: usize,
    /// Until output comes that the seed does not have.
    barrier: Option<f64>,
    links: HyperlinkStripper,
}

impl PendingOutput {
    #[expect(
        clippy::cast_precision_loss,
        reason = "no session prints 2^53 characters"
    )]
    pub(super) fn after(barrier: Option<u64>) -> Self {
        Self {
            barrier: barrier.map(|barrier| barrier as f64),
            ..Self::default()
        }
    }

    /// The part of the output that the seed does not have.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss,
        reason = "both ends are whole numbers, and the length of a piece of output lies between them"
    )]
    fn trim_to_seed<'a>(&mut self, data: &'a str, end_offset: f64) -> &'a str {
        let Some(barrier) = self.barrier else {
            return data;
        };
        if end_offset <= barrier {
            return "";
        }
        self.barrier = None;
        let start_offset = end_offset - length(data) as f64;
        let fresh = if start_offset < barrier {
            last_units(data, (end_offset - barrier) as usize)
        } else {
            data
        };
        // The cut can fall inside a title or a link, whose rest would show as text.
        &fresh[skip_truncated_string_sequence(fresh)..]
    }

    /// Output that came while the seed was taken. Its links stay, as in the original.
    pub(super) fn raced(&mut self, chunk: &StampedChunk) -> String {
        self.trim_to_seed(&chunk.data, chunk.end_offset).to_owned()
    }

    /// Output as it comes, with nothing in it that the phone cannot use.
    pub(super) fn live(&mut self, data: &str, end_offset: f64) -> String {
        let fresh = self.trim_to_seed(data, end_offset);
        self.links.strip(fresh)
    }

    pub(super) fn push(&mut self, data: &str) {
        self.text.push_str(data);
        self.length += length(data);
    }

    pub(super) const fn length(&self) -> usize {
        self.length
    }

    /// Everything, and nothing is left. `None` when there is nothing.
    pub(super) fn take(&mut self) -> Option<String> {
        self.length = 0;
        Some(std::mem::take(&mut self.text)).filter(|text| !text.is_empty())
    }
}
