//! `prompt-tools.ts`: the prompts a user saved, which the Prompts menu offers.

use std::sync::Arc;

use kangentic_agent_launch::board_prompts::ICON_NAME_MAX_CHARS;
use kangentic_mcp_server::schema::{SchemaExt, number, object, one_of, string};
use kangentic_mcp_server::{Access, Definition};
use kangentic_shared_content::board::prompts::{
    BOARD_PROMPT_MESSAGE_MAX_CHARS, BOARD_PROMPT_NAME_MAX_CHARS,
};

use crate::js::limit;
use crate::request::forward::{Forward, project_selector};
use crate::request::project_resolver::RequestResolver;
use crate::request::toolbox::Toolbox;

const PROMPT_SELECTOR_DESCRIPTION: &str =
    "The prompt's name (case-insensitive) or id. Use kangentic_list_prompts to see them.";
const ICON_DESCRIPTION: &str = "A Lucide icon name in kebab-case (e.g. \"rocket\", \"bug\", \"git-pull-request\"), from \
    lucide.dev/icons. An unknown name is refused with the closest names.";
const POSITION_DESCRIPTION: &str = "The prompt's 1-based place in the Prompts menu (1 is first).";
const SCOPE_DESCRIPTION: &str = "Where the prompt is saved: \"team\" in kangentic.json, shared with the team through git, or \
    \"personal\" in kangentic.local.json on this computer.";

pub fn register(tools: &mut Toolbox, resolver: &Arc<RequestResolver>) {
    tools.forward(
        resolver,
        Definition::new("kangentic_list_prompts")
            .description(
                "List the project's saved prompts in Prompts menu order, the built-in starters included. \
                Returns each prompt's position, id, name, icon, scope (\"built-in\", \"team\" or \
                \"personal\"), and its full message. Check here before saving a prompt, so you update one \
                that already says the same thing instead of adding a near duplicate.",
            )
            .arguments(object().field("project", project_selector()))
            .access(Access::ReadOnly),
        Forward::to("list_prompts", "Failed to list prompts"),
    );
    tools.forward(
        resolver,
        Definition::new("kangentic_create_prompt")
            .description(
                "Save a new prompt to the project's Prompts menu: a named message the user can send to a \
                new Command Terminal, a task's agent, or a running Command Terminal in one click. Use it \
                when the user asks to save something they type often. Names are unique in a project, \
                case-insensitive; a clash is refused with the existing prompt's id so you can update it \
                instead. Write the message as the user would type it to an agent. It may use task template \
                variables such as {{title}} or {{branchName}}, filled in when it is sent to a task.",
            )
            .arguments(
                object()
                    .field(
                        "name",
                        string().max(limit(BOARD_PROMPT_NAME_MAX_CHARS)).describe(
                            "The menu label, short and unique in this project (e.g. \"Review this \
                            PR\").",
                        ),
                    )
                    .field(
                        "message",
                        string()
                            .max(limit(BOARD_PROMPT_MESSAGE_MAX_CHARS))
                            .describe("The message the prompt sends. Newlines are kept."),
                    )
                    .field(
                        "icon",
                        string()
                            .max(limit(ICON_NAME_MAX_CHARS))
                            .optional()
                            .describe(format!("{ICON_DESCRIPTION} Omit for the default message icon.")),
                    )
                    .field(
                        "position",
                        number()
                            .int()
                            .min(1)
                            .optional()
                            .describe(format!("{POSITION_DESCRIPTION} Omit to put it last.")),
                    )
                    .field(
                        "scope",
                        one_of(["team", "personal"])
                            .optional()
                            .describe(format!("{SCOPE_DESCRIPTION} Omit for team.")),
                    )
                    .field("project", project_selector()),
            )
            .access(Access::Mutating),
        Forward::to("create_prompt", "Failed to save prompt")
            .pass(["name", "message", "icon", "position", "scope"])
            .always_annotated(),
    );
    tools.forward(
        resolver,
        Definition::new("kangentic_update_prompt")
            .description(
                "Change a saved prompt: rename it, rewrite its message, change its icon, move it in the \
                menu, or move it between team and personal. Fields you omit stay as they are. On a \
                built-in starter this saves only what you changed, in the scope you name (team by default).",
            )
            .arguments(
                object()
                    .field("prompt", string().describe(PROMPT_SELECTOR_DESCRIPTION))
                    .field(
                        "name",
                        string()
                            .max(limit(BOARD_PROMPT_NAME_MAX_CHARS))
                            .optional()
                            .describe("New menu label, unique in this project."),
                    )
                    .field(
                        "message",
                        string()
                            .max(limit(BOARD_PROMPT_MESSAGE_MAX_CHARS))
                            .optional()
                            .describe("New message. Replaces the whole message."),
                    )
                    .field(
                        "icon",
                        string()
                            .max(limit(ICON_NAME_MAX_CHARS))
                            .optional()
                            .describe(ICON_DESCRIPTION),
                    )
                    .field(
                        "position",
                        number()
                            .int()
                            .min(1)
                            .optional()
                            .describe(format!("{POSITION_DESCRIPTION} Omit to leave it where it is.")),
                    )
                    .field(
                        "scope",
                        one_of(["team", "personal"])
                            .optional()
                            .describe(format!("{SCOPE_DESCRIPTION} Omit to leave it where it is.")),
                    )
                    .field("project", project_selector()),
            )
            .access(Access::Mutating),
        Forward::to("update_prompt", "Failed to update prompt")
            .pass(["prompt", "name", "message", "icon", "position", "scope"])
            .always_annotated(),
    );
    tools.forward(
        resolver,
        Definition::new("kangentic_delete_prompt")
            .description(
                "Delete a saved prompt from the project's Prompts menu. Deleting a built-in starter hides \
                it; Settings > Prompts > Presets puts it back.",
            )
            .arguments(
                object()
                    .field("prompt", string().describe(PROMPT_SELECTOR_DESCRIPTION))
                    .field("project", project_selector()),
            )
            .access(Access::Mutating),
        Forward::to("delete_prompt", "Failed to delete prompt")
            .pass(["prompt"])
            .always_annotated(),
    );
}
