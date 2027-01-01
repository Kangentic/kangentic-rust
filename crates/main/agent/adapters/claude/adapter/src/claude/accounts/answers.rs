//! What Claude says about an account: who is signed in, how much of the plan is used, and whether the plan is taken.

use jiff::tz::TimeZone;
use kangentic_agent_launch::accounts::{
    AccountIdentity, EmptyUsageReadError, EmptyUsageReadReason, HomeIdentity, IdleUsageReading,
    PlanCheck, UnreadableUsageError, UsageReadError, unreadable_usage_keys_of, usage_cache_age_of,
};
use kangentic_shared_domain::js;
use kangentic_shared_types::Number;
use serde_json::Value;

use crate::claude::status_parser::RATE_LIMIT_WINDOWS;
use crate::json::{self, Record};

/// How old the usage Claude keeps may be, and still answer a read.
pub const IDLE_USAGE_MAX_AGE_MS: f64 = 10.0 * 60.0 * 1000.0;

/// `{ kind: key }`: the kinds of a limit that mean a whole window is used up. Only this one was seen.
const SPENT_LIMIT_WINDOW: (&str, &str) = ("weekly_all", "seven_day");

/// The failures of a turn that refuse the account itself. None of them ends by waiting.
const PLAN_REFUSAL_HOOK_ERRORS: [&str; 3] =
    ["oauth_org_not_allowed", "account_on_hold", "billing_error"];

/// The same in the answer of a check turn. Another refusal, such as of one model, says nothing about the account.
const PLAN_REFUSAL_API_CODES: [&str; 2] = [
    "oauth_not_allowed_for_organization",
    "oauth_org_not_allowed",
];

const REFUSAL_TEXT_MAX_LENGTH: usize = 300;

/// `max_20x` as a user reads it: `Max 20x`.
fn plan_words(plan: &str) -> Option<String> {
    let words: Vec<&str> = plan
        .split(['_', '-'])
        .filter(|word| !word.is_empty())
        .collect();
    Some(js::capitalize(js::trim(&words.join(" ")))).filter(|words| !words.is_empty())
}

/// Reads what `claude auth status` prints. `None` for an output that does not say whether somebody is signed in, which
/// is not the same as nobody.
#[must_use]
pub fn parse_claude_auth_status(output: &str) -> Option<AccountIdentity> {
    let answer = json::parse_record(output)?;
    let signed_in = answer.get("loggedIn")?.as_bool()?;
    let owned = |key| json::filled_text(&answer, key).map(str::to_owned);
    let plan = json::filled_text(&answer, "planTier")
        .or_else(|| json::filled_text(&answer, "subscriptionType"));
    let plan = plan.and_then(plan_words);
    let uses_subscription = answer
        .get("authMethod")
        .is_none_or(|method| method == "claude.ai");
    Some(AccountIdentity {
        signed_in,
        email: owned("email"),
        org_id: Some(owned("orgId")),
        has_subscription: (signed_in && uses_subscription).then_some(plan.is_some()),
        plan,
    })
}

fn oauth_account(state: &Value) -> Option<&Record> {
    json::object(state.as_object()?, "oauthAccount")
}

/// The login a `.claude.json` names. `None` is no answer, never a change of login.
#[must_use]
pub fn claude_state_login(state: &Value) -> Option<HomeIdentity> {
    let account = oauth_account(state)?;
    let email = js::trim(json::text(account, "emailAddress")?);
    (!email.is_empty()).then(|| HomeIdentity {
        email: email.to_owned(),
        org_id: json::filled_text(account, "organizationUuid").map(str::to_owned),
    })
}

/// The plan's own name in a `.claude.json`. `claude auth status` has only its tier.
#[must_use]
pub fn claude_plan_display_name(state: &Value) -> Option<String> {
    let name = js::trim(json::text(oauth_account(state)?, "planDisplayName")?);
    (!name.is_empty()).then(|| name.to_owned())
}

/// Whether Claude itself says that a window is used up. The percentage may still say 99 then, and Claude would refuse
/// the account. A limit with a scope is of one model, and other models go on.
fn is_spent(utilization: &Record, window: &str) -> bool {
    let limits = json::list(utilization, "limits").into_iter().flatten();
    let mut limits = limits.filter_map(Value::as_object);
    limits.any(|limit| {
        json::is_true(limit, "is_active")
            && limit.get("scope").is_none_or(Value::is_null)
            && limit
                .get("percent")
                .and_then(Value::as_f64)
                .is_some_and(|percent| percent >= 100.0)
            && json::text(limit, "kind") == Some(SPENT_LIMIT_WINDOW.0)
            && window == SPENT_LIMIT_WINDOW.1
    })
}

