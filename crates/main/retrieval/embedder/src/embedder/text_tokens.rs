//! Text to token ids, the way transformers.js 4.3 calls a tokenizer for `feature-extraction`:
//! `tokenizer(texts, { padding: true, truncation: true })`.

use std::borrow::Cow;
use std::path::Path;

use serde_json::Value;
use thiserror::Error;
use tokenizers::{NormalizerWrapper, Tokenizer};

#[derive(Debug, Error)]
pub enum TokensError {
    #[error("the tokenizer could not be read: {0}")]
    Unreadable(String),
    #[error("the text could not be tokenized: {0}")]
    Encode(String),
}

/// The ids of several texts as one rectangle, row after row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TokenBatch {
    pub rows: usize,
    pub width: usize,
    pub ids: Vec<i64>,
    /// 1 for a token, 0 for the fill after a shorter text.
    pub attention: Vec<i64>,
}

pub struct TextTokens {
    tokenizer: Tokenizer,
    pad_id: i64,
    /// `None` when the model names no limit.
    limit: Option<usize>,
    /// What the original's `BertNormalizer` does in another way than the library's, and so is done here.
    puts_spaces_around_chinese: bool,
    lowercases: bool,
}

/// The original looks at one UTF-16 unit at a time, so it never sees the rarer characters, which take two.
const fn is_chinese_unit(character: char) -> bool {
    matches!(character, '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}' | '\u{f900}'..='\u{faff}')
}

/// A capital sigma that ends a word becomes `ς` in the original, which lowercases the text as a whole. The library
/// goes letter by letter. Nothing else is made small here: the names of special tokens still have to match.
fn with_small_sigmas(text: &str) -> String {
    let lowered = text.to_lowercase();
    let mut sigmas = lowered
        .chars()
        .filter(|character| matches!(character, 'σ' | 'ς'));
    let mut next = |character| sigmas.next().unwrap_or(character);
    text.chars()
        .map(|character| match character {
            'Σ' => next(character),
            'σ' | 'ς' => {
                next(character);
                character
            }
            _ => character,
        })
        .collect()
}

impl TextTokens {
    /// Read `tokenizer.json` and `tokenizer_config.json` in `model_dir`.
    pub fn open(model_dir: &Path) -> Result<Self, TokensError> {
        let unreadable = |error: &dyn std::fmt::Display| TokensError::Unreadable(error.to_string());
        let config = std::fs::read_to_string(model_dir.join("tokenizer_config.json"))
            .map_err(|error| unreadable(&error))
            .and_then(|text| {
                serde_json::from_str::<Value>(&text).map_err(|error| unreadable(&error))
            })?;
        let mut tokenizer = Tokenizer::from_file(model_dir.join("tokenizer.json"))
            .map_err(|error| unreadable(&error))?;
        // The original reads neither from the file, and does both itself.
        tokenizer.with_padding(None);
        tokenizer
            .with_truncation(None)
            .map_err(|error| unreadable(&error))?;
        let (mut puts_spaces_around_chinese, mut lowercases) = (false, false);
        if let Some(NormalizerWrapper::BertNormalizer(normalizer)) = tokenizer.get_normalizer() {
            let mut normalizer = *normalizer;
            puts_spaces_around_chinese = std::mem::take(&mut normalizer.handle_chinese_chars);
            lowercases = normalizer.lowercase;
            tokenizer
                .with_normalizer(Some(normalizer))
                .map_err(|error| unreadable(&error))?;
        }
        let pad_token = match &config["pad_token"] {
            Value::Object(token) => token.get("content").and_then(Value::as_str),
            token => token.as_str(),
        };
        let pad_id = pad_token
            .and_then(|token| tokenizer.token_to_id(token))
            .ok_or_else(|| TokensError::Unreadable("it names no padding token".to_owned()))?;
        let limit = config["model_max_length"]
            .as_u64()
            .and_then(|limit| usize::try_from(limit).ok());
        Ok(Self {
            tokenizer,
            pad_id: i64::from(pad_id),
            limit,
            puts_spaces_around_chinese,
            lowercases,
        })
    }

    fn prepared<'text>(&self, text: &'text str) -> Cow<'text, str> {
        let mut prepared = Cow::Borrowed(text);
        if self.lowercases && prepared.contains('Σ') {
            prepared = Cow::Owned(with_small_sigmas(&prepared));
        }
        if self.puts_spaces_around_chinese && prepared.contains(is_chinese_unit) {
            let mut spaced = String::with_capacity(prepared.len() * 2);
            for character in prepared.chars() {
                if is_chinese_unit(character) {
                    spaced.extend([' ', character, ' ']);
                } else {
                    spaced.push(character);
                }
            }
            prepared = Cow::Owned(spaced);
        }
        prepared
    }

    /// Each text's ids with the model's own start and end, cut at the model's limit and filled up to
    /// the longest.
    ///
    /// The original cuts the finished list, so a text past the limit loses its end token. The tokenizer's own
    /// way of cutting would keep it, and give another vector.
    pub fn batch(&self, texts: &[String]) -> Result<TokenBatch, TokensError> {
        let encodings = texts
            .iter()
            .map(|text| self.tokenizer.encode_fast(self.prepared(text), true))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| TokensError::Encode(error.to_string()))?;
        let longest = encodings
            .iter()
            .map(|encoding| encoding.get_ids().len())
            .max()
            .unwrap_or(0);
        let width = self.limit.map_or(longest, |limit| longest.min(limit));
        let mut batch = TokenBatch {
            rows: encodings.len(),
            width,
            ids: Vec::with_capacity(encodings.len() * width),
            attention: Vec::with_capacity(encodings.len() * width),
        };
        for encoding in &encodings {
            let kept = encoding.get_ids().len().min(width);
            batch
                .ids
                .extend(encoding.get_ids()[..kept].iter().map(|id| i64::from(*id)));
            batch
                .ids
                .extend(std::iter::repeat_n(self.pad_id, width - kept));
            batch.attention.extend(std::iter::repeat_n(1, kept));
            batch.attention.extend(std::iter::repeat_n(0, width - kept));
        }
        Ok(batch)
    }
}
