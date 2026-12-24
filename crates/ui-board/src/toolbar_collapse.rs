//! What the toolbar's controls give up when the row gets narrow, and in which order.
//!
//! The row carries a step in its attributes, and the classes here follow those.

use kangentic_ui_common::toolbar_search_filter::ToolbarControlCollapse;

pub const TOOLBAR_ROW_CLASS: &str = "@container group/toolbar";
pub const TOOLBAR_COLLAPSE_STEP_COUNT: usize = 5;
pub const TOOLBAR_SEARCH_ROOM_PX: f64 = 152.0;
pub const TOOLBAR_SEARCH_ATTRIBUTE: &str = "data-toolbar-search";
pub(crate) const COLLAPSE_STEP_ATTRIBUTE: &str = "data-collapse-step";

/// The first step whose width leaves the search its room, or the last one.
#[must_use]
pub fn choose_collapse_step(costs: &[f64], available: f64, search_room: f64) -> usize {
    costs
        .iter()
        .position(|cost| cost + search_room <= available)
        .unwrap_or_else(|| costs.len().saturating_sub(1))
}

#[must_use]
pub const fn filters_collapsed(step: usize) -> bool {
    step >= 1
}

#[must_use]
pub const fn switcher_collapsed(step: usize) -> bool {
    step >= 2
}

#[must_use]
pub const fn primary_collapsed(step: usize) -> bool {
    step >= 3
}

#[must_use]
pub const fn terminal_tightened(step: usize) -> bool {
    step >= 4
}

/// The attributes of the row at this step, `None` for one it does not have.
#[must_use]
pub fn collapse_step_attributes(
    step: usize,
) -> [(&'static str, Option<String>); TOOLBAR_COLLAPSE_STEP_COUNT] {
    let mark = |is_on: bool| is_on.then(String::new);
    [
        (COLLAPSE_STEP_ATTRIBUTE, Some(step.to_string())),
        ("data-collapse-filters", mark(filters_collapsed(step))),
        ("data-collapse-switcher", mark(switcher_collapsed(step))),
        ("data-collapse-primary", mark(primary_collapsed(step))),
        ("data-collapse-terminal", mark(terminal_tightened(step))),
    ]
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ToolbarCollapseClasses {
    pub filter_control: ToolbarControlCollapse,
    pub view_switcher_label: &'static str,
    pub view_switcher_icon: &'static str,
    pub view_switcher_spacing: &'static str,
    pub primary_action: ToolbarControlCollapse,
    pub command_terminal_control: ToolbarControlCollapse,
    pub prompts_chevron: &'static str,
    pub divider: &'static str,
}

pub const TOOLBAR_COLLAPSE: ToolbarCollapseClasses = ToolbarCollapseClasses {
    filter_control: ToolbarControlCollapse {
        button: "shrink-0 justify-center px-3 group-data-[collapse-filters]/toolbar:w-9 group-data-[collapse-filters]/toolbar:h-[34px] group-data-[collapse-filters]/toolbar:px-0",
        label: "group-data-[collapse-filters]/toolbar:hidden",
        button_with_count: Some(
            "shrink-0 justify-center px-3 group-data-[collapse-filters]/toolbar:h-[34px] group-data-[collapse-filters]/toolbar:px-2",
        ),
    },
    view_switcher_label: "group-data-[collapse-switcher]/toolbar:hidden",
    view_switcher_icon: "hidden items-center h-5 group-data-[collapse-switcher]/toolbar:flex",
    view_switcher_spacing: "px-3 gap-1.5 group-data-[collapse-switcher]/toolbar:px-1 group-data-[collapse-switcher]/toolbar:gap-0.5",
    primary_action: ToolbarControlCollapse {
        button: "shrink-0 justify-center px-3 group-data-[collapse-primary]/toolbar:w-9 group-data-[collapse-primary]/toolbar:h-[34px] group-data-[collapse-primary]/toolbar:px-0",
        label: "group-data-[collapse-primary]/toolbar:hidden",
        button_with_count: None,
    },
    command_terminal_control: ToolbarControlCollapse {
        button: "shrink-0 justify-center px-3 group-data-[collapse-filters]/toolbar:px-2 group-data-[collapse-terminal]/toolbar:px-1.5",
        label: "group-data-[collapse-filters]/toolbar:hidden",
        button_with_count: None,
    },
    prompts_chevron: "shrink-0 w-7 group-data-[collapse-terminal]/toolbar:w-5",
    divider: "h-5 shrink-0 w-px mx-2.5 bg-edge/50 group-data-[collapse-primary]/toolbar:w-0 group-data-[collapse-primary]/toolbar:mx-1 group-data-[collapse-primary]/toolbar:bg-transparent",
};

/// The backlog's row, whose main button is wider.
pub const BACKLOG_TOOLBAR_COLLAPSE: ToolbarCollapseClasses = ToolbarCollapseClasses {
    primary_action: ToolbarControlCollapse {
        button: "shrink-0 justify-center px-4 group-data-[collapse-primary]/toolbar:w-9 group-data-[collapse-primary]/toolbar:h-[34px] group-data-[collapse-primary]/toolbar:px-0",
        label: "group-data-[collapse-primary]/toolbar:hidden",
        button_with_count: None,
    },
    ..TOOLBAR_COLLAPSE
};
