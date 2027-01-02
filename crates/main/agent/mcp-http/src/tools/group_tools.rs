//! The tools for the groups of the left panel. `kangentic_update_project` puts a project into one. No phone may call one.

use std::sync::Arc;

use kangentic_agent_launch::running_work::{ApprovalDeed, DeedVerb, NamedInQuestion};
use kangentic_mcp_server::schema::{SchemaExt, number, object, string};
use kangentic_mcp_server::{Access, Definition, ToolCall, ToolResult};
use serde_json::{Map, json};

use crate::error::ToolError;
use crate::js::Arguments;
use crate::request::left_panel::{moved_to, require_free_group_name, require_group};
use crate::request::owner_deed::{Acted, DeedCaller, IN_THE_LEFT_PANEL, counted, with_owners_yes};
use crate::request::project_resolver::RequestResolver;
use crate::request::register_project::{RegistrationApp, Registrations};
use crate::request::toolbox::{Answer, Toolbox};

/// What a call of these tools works with.
#[derive(Clone)]
struct GroupTools {
    resolver: Arc<RequestResolver>,
    app: Arc<dyn RegistrationApp>,
    caller_session_id: Option<String>,
}

/// `caller_session_id` is `None` for a caller whose user cannot be asked.
pub fn register(
    tools: &mut Toolbox,
    resolver: &Arc<RequestResolver>,
    registrations: &Registrations,
    caller_session_id: Option<&str>,
) {
    let group_tools = GroupTools {
        resolver: Arc::clone(resolver),
        app: Arc::clone(registrations.app()),
        caller_session_id: caller_session_id.map(str::to_owned),
    };
    let here = group_tools.clone();
    tools.add(
        Definition::new("kangentic_create_group")
            .description(
                "Add a group to the left panel. A group holds projects, each project holds boards. Put \
                projects in it with kangentic_update_project.",
            )
            .arguments(object().field(
                "name",
                string().describe("Name of the new group. Must differ from the other groups."),
            ))
            .access(Access::Mutating),
        move |call| {
            let here = here.clone();
            async move {
                let creating = async { here.create(&call) };
                here.resolver.change_places(creating).await
            }
        },
    );
    let here = group_tools.clone();
    tools.add(
        Definition::new("kangentic_update_group")
            .description(
                "Rename a group, or move it to another place among the groups in the left panel.",
            )
            .arguments(
                object()
                    .field(
                        "group",
                        string().describe("Name or id of the group to change."),
                    )
                    .field(
                        "name",
                        string()
                            .optional()
                            .describe("New name. Must differ from the other groups."),
                    )
                    .field(
                        "position",
                        number()
                            .int()
                            .min(1)
                            .optional()
                            .describe("New place among the groups, 1 for the first."),
                    ),
            )
            .access(Access::Mutating),
        move |call| {
            let here = here.clone();
            async move {
                let updating = async { here.update(&call) };
                here.resolver.change_places(updating).await
            }
        },
    );
    tools.add(
        Definition::new("kangentic_delete_group")
            .description(
                "Delete a group. Its projects stay and become ungrouped. The user has to say yes first: the \
                first call changes nothing and returns the question to ask them, and the same call after \
                their yes deletes it.",
            )
            .arguments(object().field(
                "group",
                string().describe("Name or id of the group to delete."),
            ))
            .access(Access::Mutating),
        move |call| {
            let here = group_tools.clone();
            async move { here.resolver.change_places(here.delete(&call)).await }
        },
    );
}

impl GroupTools {
    fn create(&self, call: &ToolCall) -> Answer {
        let name = call.arguments.text("name").unwrap_or_default();
        let groups = self.app.groups()?;
        let group = self
            .app
            .create_group(require_free_group_name(&groups, name, None)?)?;
        self.app.project_list_changed();
        let data = [("id", json!(group.id)), ("name", json!(group.name))];
        let data = data.map(|(name, value)| (name.to_owned(), value));
        Ok(ToolResult {
            structured: Some(Map::from_iter(data)),
            ..ToolResult::text(format!(
                "Created group \"{}\" (id: {}).",
                group.name, group.id
            ))
        })
    }

