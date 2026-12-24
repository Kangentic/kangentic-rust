//! What an agent is told when it starts.

mod budget;
mod recap;
mod task_vars;
mod template;
mod workflow_xml;
mod xml;

pub use budget::{INLINE_PROMPT_BUDGET, KeptPart, command_line_length, fit_command_line};
pub use recap::{
    ExpiredConversationRecapInput, ExpiredConversationRecapSources, NoRecapSources, RecapGitState, RecapMode,
    RecapTask, build_expired_conversation_recap,
};
pub use task_vars::{
    RemoteAgentPaths, TaskVarsHost, TaskVarsInput, TemplateMove, resolve_task_template_vars,
};
pub use template::{TemplateVars, interpolate_task_template, interpolate_template};
pub use workflow_xml::{
    WorkflowBlocker, WorkflowDependent, WorkflowLines, WorkflowXmlInput, build_workflow_xml,
};
pub use xml::{
    BriefXmlInput, HandoffXmlInput, TaskXmlArtifact, TaskXmlInput, build_brief_xml, build_handoff_xml,
    build_task_xml, escape_xml, map_handoff_session_path,
};
