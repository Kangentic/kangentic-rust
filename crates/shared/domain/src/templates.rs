//! The `{{variables}}` a prompt or an automation can use, and how their values are escaped.

mod escape;
mod vars;

pub use escape::{
    TemplateEscape, apply_template_escape, escape_for_json_string, escape_for_url,
    strip_shell_metacharacters,
};
pub use vars::{
    DEFAULT_SPAWN_PROMPT_TEMPLATE, TASK_TEMPLATE_VARS, TEMPLATE_VARIABLE, TaskTemplateContext,
    TaskTemplateVarInfo, TaskTemplateVarName, template_uses_var, template_vars_for,
};
