//! Groups and places in the left panel, as an agent names them.

use kangentic_shared_domain::js::trim;
use kangentic_shared_types::{Project, ProjectGroup};

use crate::error::ToolError;

/// What a tool writes about the projects and groups of the left panel. Nothing here tells the windows.
pub trait LeftPanel: Send + Sync {
    /// # Errors
    /// When it cannot be written.
    fn create_group(&self, name: &str) -> Result<ProjectGroup, ToolError>;

    /// # Errors
    /// When the group is gone or it cannot be written.
    fn rename_group(&self, group_id: &str, name: &str) -> Result<(), ToolError>;

    /// Its projects stay, in no group.
    ///
    /// # Errors
    /// When it cannot be written.
    fn delete_group(&self, group_id: &str) -> Result<(), ToolError>;

    /// # Errors
    /// When it cannot be written.
    fn reorder_groups(&self, group_ids: &[String]) -> Result<(), ToolError>;

    /// # Errors
    /// When it cannot be written.
    fn set_group(&self, project_id: &str, group_id: Option<&str>) -> Result<(), ToolError>;

    /// # Errors
    /// When the project is gone or it cannot be written.
    fn rename_project(&self, project_id: &str, name: &str) -> Result<(), ToolError>;

    /// `project_ids` has every project, the hidden ones too.
    ///
    /// # Errors
    /// When it cannot be written.
    fn reorder_projects(&self, project_ids: &[String]) -> Result<(), ToolError>;
}

fn is_same_name(left: &str, right: &str) -> bool {
    trim(left).to_lowercase() == trim(right).to_lowercase()
}

fn listed<'a>(groups: impl IntoIterator<Item = &'a ProjectGroup>) -> String {
    let groups: Vec<_> = groups
        .into_iter()
        .map(|group| format!("\"{}\" (id: {})", group.name, group.id))
        .collect();
    groups.join(", ")
}

/// The group a caller named by its name or id.
pub(crate) fn require_group<'a>(
    groups: &'a [ProjectGroup],
    selector: &str,
) -> Result<&'a ProjectGroup, ToolError> {
    if let Some(group) = groups.iter().find(|group| group.id == trim(selector)) {
        return Ok(group);
    }
    // The left panel lets two groups share a name.
    let named: Vec<_> = groups
        .iter()
        .filter(|group| is_same_name(&group.name, selector))
        .collect();
    Err(ToolError::refused(match *named {
        [group] => return Ok(group),
        [] if groups.is_empty() => {
            "There are no groups. Make one with kangentic_create_group.".to_owned()
        }
        [] => format!(
            "No group matching \"{selector}\". Groups: {}.",
            listed(groups)
        ),
        [..] => format!(
            "Several groups are called \"{selector}\": {}. Pass the id of the one you mean.",
            listed(named)
        ),
    }))
}

/// A name no other group has. An agent finds a group by its name, so it may not make two alike.
pub(crate) fn require_free_group_name<'a>(
    groups: &[ProjectGroup],
    name: &'a str,
    except_group_id: Option<&str>,
) -> Result<&'a str, ToolError> {
    let name = trim(name);
    if name.is_empty() {
        return Err(ToolError::refused("A group needs a name.".to_owned()));
    }
    let mut others = groups
        .iter()
        .filter(|group| Some(&*group.id) != except_group_id);
    match others.find(|group| is_same_name(&group.name, name)) {
        Some(taken) => Err(ToolError::refused(format!(
            "A group named \"{}\" already exists (id: {}).",
            taken.name, taken.id
        ))),
        None => Ok(name),
    }
}

/// The ids with one moved to a place, counted from 1. A place past the end is the end.
#[must_use]
pub fn moved_to(mut ids: Vec<String>, id: &str, position: usize) -> Vec<String> {
    ids.retain(|candidate| candidate != id);
    let index = position.saturating_sub(1).min(ids.len());
    ids.insert(index, id.to_owned());
    ids
}

