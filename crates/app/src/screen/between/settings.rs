//! What the tabs of the settings take from the other screens.

use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_devtools_screens::renderer::dev_tools_sections::DevToolsSections;
use kangentic_shared_types::*;
use kangentic_ui_app::hooks::use_project_board_prompts::use_project_board_prompt_files;
use kangentic_ui_app::hooks::use_project_relocation::use_project_relocation;
use kangentic_ui_app::hooks::use_terminal::theme::TERMINAL_DEFAULT_COLORS;
use kangentic_ui_changes_list::changes_scope;
use kangentic_ui_settings_tabs::app::{OpenTabParts, ProjectRelocation};
use kangentic_ui_settings_tabs::terminal_tab::TerminalColorKey;
use kangentic_ui_stores_board::Shared;

use crate::dev::IS_DEV;
use crate::screen::app::Links;

impl OpenTabParts for Links {
    fn use_project_relocation(&self, onrelocated: Callback<Shared<Project>>) -> ProjectRelocation {
        let moved =
            Rc::new(move |project: &Project| onrelocated.call(Shared::new(project.clone())));
        let relocation = use_project_relocation(Some(moved));
        ProjectRelocation {
            request_move: relocation.request_move,
            dialog: relocation.relocation_dialog,
        }
    }

    fn use_project_board_prompt_files(
        &self,
        project_path: &str,
    ) -> Option<Shared<BoardPromptFiles>> {
        let files = use_project_board_prompt_files(Some(project_path), true);
        // The tab takes another value for changed files, so one read stays one value.
        let mut kept = use_hook(|| CopyValue::new((None::<Rc<BoardPromptFiles>>, None)));
        let is_kept = match (&kept.peek().0, &files) {
            (Some(kept), Some(files)) => Rc::ptr_eq(kept, files),
            (kept, files) => kept.is_none() && files.is_none(),
        };
        if !is_kept {
            let shared = files.as_deref().cloned().map(Shared::new);
            kept.set((files, shared));
        }
        kept.peek().1.clone()
    }

    fn dev_tools_sections(&self, global_config: Shared<AppConfig>) -> Element {
        // Asked here too, so that the page of a build for users has nothing of them.
        if !IS_DEV {
            return VNode::empty();
        }
        rsx! {
            DevToolsSections { global_config: (*global_config).clone() }
        }
    }

    fn terminal_default_color(&self, key: TerminalColorKey) -> &'static str {
        match key {
            TerminalColorKey::Background => TERMINAL_DEFAULT_COLORS.background,
            TerminalColorKey::Foreground => TERMINAL_DEFAULT_COLORS.foreground,
            TerminalColorKey::Cursor => TERMINAL_DEFAULT_COLORS.cursor,
        }
    }

    fn to_live_scope(&self, saved: &OrUnknown<GitDiffScope>) -> GitDiffScope {
        changes_scope::to_live_scope(saved.clone().known()).into()
    }
}
