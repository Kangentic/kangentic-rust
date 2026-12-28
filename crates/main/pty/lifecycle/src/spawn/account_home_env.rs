//! `account-home-env.ts`: the variables of a start that name the account's folder.

use kangentic_agent_common::shared::child_env::Environment;

use crate::agent_parser::AgentParser;

/// `accountHomeEnvOf(input)`: the agent's home variables this start sets, or `None` when it sets none.
#[must_use]
pub fn account_home_env_of(
    agent: Option<&dyn AgentParser>,
    environment: Option<&Environment>,
) -> Option<Environment> {
    let (names, environment) = (agent?.account_home_env_vars(), environment?);
    let picked: Environment = names?
        .into_iter()
        .filter_map(|name| {
            let value = environment.get(&name)?.clone();
            Some((name, value))
        })
        .collect();
    (!picked.is_empty()).then_some(picked)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct FolderAgent(Option<Vec<String>>);

    impl AgentParser for FolderAgent {
        fn account_home_env_vars(&self) -> Option<Vec<String>> {
            self.0.clone()
        }
    }

    #[test]
    fn picks_the_variables_the_original_picks() {
        for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "account-home-env") {
            let names: Option<Vec<String>> = case.argument(0);
            let agent = FolderAgent(names.filter(|_| case.argument::<String>(1) == "folder"));
            let agent = case
                .argument::<bool>(3)
                .then_some(&agent as &dyn AgentParser);
            let environment: Option<Environment> = case.argument(2);
            case.assert_returns(&account_home_env_of(agent, environment.as_ref()));
        }
    }
}