/// Every project's order with one moved to a place among its group, or among the ungrouped ones. The others keep their
/// places, hidden projects too, so a host that comes back finds them where they were.
pub(crate) fn project_order_with(
    projects: &[Project],
    project_id: &str,
    position: usize,
    is_shown: impl Fn(&Project) -> bool,
) -> Vec<String> {
    let own = projects.iter().find(|project| project.id == project_id);
    let group_id = own.and_then(|project| project.group_id.as_deref());
    let is_sibling =
        |project: &Project| project.group_id.as_deref() == group_id && is_shown(project);
    let siblings = projects.iter().filter(|project| is_sibling(project));
    let siblings = siblings.map(|project| project.id.clone()).collect();
    let mut siblings = moved_to(siblings, project_id, position).into_iter();
    projects
        .iter()
        .map(|project| {
            let sibling = is_sibling(project).then(|| siblings.next()).flatten();
            sibling.unwrap_or_else(|| project.id.clone())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use kangentic_shared_types::Number;
    use serde_json::json;

    use super::*;

    fn group(id: &str, name: &str) -> ProjectGroup {
        ProjectGroup {
            id: id.to_owned(),
            name: name.to_owned(),
            position: Number::ZERO,
            is_collapsed: false,
        }
    }

    fn project(id: &str, group_id: Option<&str>) -> Project {
        let row = json!({
            "id": id, "name": id, "path": "/p", "github_url": null, "default_agent": "claude",
            "default_model": null, "default_effort": null, "group_id": group_id, "position": 0,
            "last_opened": "", "created_at": "",
        });
        serde_json::from_value(row).unwrap()
    }

    fn refusal<Found: std::fmt::Debug>(found: Result<Found, ToolError>) -> String {
        found.unwrap_err().to_string()
    }

    #[test]
    fn a_group_is_found_by_its_id_or_its_name_in_any_case() {
        let groups = [group("g1", "Clients "), group("g2", "g1"), group("g3", "")];
        assert_eq!(require_group(&groups, " g1 ").unwrap().name, "Clients ");
        assert_eq!(require_group(&groups, "CLIENTS").unwrap().id, "g1");
        assert_eq!(
            refusal(require_group(&groups[..1], " Nope")),
            "No group matching \" Nope\". Groups: \"Clients \" (id: g1)."
        );
        assert_eq!(
            refusal(require_group(&[], "Nope")),
            "There are no groups. Make one with kangentic_create_group."
        );
    }

    /// The left panel lets a user give two the same name.
    #[test]
    fn of_two_groups_with_one_name_the_id_says_which() {
        let groups = [group("g1", "Clients"), group("g2", "clients")];
        assert_eq!(
            refusal(require_group(&groups, "Clients")),
            "Several groups are called \"Clients\": \"Clients\" (id: g1), \"clients\" (id: g2). Pass the id of the one you mean."
        );
        assert_eq!(require_group(&groups, "g2").unwrap().id, "g2");
    }

    #[test]
    fn a_new_name_is_trimmed_filled_and_no_other_groups() {
        let groups = [group("g1", "Clients"), group("g2", "Tools")];
        assert_eq!(
            require_free_group_name(&groups, " New ", None).unwrap(),
            "New"
        );
        assert_eq!(
            refusal(require_free_group_name(&groups, " ", None)),
            "A group needs a name."
        );
        assert_eq!(
            refusal(require_free_group_name(&groups, "clients", Some("g2"))),
            "A group named \"Clients\" already exists (id: g1)."
        );
        // Its own name in another case is no other group's.
        assert_eq!(
            require_free_group_name(&groups, "CLIENTS", Some("g1")).unwrap(),
            "CLIENTS"
        );
    }

    #[test]
    fn a_place_past_the_end_is_the_end() {
        let ids = || ["a", "b", "c"].map(str::to_owned).to_vec();
        assert_eq!(moved_to(ids(), "c", 1), ["c", "a", "b"]);
        assert_eq!(moved_to(ids(), "a", 2), ["b", "a", "c"]);
        assert_eq!(moved_to(ids(), "a", 99), ["b", "c", "a"]);
    }

    /// A project of a host that is removed comes back when the host does, and has to be where it was.
    #[test]
    fn only_the_shown_projects_of_the_group_change_places() {
        let projects = [
            project("a", Some("g1")),
            project("loose", None),
            project("hidden", Some("g1")),
            project("b", Some("g1")),
            project("other", Some("g2")),
            project("c", Some("g1")),
        ];
        let order = |id: &str, place| {
            project_order_with(&projects, id, place, |project| project.id != "hidden")
        };
        assert_eq!(order("c", 1), ["c", "loose", "hidden", "a", "other", "b"]);
        assert_eq!(order("a", 99), ["b", "loose", "hidden", "c", "other", "a"]);
        assert_eq!(
            order("loose", 5),
            ["a", "loose", "hidden", "b", "other", "c"]
        );
    }
}