/// The windows in the usage Claude keeps in a `.claude.json`.
///
/// # Errors
/// [`UsageReadError::Empty`] says why there are none, such as an old answer or a plan without windows. Fields that no
/// version had so far are [`UsageReadError::Unreadable`].
pub fn read_claude_cached_usage(
    state: &Value,
    now_ms: i64,
    max_age_ms: f64,
    zone: &TimeZone,
) -> Result<IdleUsageReading, UsageReadError> {
    let empty = |reason| Err(EmptyUsageReadError::new(reason).into());
    let unreadable = |record: &Record| {
        let keys = unreadable_usage_keys_of(record);
        Err(UnreadableUsageError { keys }.into())
    };
    let Some(state) = state.as_object() else {
        return empty(EmptyUsageReadReason::StateNotRecord);
    };
    let cache = json::object(state, "cachedUsageUtilization");
    let fetched_at = |cache: &Record| cache.get("fetchedAtMs").and_then(Value::as_f64);
    let Some((cache, fetched_at_ms)) = cache.and_then(|cache| Some((cache, fetched_at(cache)?)))
    else {
        return empty(EmptyUsageReadReason::NoCache);
    };
    #[expect(
        clippy::cast_precision_loss,
        reason = "a time of today is far below 2^53"
    )]
    let age_ms = now_ms as f64 - fetched_at_ms;
    if age_ms > max_age_ms {
        return Err(EmptyUsageReadError {
            cache_age: Some(usage_cache_age_of(age_ms)),
            ..EmptyUsageReadError::new(EmptyUsageReadReason::CacheStale)
        }
        .into());
    }
    let utilization = match cache.get("utilization") {
        Some(Value::Null) => return empty(EmptyUsageReadReason::NoWindows),
        Some(Value::Object(utilization)) => utilization,
        _ => return unreadable(cache),
    };
    if !RATE_LIMIT_WINDOWS
        .iter()
        .any(|window| utilization.contains_key(window.key))
    {
        return unreadable(utilization);
    }
    let mut windows = Vec::new();
    // Null is a window the plan does not have. One that is not there says nothing.
    let mut absent = Vec::new();
    for shape in &RATE_LIMIT_WINDOWS {
        let window = match utilization.get(shape.key) {
            Some(Value::Null) => {
                absent.push(shape.id.to_owned());
                continue;
            }
            Some(Value::Object(window)) => window,
            _ => continue,
        };
        let Some(used) = window.get("utilization").and_then(Value::as_f64) else {
            continue;
        };
        let used = if is_spent(utilization, shape.key) {
            100.0
        } else {
            used.clamp(0.0, 100.0)
        };
        let resets_at_ms =
            json::text(window, "resets_at").and_then(|time| js::parse_date(time, zone));
        #[expect(
            clippy::cast_precision_loss,
            reason = "a date in seconds is far below 2^53"
        )]
        let resets_at = resets_at_ms.map_or(0.0, |time| time.div_euclid(1000) as f64);
        windows.push(shape.used(Number::new(used), Number::new(resets_at)));
    }
    if windows.is_empty() {
        return empty(EmptyUsageReadReason::NoWindows);
    }
    Ok(IdleUsageReading {
        windows,
        absent_window_ids: Some(absent),
        fetched_at_ms: Some(Number::new(fetched_at_ms)),
    })
}

/// Whether the failure of a turn refuses the account itself.
#[must_use]
pub fn is_claude_plan_refusal(detail: &str) -> bool {
    PLAN_REFUSAL_HOOK_ERRORS.contains(&js::trim(detail))
}

/// Claude's message without the advice and the link after it.
fn refusal_first_sentence(result: Option<&Value>) -> Option<String> {
    let first = js::trim(result?.as_str()?.split(" \u{b7} ").next()?);
    if first.is_empty() {
        return None;
    }
    let mut sentence = first.to_owned();
    if !first.ends_with(['.', '!', '?']) {
        sentence.push('.');
    }
    if js::length(&sentence) > REFUSAL_TEXT_MAX_LENGTH {
        let kept = js::first_units(&sentence, REFUSAL_TEXT_MAX_LENGTH - 3);
        // The original keeps the half of an emoji at the cut.
        let is_whole = js::length(kept) == REFUSAL_TEXT_MAX_LENGTH - 3;
        sentence = format!("{kept}{}...", if is_whole { "" } else { "\u{fffd}" });
    }
    Some(sentence)
}

/// Reads the answer of a check turn. `None` when it does not say whether Claude takes the account.
#[must_use]
pub fn parse_claude_plan_check(output: &str) -> Option<PlanCheck> {
    let answer = json::parse_record(js::trim(output))?;
    if json::text(&answer, "type") != Some("result") {
        return None;
    }
    if !answer.get("is_error")?.as_bool()? {
        return Some(PlanCheck::Answered);
    }
    let code = json::text(&answer, "api_error_code")?;
    PLAN_REFUSAL_API_CODES
        .contains(&code)
        .then(|| PlanCheck::Refused {
            text: refusal_first_sentence(answer.get("result")),
        })
}
