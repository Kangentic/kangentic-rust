//! `subscription-fallback.ts`: a run with no window, once more on the stored login when Claude refused the key the app
//! inherited.

use std::fmt::Display;

use kangentic_agent_common::shared::child_env::Environment;

const API_KEY_NAME: &str = "ANTHROPIC_API_KEY";
const EXTERNAL_CREDENTIAL_NAMES: [&str; 2] = [API_KEY_NAME, "ANTHROPIC_AUTH_TOKEN"];
const BASE_URL_NAME: &str = "ANTHROPIC_BASE_URL";

/// The names that are set to something, and what each is in capitals.
fn set_names(environment: &Environment) -> impl Iterator<Item = (&String, String)> {
    let set = environment.iter().filter(|(_, value)| !value.is_empty());
    set.map(|(name, _)| (name, name.to_uppercase()))
}

fn inherits(environment: &Environment, wanted: &str) -> bool {
    set_names(environment).any(|(_, capitals)| capitals == wanted)
}

/// `inheritedCredentialNames(environment)`: the variables with a credential, as they are written.
#[must_use]
pub fn inherited_credential_names(environment: &Environment) -> Vec<String> {
    set_names(environment)
        .filter(|(_, capitals)| EXTERNAL_CREDENTIAL_NAMES.contains(&capitals.as_str()))
        .map(|(name, _)| name.clone())
        .collect()
}

/// `withoutExternalCredential(inheritedNames)`: the names a run must not have. A distro reads the usual ones whatever
/// the inherited ones are called.
#[must_use]
pub fn without_external_credential(inherited_names: &[String]) -> Vec<String> {
    let usual = EXTERNAL_CREDENTIAL_NAMES.map(str::to_owned);
    let others = inherited_names.iter().filter(|name| !usual.contains(name));
    let others: Vec<_> = others.cloned().collect();
    usual.into_iter().chain(others).collect()
}

/// `isExternalKeyRejection(error)`
#[must_use]
pub fn is_external_key_rejection(error: &impl Display) -> bool {
    let message = error.to_string().to_ascii_lowercase();
    message.contains("invalid api key")
}

/// `runWithSubscriptionFallback(run, mayRunAgain)`. `run` gets the names to leave out of the environment. An inherited
/// address keeps its key, because the stored login would go to that address.
///
/// # Errors
/// What the last run failed with.
pub async fn run_with_subscription_fallback<Answer, Failure: Display, Run>(
    environment: &Environment,
    run: impl Fn(Vec<String>) -> Run,
    may_run_again: impl Fn() -> bool,
) -> Result<Answer, Failure>
where
    Run: Future<Output = Result<Answer, Failure>>,
{
    let answer = run(Vec::new()).await;
    let Err(error) = &answer else { return answer };
    let runs_again = inherits(environment, API_KEY_NAME)
        && !inherits(environment, BASE_URL_NAME)
        && is_external_key_rejection(error)
        && may_run_again();
    if !runs_again {
        return answer;
    }
    let inherited_names = inherited_credential_names(environment);
    tracing::warn!(
        "[CLAUDE] a headless run refused {}; running it again on the stored login",
        inherited_names.join(", ")
    );
    run(without_external_credential(&inherited_names)).await
}
