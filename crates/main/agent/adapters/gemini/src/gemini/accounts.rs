//! `accounts.ts`: accounts of Gemini, each a folder with a login of its own.

use std::sync::Arc;

use indexmap::IndexMap;
use kangentic_agent_common::Platform;
use kangentic_agent_common::shared::child_env::variable;
use kangentic_agent_launch::accounts::{
    AccountIdentity, AccountSupportBase, CopyFile, DeriveJson, FolderAccountSupport, HardlinkHolds,
    SharedEntry, SharedHow,
};
use serde_json::Value;

use super::home::gemini_home_directory;
use crate::json::{Record, filled_text, object, parse_record};
use crate::text::filled;
use crate::{Machine, blocking};

const DATA_FOLDER: &str = ".gemini";
const TRUSTED_FOLDERS_VARIABLE: &str = "GEMINI_CLI_TRUSTED_FOLDERS_PATH";
/// The `selectedType` of a login with Google.
const GOOGLE_LOGIN: &str = "oauth-personal";

/// `parseGeminiSettings(text)`: Gemini takes comments in its settings.
#[must_use]
pub fn parse_gemini_settings(text: &str) -> Option<Record> {
    let mut stripped = String::with_capacity(text.len());
    let mut rest = text;
    let mut in_string = false;
    while let Some(character) = rest.chars().next() {
        let after = &rest[character.len_utf8()..];
        if in_string {
            stripped.push(character);
            rest = after;
            if character == '\\' {
                if let Some(escaped) = rest.chars().next() {
                    stripped.push(escaped);
                    rest = &rest[escaped.len_utf8()..];
                }
            } else if character == '"' {
                in_string = false;
            }
        } else if rest.starts_with("//") {
            rest = rest.find('\n').map_or("", |line_end| &rest[line_end..]);
        } else if let Some(comment) = rest.strip_prefix("/*") {
            rest = comment.find("*/").map_or("", |end| &comment[end + 2..]);
        } else {
            in_string = character == '"';
            stripped.push(character);
            rest = after;
        }
    }
    parse_record(&stripped)
}

fn selected_auth_type(settings: &Record) -> Option<&Value> {
    object(object(settings, "security")?, "auth")?.get("selectedType")
}

/// `deriveGeminiAccountSettings(source, current)`: the user's settings with the account's own way to sign in.
#[must_use]
pub fn derive_gemini_account_settings(source: &Record, current: &Record) -> Record {
    let mut next = source.clone();
    let mut security = object(source, "security").cloned().unwrap_or_default();
    let mut auth = object(&security, "auth").cloned().unwrap_or_default();
    auth.shift_remove("selectedType");
    if let Some(own) = selected_auth_type(current) {
        auth.insert("selectedType".to_owned(), own.clone());
    }
    if !auth.is_empty() {
        security.insert("auth".to_owned(), Value::Object(auth));
    } else if object(source, "security").is_some() {
        security.shift_remove("auth");
        if security.is_empty() {
            next.shift_remove("security");
            return next;
        }
    } else {
        return next;
    }
    next.insert("security".to_owned(), Value::Object(security));
    next
}

/// `SHARED_ENTRIES`: what every account has of the user's own `.gemini`.
fn shared_entries() -> Vec<SharedEntry> {
    let link = |conversation_bearing, only_on| SharedHow::LinkDir {
        conversation_bearing,
        only_on,
    };
    let copy = |required| {
        SharedHow::CopyFile(CopyFile {
            required,
            ..CopyFile::default()
        })
    };
    let settings = DeriveJson {
        parse: Some(Arc::new(parse_gemini_settings)),
        required: true,
        ..DeriveJson::new(|source, current, _| derive_gemini_account_settings(source, current))
    };
    let mut entries = vec![
        ("tmp", link(true, None)),
        ("history", link(true, None)),
        // Where the sandbox of macOS keeps a session's files.
        ("../.cache/.gemini", link(true, Some(vec![Platform::MacOs]))),
        ("projects.json", copy(true)),
        ("settings.json", SharedHow::DeriveJson(Box::new(settings))),
    ];
    let folders = [
        "commands",
        "skills",
        "agents",
        "policies",
        "acknowledgments",
        "extensions",
        "../.agents",
    ];
    entries.extend(folders.map(|name| (name, link(false, None))));
    let instructions = SharedHow::HardlinkFile {
        holds: HardlinkHolds::Other,
    };
    entries.push(("GEMINI.md", instructions));
    let files = [
        "keybindings.json",
        "mcp-server-enablement.json",
        "trusted_hooks.json",
        "extension_integrity.json",
        "policy_integrity.json",
    ];
    entries.extend(files.map(|name| (name, copy(false))));
    let entry = |(name, how): (&str, SharedHow)| SharedEntry {
        name: name.to_owned(),
        how,
    };
    entries.into_iter().map(entry).collect()
}