    fn update(&self, call: &ToolCall) -> Answer {
        let (name, position) = (
            call.arguments.text("name"),
            call.arguments.whole("position"),
        );
        if name.is_none() && position.is_none() {
            let words = "Pass name, position, or both. The group was not changed.";
            return Err(ToolError::refused(words.to_owned()));
        }
        let groups = self.app.groups()?;
        let selector = call.arguments.text("group").unwrap_or_default();
        let group = require_group(&groups, selector)?;
        if let Some(name) = name {
            let name = require_free_group_name(&groups, name, Some(&group.id))?;
            self.app.rename_group(&group.id, name)?;
        }
        if let Some(position) = position {
            let ids = groups.iter().map(|group| group.id.clone()).collect();
            self.app
                .reorder_groups(&moved_to(ids, &group.id, position))?;
        }
        self.app.project_list_changed();
        let names: Vec<_> = self
            .app
            .groups()?
            .iter()
            .map(|group| format!("\"{}\"", group.name))
            .collect();
        Ok(ToolResult::text(format!(
            "Updated group \"{}\". Groups, in order: {}.",
            group.name,
            names.join(", ")
        )))
    }

    async fn delete(&self, call: &ToolCall) -> Answer {
        let selector = call.arguments.text("group").unwrap_or_default();
        let id = require_group(&self.app.groups()?, selector)?.id.clone();
        let own = self.resolver.default_project();
        let caller = DeedCaller {
            context: &*own.context,
            session_id: self.caller_session_id.as_deref(),
            otherwise: IN_THE_LEFT_PANEL,
        };
        let (_, deed) = self.describe_delete(&id)?;
        let deleting = with_owners_yes(caller, deed, |agreed_key| {
            std::future::ready(self.delete_as_agreed(&id, &agreed_key))
        });
        let name = deleting.await?;
        Ok(ToolResult::text(format!(
            "Deleted group \"{name}\". Its projects are ungrouped."
        )))
    }

    fn delete_as_agreed(&self, id: &str, agreed_key: &str) -> Result<Acted<String>, ToolError> {
        let (name, deed) = self.describe_delete(id)?;
        if deed.key != agreed_key {
            return Ok(Acted::Changed(deed));
        }
        self.app.delete_group(id)?;
        self.app.project_list_changed();
        Ok(Acted::Done(name))
    }

    /// The name of the group, and the question before it goes.
    fn describe_delete(&self, id: &str) -> Result<(String, ApprovalDeed), ToolError> {
        let name = require_group(&self.app.groups()?, id)?.name.clone();
        let projects = self.app.projects()?.into_iter();
        let mut project_ids: Vec<_> = projects
            .filter(|project| project.group_id.as_deref() == Some(id))
            .map(|project| project.id)
            .collect();
        project_ids.sort_unstable();
        let deed = group_deed(id, &name, project_ids);
        Ok((name, deed))
    }
}

fn group_deed(id: &str, name: &str, mut project_ids: Vec<String>) -> ApprovalDeed {
    let stays = if project_ids.is_empty() {
        "It holds no projects.".to_owned()
    } else {
        let projects = counted(project_ids.len(), "project");
        format!("Its {projects} will be ungrouped, and nothing in them changes.")
    };
    let subject = format!("group:{id}");
    let mut key = vec![subject.clone(), name.to_owned()];
    key.append(&mut project_ids);
    ApprovalDeed {
        verb: DeedVerb::Delete,
        subject,
        key: key.join("\n"),
        done_to: NamedInQuestion::Group {
            name: name.to_owned(),
        },
        also_named: Vec::new(),
        question: format!("This deletes the group \"{name}\". {stays}\nDo you want to delete it?"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::request::owner_deed::assert_a_yes_is_enough;

    #[test]
    fn the_question_says_what_happens_to_the_projects() {
        let deed = group_deed("g1", "Clients", vec!["p1".to_owned()]);
        let words = "This deletes the group \"Clients\". Its 1 project will be ungrouped, and nothing in them changes.\nDo you want to delete it?";
        assert_eq!(deed.question, words);
        assert_eq!(deed.key, "group:g1\nClients\np1");
        assert_a_yes_is_enough(&deed);

        let empty = group_deed("g1", "Clients", Vec::new());
        let words =
            "This deletes the group \"Clients\". It holds no projects.\nDo you want to delete it?";
        assert_eq!(empty.question, words);
        assert_a_yes_is_enough(&empty);
    }
}
