use kangentic_ui_utils_board::format::agent_display_name::*;

use crate::check;

#[test]
fn agent_names() {
    check("agent-names", |case| {
        let agent: Option<String> = case.argument(0);
        let agent = agent.as_deref();
        (
            agent_display_name(agent),
            agent_short_name(agent),
            agent_install_url(agent),
            agent_login_command(agent),
        )
    });
    check("recommended-agent-order", |_| RECOMMENDED_AGENT_ORDER);
}
