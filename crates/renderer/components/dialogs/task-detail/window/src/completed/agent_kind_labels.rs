//! What the finished view calls each agent of a task: `agent-kind-labels.ts`.

use kangentic_i18n::{Message, msg};
use kangentic_shared_types::TaskReportAgentKind;

#[must_use]
pub fn agent_kind_label(kind: TaskReportAgentKind) -> Message {
    match kind {
        TaskReportAgentKind::Main => msg!("Main", context: "agent kind"),
        TaskReportAgentKind::Isolated => msg!("Isolated", context: "agent kind"),
        TaskReportAgentKind::Design => msg!("Design", context: "agent kind"),
    }
}
