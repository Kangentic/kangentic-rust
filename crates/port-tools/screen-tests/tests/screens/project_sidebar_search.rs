//! The search in the list of projects: what it leaves, how it is cleared, and what it does to groups.
use crate::app::{create_project, launch_page, launch_seeded};
use crate::expect::expect;
use crate::locator::{Find, Locator};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "Project Sidebar Search > typing filters the project list by name",
        filters,
    ),
    (
        "Project Sidebar Search > clearing the search restores the full list",
        clears,
    ),
    (
        "Project Sidebar Search > Escape clears the search input",
        escape,
    ),
    (
        "Project Sidebar Search > no matches shows the empty-state hint",
        no_matches,
    ),
    (
        "Project Sidebar Search - group edge cases > collapsed group force-expands when its children match the search query",
        group_opens,
    ),
    (
        "Project Sidebar Search - group edge cases > group with zero matching children is hidden entirely during search",
        group_goes,
    ),
]);

#[track_caller]
fn three_projects() -> Page {
    let page = launch_page();
    for name in ["Alpha", "Beta", "Gamma"] {
        create_project(&page, name);
    }
    page
}

/// A closed group with the open project in it, and a project without a group.
#[track_caller]
fn closed_group() -> Page {
    let page = launch_seeded(include_str!("seeds/project_sidebar_search.js"));
    page.locator(r#"[data-swimlane-name="To Do"]"#)
        .wait_visible(15_000);
    page
}

fn search(page: &Page) -> Locator {
    page.get_by_test_id("project-sidebar-search")
}

fn project(page: &Page, name: &str) -> Locator {
    let sidebar = page.locator(".bg-surface-raised").first();
    sidebar.locator(&format!("[role=\"button\"]:has-text(\"{name}\")"))
}

fn filters() {
    let page = three_projects();
    search(&page).fill("alp");
    expect(&project(&page, "Alpha")).to_be_visible();
    expect(&project(&page, "Beta")).to_have_count(0);
    expect(&project(&page, "Gamma")).to_have_count(0);
}

fn clears() {
    let page = three_projects();
    search(&page).fill("alp");
    page.get_by_test_id("project-sidebar-search-clear").click();
    for name in ["Alpha", "Beta", "Gamma"] {
        expect(&project(&page, name)).to_be_visible();
    }
}

fn escape() {
    let page = three_projects();
    search(&page).fill("alp");
    search(&page).press("Escape");
    expect(&search(&page)).to_have_value("");
}

fn no_matches() {
    let page = three_projects();
    search(&page).fill("zzzzzz");
    expect(&page.locator("text=No projects match")).to_be_visible();
}

fn group_opens() {
    let page = closed_group();
    expect(&project(&page, "InGroup")).to_be_hidden();
    search(&page).fill("InGroup");
    expect(&project(&page, "InGroup")).to_be_visible();
}

fn group_goes() {
    let page = closed_group();
    let group = page.locator(r#"[data-testid^="project-group-"]"#);
    expect(&group).to_be_visible();
    search(&page).fill("Ungrouped");
    expect(&group).to_be_hidden();
    expect(&project(&page, "Ungrouped")).to_be_visible();
}
