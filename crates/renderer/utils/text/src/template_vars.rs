//! The variables of a shortcut's command, such as `{{cwd}}`.

use kangentic_i18n::{Message, msg};
use kangentic_shared_domain::templates::strip_shell_metacharacters;
use serde::{Deserialize, Serialize};

/// What the variables stand for, for one task.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShortcutContext {
    pub cwd: String,
    pub branch_name: String,
    pub task_title: String,
    pub project_path: String,
}

/// A variable, as the picker beside a command's field lists it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TemplateVariableOption {
    pub name: &'static str,
    /// How it is written in the command.
    pub chip: &'static str,
    pub description: Message,
    /// Where it has a value, when that is not everywhere.
    pub availability: Option<Message>,
}

const fn variable(
    name: &'static str,
    chip: &'static str,
    description: Message,
) -> TemplateVariableOption {
    TemplateVariableOption {
        name,
        chip,
        description,
        availability: None,
    }
}

pub const SHORTCUT_TEMPLATE_VARS: [TemplateVariableOption; 4] = [
    variable(
        "cwd",
        "{{cwd}}",
        msg!("The folder the shortcut runs in: the task's worktree, else the project."),
    ),
    variable(
        "branchName",
        "{{branchName}}",
        msg!("The task's branch, or the terminals' branch in a Command Terminal."),
    ),
    variable(
        "taskTitle",
        "{{taskTitle}}",
        msg!("The task's title. Empty in a Command Terminal."),
    ),
    variable(
        "projectPath",
        "{{projectPath}}",
        msg!("The project's folder."),
    ),
];

/// The command to run. A title and a branch name lose what a shell would act on. The folders do not.
#[must_use]
pub fn resolve_shortcut_command(template: &str, context: &ShortcutContext) -> String {
    let command = replace_all(template, "{{cwd}}", &context.cwd);
    let branch_name = strip_shell_metacharacters(&context.branch_name);
    let command = replace_all(&command, "{{branchName}}", &branch_name);
    let task_title = strip_shell_metacharacters(&context.task_title);
    let command = replace_all(&command, "{{taskTitle}}", &task_title);
    replace_all(&command, "{{projectPath}}", &context.project_path)
}

/// `text.replace(/found/g, replacement)`.
///
/// A kept bug of the original: JavaScript reads `$$`, `$&`, `$'` and a dollar with a backtick in the replacement as
/// a dollar, the variable, the text after it and the text before it. So a folder named `a$$b` loses a dollar.
fn replace_all(text: &str, found: &str, replacement: &str) -> String {
    let mut written = String::with_capacity(text.len() + replacement.len());
    let mut from = 0;
    for (at, _) in text.match_indices(found) {
        let after = at + found.len();
        written.push_str(&text[from..at]);
        let mut rest = replacement;
        while let Some(dollar) = rest.find('$') {
            written.push_str(&rest[..dollar]);
            let (stands_for, length) = match rest.as_bytes().get(dollar + 1) {
                Some(b'$') => ("$", 2),
                Some(b'&') => (found, 2),
                Some(b'`') => (&text[..at], 2),
                Some(b'\'') => (&text[after..], 2),
                _ => ("$", 1),
            };
            written.push_str(stands_for);
            rest = &rest[dollar + length..];
        }
        written.push_str(rest);
        from = after;
    }
    written.push_str(&text[from..]);
    written
}
