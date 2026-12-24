//! What an agent is told after its session moved to another account.

/// The notice, with the account's name when it has one to show.
#[must_use]
pub fn account_move_notice(account_name: Option<&str>) -> String {
    let target = match account_name {
        Some(name) if !name.is_empty() => format!("the agent account {name}"),
        _ => "another agent account".to_owned(),
    };
    format!(
        "Kangentic moved this session to {target}. \
         Artifacts, connectors and anything else made under the previous account cannot be reached from this session. \
         If the work needs the previous account, call kangentic_switch_account to move back."
    )
}

/// How the notice reaches the agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountMoveDelivery {
    pub prompt: Option<String>,
    /// The notice on its own, for an agent whose session start hook takes text.
    pub session_start_context: Option<String>,
}

/// Puts the notice in the session's start context, or before the prompt. A start with neither carries none.
#[must_use]
pub fn account_move_delivery(
    delivers_session_start_context: bool,
    account_name: Option<&str>,
    prompt: Option<&str>,
) -> AccountMoveDelivery {
    if delivers_session_start_context {
        return AccountMoveDelivery {
            prompt: prompt.map(str::to_owned),
            session_start_context: Some(account_move_notice(account_name)),
        };
    }
    AccountMoveDelivery {
        // The prompt never names the account.
        prompt: prompt.map(|prompt| {
            if prompt.is_empty() {
                String::new()
            } else {
                format!("{} {prompt}", account_move_notice(None))
            }
        }),
        session_start_context: None,
    }
}
