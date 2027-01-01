//! Moves a task's session to another account: `account-commands.ts`.

use kangentic_accounts::moves::task_switch::{SwitchRefusal, TaskAccountSwitchResult};
use kangentic_shared_domain::js::{to_iso_string, trim};
use kangentic_shared_types::Number;

use crate::context::CommandContext;
use crate::error::{Result, decline};
use crate::js::filled;
use crate::params::Params;
use crate::response::CommandResponse;

fn runnable_line(runnable: &[String]) -> String {
    if runnable.is_empty() {
        " No other account is signed in; the user adds one in Settings > Accounts.".to_owned()
    } else {
        format!(" Accounts that can run: {}.", runnable.join(", "))
    }
}

/// A time in seconds as text, when it is one.
fn time_text(seconds: Number) -> Option<String> {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "JavaScript cuts a time off too"
    )]
    let milliseconds = (seconds.get() * 1000.0) as i64;
    let time = jiff::Timestamp::from_millisecond(milliseconds).ok()?;
    Some(to_iso_string(time))
}

fn refusal_message(
    reason: SwitchRefusal,
    runnable: &[String],
    current: Option<&String>,
    requested: &str,
) -> String {
    let current = filled(current).map_or_else(String::new, |current| {
        format!(" This session runs as {current}.")
    });
    let runnable = runnable_line(runnable);
    match reason {
        SwitchRefusal::Unavailable => {
            "Accounts are not available in this Kangentic process.".to_owned()
        }
        SwitchRefusal::NoSession => "This task has no running agent session to switch.".to_owned(),
        SwitchRefusal::NoAccounts => {
            "This agent has no accounts to switch between in Kangentic.".to_owned()
        }
        SwitchRefusal::StaysOnAccount => format!(
            "This agent's conversations stay on the account that started them, so the session cannot move.{current}"
        ),
        SwitchRefusal::UnknownAccount => {
            format!("No listed account is named \"{requested}\".{current}{runnable}")
        }
        SwitchRefusal::NotSignedIn => format!(
            "\"{requested}\" is listed but cannot run now (signed out, or replaced in its folder). Ask the user to choose Sign in on its row in Settings > Accounts.{runnable}"
        ),
        SwitchRefusal::NoSubscription => format!(
            "\"{requested}\" has no subscription the agent can use (its plan lapsed or the provider refuses it), so it cannot run now. The user brings it back with Try again on its row in Settings > Accounts once the plan is renewed.{runnable}"
        ),
        SwitchRefusal::Full { frees_at } => {
            let until = frees_at.and_then(time_text).map_or_else(
                || " until its full usage window resets".to_owned(),
                |time| format!(" until {time}"),
            );
            format!(
                "\"{requested}\" has no usage left{until}, so this session would hit its limit again at once.{runnable}"
            )
        }
        SwitchRefusal::AlreadyOnAccount => {
            format!("This session already runs as \"{requested}\". Nothing to switch.")
        }
    }
}

/// `switch_account`
pub(crate) async fn switch_account(
    params: Params<'_>,
    context: &CommandContext,
) -> Result<CommandResponse> {
    let requested = params.text("account").map_or("", trim);
    if requested.is_empty() {
        return decline(
            "Name the account to switch to: its email as Settings > Accounts lists it.",
        );
    }
    let Some(task_id) = context.caller.task_id.as_ref().filter(|id| !id.is_empty()) else {
        return decline(
            "Only a task's own agent can switch its account. This call came from outside a task session.",
        );
    };
    match context.app.accounts.switch_task(task_id, requested).await? {
        TaskAccountSwitchResult::Switched { account_name, .. } => {
            Ok(CommandResponse::message(format!(
                "Switching to {account_name}. End your turn now: when it ends, Kangentic restarts this session on that account and resumes this conversation with a message that names the account."
            )))
        }
        TaskAccountSwitchResult::Refused {
            reason,
            runnable,
            current,
        } => decline(refusal_message(
            reason,
            &runnable,
            current.as_ref(),
            requested,
        )),
    }
}
