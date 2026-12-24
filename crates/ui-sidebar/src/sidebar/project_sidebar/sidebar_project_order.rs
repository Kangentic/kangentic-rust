//! Which projects stand in which group, and in which order.

use std::cmp::Ordering;
use std::ops::Deref;

use indexmap::IndexMap;
use kangentic_shared_types::{Number, Project, ProjectGroup};

/// The projects as the sidebar shows them. `P` and `G` are whatever holds a row: a `Shared`, a reference.
///
/// As in the original, a project whose group is gone is nowhere in here while there are other groups.
#[derive(Debug, Clone, PartialEq)]
pub struct SidebarProjectGrouping<P, G> {
    pub sorted_groups: Vec<G>,
    pub ungrouped_projects: Vec<P>,
    pub grouped_projects: IndexMap<String, Vec<P>>,
}

fn by_position(first: Number, second: Number) -> Ordering {
    first.partial_cmp(&second).unwrap_or(Ordering::Equal)
}

/// The group a project is in. An empty id is none.
pub(crate) fn group_of(project: &Project) -> Option<&str> {
    project.group_id.as_deref().filter(|id| !id.is_empty())
}

#[must_use]
pub fn group_sidebar_projects<P, G>(projects: &[P], groups: &[G]) -> SidebarProjectGrouping<P, G>
where
    P: Deref<Target = Project> + Clone,
    G: Deref<Target = ProjectGroup> + Clone,
{
    let mut sorted_groups = groups.to_vec();
    sorted_groups.sort_by(|first, second| by_position(first.position, second.position));
    if groups.is_empty() {
        return SidebarProjectGrouping {
            sorted_groups,
            ungrouped_projects: projects.to_vec(),
            grouped_projects: IndexMap::new(),
        };
    }
    let projects_of = |group: &G| {
        let is_in_group = |project: &&P| project.group_id.as_ref() == Some(&group.id);
        let mut found: Vec<P> = projects.iter().filter(is_in_group).cloned().collect();
        found.sort_by(|first, second| by_position(first.position, second.position));
        (group.id.clone(), found)
    };
    SidebarProjectGrouping {
        ungrouped_projects: projects
            .iter()
            .filter(|project| group_of(project).is_none())
            .cloned()
            .collect(),
        grouped_projects: sorted_groups.iter().map(projects_of).collect(),
        sorted_groups,
    }
}

/// Every project from the top of the sidebar to its end, those of a collapsed group too.
#[must_use]
pub fn sidebar_visual_order<P: Clone, G: Deref<Target = ProjectGroup>>(
    grouping: &SidebarProjectGrouping<P, G>,
) -> Vec<P> {
    let grouped = grouping
        .sorted_groups
        .iter()
        .filter_map(|group| grouping.grouped_projects.get(&group.id));
    grouped
        .flatten()
        .chain(&grouping.ungrouped_projects)
        .cloned()
        .collect()
}