/// `identifyGeminiHome(dataFolder, isOwnHome)`: who is signed in, by the files Gemini keeps.
///
/// The user's own home may use a key instead, which Gemini takes from the environment, so it counts as signed in.
#[must_use]
pub fn identify_gemini_home(
    machine: &Machine,
    data_folder: &str,
    is_own_home: bool,
) -> AccountIdentity {
    let read = |name: &str, parse: fn(&str) -> Option<Record>| {
        let path = machine.platform.join(&[data_folder, name]);
        parse(&machine.disk.read_text(&path).ok()?)
    };
    let credentials = read("oauth_creds.json", parse_record).unwrap_or_default();
    let signed_in = filled_text(&credentials, "refresh_token").is_some();
    let accounts = read("google_accounts.json", parse_record).unwrap_or_default();
    let settings = read("settings.json", parse_gemini_settings).unwrap_or_default();
    let selected = selected_auth_type(&settings).and_then(Value::as_str);
    let uses_key = is_own_home && selected.is_some_and(|selected| selected != GOOGLE_LOGIN);
    let email = filled_text(&accounts, "active").filter(|_| signed_in && !uses_key);
    AccountIdentity {
        signed_in: signed_in || uses_key,
        email: email.map(str::to_owned),
        org_id: None,
        plan: None,
        has_subscription: None,
    }
}

/// `GEMINI_ACCOUNT_SUPPORT`. The adapter does not offer it yet, as in the original.
#[must_use]
pub fn gemini_account_support(machine: &Machine) -> FolderAccountSupport {
    let (for_home, for_environment, for_identity) =
        (machine.clone(), machine.clone(), machine.clone());
    let credential_variables = [
        "GEMINI_API_KEY",
        "GOOGLE_API_KEY",
        "GOOGLE_GENAI_USE_VERTEXAI",
        "GOOGLE_GENAI_USE_GCA",
        "GOOGLE_CLOUD_ACCESS_TOKEN",
        "GOOGLE_APPLICATION_CREDENTIALS",
        "GOOGLE_GEMINI_BASE_URL",
        "GEMINI_CLI_USE_COMPUTE_ADC",
    ];
    FolderAccountSupport {
        base: AccountSupportBase {
            overriding_credential_env_vars: credential_variables.map(str::to_owned).into(),
            ..AccountSupportBase::default()
        },
        account_env: Arc::new(move |account_folder, default_home| {
            let machine = &for_environment;
            let set = (machine.environment)();
            let mut environment =
                IndexMap::from([("GEMINI_CLI_HOME".to_owned(), account_folder.to_owned())]);
            if filled(variable(&set, TRUSTED_FOLDERS_VARIABLE, machine.platform)).is_none() {
                let trusted = machine
                    .platform
                    .join(&[default_home, "trustedFolders.json"]);
                environment.insert(TRUSTED_FOLDERS_VARIABLE.to_owned(), trusted);
            }
            environment.insert(
                "GEMINI_FORCE_ENCRYPTED_FILE_STORAGE".to_owned(),
                "false".to_owned(),
            );
            environment
        }),
        home_env_vars: vec!["GEMINI_CLI_HOME".to_owned()],
        default_home: Arc::new(move || gemini_home_directory(&for_home, None)),
        builtin_home: None,
        account_data_subfolder: Some(DATA_FOLDER.to_owned()),
        login_args: Vec::new(),
        login_email_args: None,
        read_home_identity: None,
        login_files: None,
        login_is_interactive: true,
        home_logins_kept_apart: false,
        shared_entries: shared_entries(),
        carry_conversation: None,
        conversations_stay_on_account: false,
        unproven: true,
        is_conversation_refusal: None,
        identify: Arc::new(move |_cli_path, home| {
            let machine = for_identity.clone();
            let home = filled(home).map(str::to_owned);
            Box::pin(async move {
                let identity = blocking(move || match home {
                    Some(home) => {
                        let data_folder = machine.platform.join(&[&home, DATA_FOLDER]);
                        identify_gemini_home(&machine, &data_folder, false)
                    }
                    None => {
                        identify_gemini_home(&machine, &gemini_home_directory(&machine, None), true)
                    }
                });
                Ok(identity.await)
            })
        }),
        read_idle_usage: None,
        check_plan: None,
    }
}
