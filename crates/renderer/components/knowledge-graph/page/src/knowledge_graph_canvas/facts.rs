//! The numbers on the hover cards, and the key of a set of nodes.

use kangentic_i18n::{Locale, format_decimals, t};
use kangentic_shared_domain::js;
use kangentic_shared_types::Number;

/// The same for the same nodes in any order: how many there are, and two sums over all of them.
#[must_use]
pub fn node_set_key(indices: impl IntoIterator<Item = usize>) -> String {
    let (mut count, mut sum, mut mixed) = (0_usize, 0_u32, 0_u32);
    for index in indices {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "the original counts in 32 bits too"
        )]
        let index = index as u32;
        count += 1;
        sum = sum.wrapping_add(index);
        mixed ^= index.wrapping_add(1).wrapping_mul(0x9e37_79b1);
    }
    format!("{count}:{sum}:{mixed}")
}

/// `3m`, `1h 12m`, `2d 4h`.
#[must_use]
pub fn format_duration(milliseconds: Number) -> String {
    let total_minutes = js::round(milliseconds.get() / 60_000.0);
    if total_minutes < 1.0 {
        return t!("under a minute");
    }
    if total_minutes < 60.0 {
        return t!("{minutes}m", minutes = total_minutes);
    }
    let hours = (total_minutes / 60.0).floor();
    let minutes = total_minutes % 60.0;
    if hours < 24.0 {
        return if minutes == 0.0 {
            t!("{hours}h", hours = hours)
        } else {
            t!("{hours}h {minutes}m", hours = hours, minutes = minutes)
        };
    }
    let days = (hours / 24.0).floor();
    let remaining_hours = hours % 24.0;
    if remaining_hours == 0.0 {
        t!("{days}d", days = days)
    } else {
        t!(
            "{days}d {remainingHours}h",
            days = days,
            remainingHours = remaining_hours
        )
    }
}

/// To the cent, however large it is. Someone may compare it with a bill.
#[must_use]
pub fn format_cost(usd: Number) -> String {
    let usd = usd.get();
    if usd > 0.0 && usd < 0.01 {
        return "<$0.01".to_owned();
    }
    format!("${}", format_decimals(Locale::En, usd, 2, 2))
}

/// The cost with the tokens behind it. `None` when neither was recorded.
#[must_use]
pub fn format_cost_with_tokens(usd: Option<Number>, tokens: Option<Number>) -> Option<String> {
    let Some(usd) = usd else {
        return tokens.map(|tokens| {
            t!(
                "{tokenText} tokens",
                tokenText = format_compact_count(tokens)
            )
        });
    };
    let cost = format_cost(usd);
    Some(match tokens.filter(|tokens| *tokens != 0.0) {
        None => cost,
        Some(tokens) => t!(
            "{cost} ({tokenText} tokens)",
            cost = cost,
            tokenText = format_compact_count(tokens)
        ),
    })
}

/// `950`, `1.5k`, `12k`, `70.3M`.
///
/// A bug of the original, kept: 999,500 to 999,999 read `1000k`.
#[must_use]
pub fn format_compact_count(value: Number) -> String {
    let count = value.get();
    if count < 1000.0 {
        value.to_string()
    } else if count < 1_000_000.0 {
        format!(
            "{}k",
            js::to_fixed(count / 1000.0, u8::from(count < 10_000.0))
        )
    } else {
        format!("{}M", js::to_fixed(count / 1_000_000.0, 1))
    }
}
