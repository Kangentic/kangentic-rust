//! Issue links, the relay and dictation.

use kangentic_shared_domain::dictation::*;
use kangentic_shared_domain::issue_links::*;
use kangentic_shared_domain::js;
use kangentic_shared_domain::mobile_bridge::*;
use kangentic_shared_types::{
    AppConfigMobileBridge, AppConfigMobileBridgeRelayMode, DictationConfig, DictationEngineTier, OrUnknown,
    StringEnum,
};
use serde_json::{Value, json};
use url::Url;

use crate::{assert_constant, each_case, text};

/// Stands in for `parseArtifactUrl`.
fn parse_artifact_url(link: &str) -> Option<Url> {
    let link = js::trim(link);
    if link.contains(|character| js::is_space(character) || character.is_control()) {
        return None;
    }
    Url::parse(link)
        .ok()
        .filter(|url| matches!(url.scheme(), "http" | "https"))
}

#[test]
fn reads_issue_links() {
    each_case("parse-issue-reference", |case| {
        let link: String = case.argument(0);
        let servers = IssueLinkServers {
            gitlab: case.argument(1),
        };
        case.assert_returns(&(
            parse_issue_reference(&link, &servers, parse_artifact_url),
            parse_issue_or_pull_request_link(&link, &servers, parse_artifact_url),
            parse_issue_link(&link, &servers, parse_artifact_url),
            is_pull_request_link(&link, &servers, parse_artifact_url),
        ));
    });
    let refusals = [IssueReferenceRefusal::Empty, IssueReferenceRefusal::NotAnIssue];
    assert_constant(
        "issue-reference-refusals",
        &refusals.map(|refusal| (refusal, refusal.message())),
    );
}

#[test]
fn tells_the_same_issue() {
    each_case("is-same-pull-request", |case| {
        case.assert_returns(&is_same_pull_request(
            &case.argument::<String>(0),
            text(case, 1).as_deref(),
            &IssueLinkServers::default(),
            parse_artifact_url,
        ));
    });
    each_case("issue-link-key", |case| {
        case.assert_returns(&issue_link_key(&case.argument::<String>(0)));
    });
    each_case("issues-from-remotes", |case| {
        let [first, second, number] = [0, 1, 2].map(|index| case.argument::<String>(index));
        let remote = GithubRemote {
            host: "github.com",
            owner: &first,
            repo: &second,
        };
        let github = github_issue_from_remote(remote, &number);
        let azure = azure_work_item_from_remote(&first, &second, &number);
        case.assert_returns(&(
            &github,
            &azure,
            to_task_issue_link(github.clone(), Some("A title".to_owned())),
            to_task_issue_link(azure.clone(), None),
        ));
    });
}

/// Stands in for `isSecureRelayAddress`. A recording holds it to the original's answers.
fn is_secure(address: &str) -> bool {
    let host = address
        .strip_prefix("ws://")
        .and_then(|rest| rest.split(['/', '?', '#']).next())
        .map(|authority| {
            authority
                .rsplit_once(':')
                .filter(|(_, port)| js::is_digits(port))
                .map_or(authority, |(host, _)| host)
        });
    address.starts_with("wss://") || matches!(host, Some("localhost" | "127.0.0.1" | "[::1]"))
}

const RULES: RelayAddressRules = RelayAddressRules {
    max_length: 512,
    is_secure,
};

#[test]
fn checks_a_relays_address() {
    assert_constant(
        "relay-constants",
        &(KANGENTIC_HOSTED_RELAY_URL, LOCAL_DEV_RELAY_URL, RULES.max_length),
    );
    each_case("validate-relay-url", |case| {
        let raw: String = case.argument(0);
        let validation = match validate_relay_url(&raw, RULES) {
            Ok(normalized) => Value::String(normalized),
            Err(reason) => json!({ "reason": reason.english() }),
        };
        case.assert_returns(&(validation, is_secure(&raw)));
    });
    each_case("relay-health-url", |case| {
        let url = relay_health_url(&case.argument::<String>(0));
        case.assert_result(&url.ok_or("Invalid URL"));
    });
}

#[test]
fn chooses_a_relay() {
    each_case("resolve-relay", |case| {
        let bridge: Option<AppConfigMobileBridge> = case.argument(0);
        let bridge = bridge.as_ref();
        case.assert_returns(&(
            infer_relay_mode(bridge),
            resolve_relay_mode(bridge, false),
            resolve_relay_url(bridge, false, RULES),
        ));
    });
}

/// From the original's code, because a recording is of a release build.
#[test]
fn only_a_development_build_has_the_local_relay() {
    let bridge = AppConfigMobileBridge {
        relay_mode: Some(OrUnknown::Known(AppConfigMobileBridgeRelayMode::Local)),
        ..Default::default()
    };
    let relay = |is_dev_build| resolve_relay_url(Some(&bridge), is_dev_build, RULES);
    assert_eq!(relay(true), LOCAL_DEV_RELAY_URL);
    assert_eq!(relay(false), KANGENTIC_HOSTED_RELAY_URL);
}

#[test]
fn lists_the_dictation_languages() {
    assert_constant(
        "dictation-languages",
        &(
            DICTATION_LANGUAGES.map(|language| (language.code, language.label.english())),
            MULTILINGUAL_LANGUAGE_CODES,
            PARAKEET_V3_LANGUAGE_CODES,
            COHERE_TRANSCRIBE_LANGUAGE_CODES,
        ),
    );
    each_case("language-label", |case| {
        case.assert_returns(&language_label(&case.argument::<String>(0)).english());
    });
    each_case("order-languages", |case| {
        let codes: Vec<String> = case.argument(0);
        let codes: Vec<&str> = codes.iter().map(String::as_str).collect();
        let ordered: Vec<&str> = order_languages(&codes).map(|language| language.code).collect();
        case.assert_returns(&ordered);
    });
}

#[test]
fn chooses_the_dictation_models() {
    use preset_models::*;
    let presets: Vec<_> = DictationPreset::ALL
        .iter()
        .map(|preset| (preset, preset.label().english()))
        .collect();
    let tiers = [
        DictationEngineTier::AccurateBase,
        DictationEngineTier::StreamingTiny,
        DictationEngineTier::Remote,
    ];
    assert_constant(
        "dictation-presets",
        &(
            presets,
            tiers.map(DictationPreset::default_for),
            NO_MODEL,
            [
                ZIPFORMER,
                NEMOTRON_ENGLISH,
                NEMOTRON_MULTILINGUAL,
                PARAKEET_V3,
                WHISPER_BASE_MULTI,
                WHISPER_SMALL_MULTI,
            ],
        ),
    );
    each_case("preset-models", |case| {
        case.assert_returns(&preset_slots(case.argument(0), &case.argument::<String>(1)));
    });
    each_case("dictation-slots", |case| {
        let config: DictationConfig = case.argument(0);
        let tier = case.argument(1);
        case.assert_returns(&(
            effective_mode(&config, tier),
            resolve_dictation_slots(&config, tier),
        ));
    });
    each_case("license-links", |case| {
        let links: Vec<Value> = license_links(&case.argument::<Vec<_>>(0))
            .iter()
            .map(|license| json!({ "label": license.name, "href": license.url }))
            .collect();
        case.assert_returns(&links);
    });
}
