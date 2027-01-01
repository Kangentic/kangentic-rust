//! What the Command Terminal takes from the other screens.

use dioxus::prelude::*;
use indexmap::IndexSet;
use kangentic_shared_types::{BrowserCrashKind, GitActionTarget, PastedImageCapability};
use kangentic_ui_app::hooks::use_prompt_sender::PromptSender;
use kangentic_ui_app::hooks::use_task_split_resize::use_task_split_resize;
use kangentic_ui_browser::browser_badge_kind::browser_badge_kind;
use kangentic_ui_browser::browser_pane::BrowserPane;
use kangentic_ui_browser::close_browser::close_browser_for_task;
use kangentic_ui_changes::changes_panel::{ChangesGitTarget, ChangesPanel};
use kangentic_ui_command_bar::elsewhere::{
    CommandPalette, CommandTerminalBrowserPane, CommandTerminalChanges, CommandTerminalCheckout,
    CommandTerminalGit, CommandTerminalOthers, CommandTerminalShell, HeaderParts, HeaderPill,
    SplitResize, TerminalHandle, TerminalOptions, TerminalRefit, UsedTerminal,
};
use kangentic_ui_common::badges::icon_badge::IconBadgeKind;
use kangentic_ui_common::overlays::portal::Draw;
use kangentic_ui_common::page::ElementRef;
use kangentic_ui_sidebar::sidebar::project_sidebar::command_terminal_summary_label::command_terminal_summary_label;
use kangentic_ui_stores_board::Subscription;
use kangentic_ui_stores_board::sessions::CommandTerminalTone;
use kangentic_ui_task_detail::git::git_badge::{changes_badge_kind, changes_facts};
use kangentic_ui_task_detail::git::git_menu_items::GitMenuItems;
use kangentic_ui_task_detail::git::use_git_actions::{GitCheckout, use_git_actions};
use kangentic_ui_task_detail::task_detail_header::command_palette_popover::CommandPalettePopover;
use kangentic_ui_task_detail::task_detail_header::use_header_pill_overflow::{
    HeaderPillSpec, HeaderRefs, use_header_pill_overflow,
};
use kangentic_ui_terminal::context_bar::ContextBar;
use kangentic_ui_terminal::file_drop_overlay::FileDropOverlay;
use kangentic_ui_terminal::open as terminals;
use kangentic_ui_terminal::shell_pane::ShellPane;
use kangentic_ui_terminal::terminal_find_bar::TerminalFindBar;
use kangentic_ui_utils_board::terminal::terminal_arrival_focus::ArrivalFocusSite;
use web_sys::HtmlElement;

use super::browser::expect_browser;
use super::terminals::{
    PaneOfCommandTerminal, use_command_file_drop, use_command_pane, use_command_refit,
};
use crate::screen::app::Links;

/// The find bar of a terminal of the Command Terminal.
#[component]
fn FindBar(terminal: TerminalHandle, session_id: String, pane: ElementRef) -> Element {
    // One for as long as the terminal is there, as the bar follows the terminal it got first.
    let terminal = use_hook(|| terminals::TerminalHandle::new(PaneOfCommandTerminal(terminal)));
    rsx! {
        TerminalFindBar { terminal, session_id, pane }
    }
}

impl CommandTerminalOthers for Links {
    fn command_terminal_summary_label(&self, count: usize, tone: CommandTerminalTone) -> String {
        command_terminal_summary_label(count, tone)
    }

    fn send_prompt_to_command_terminal(&self, session_id: &str, prompt_id: &str) {
        PromptSender::new(self.app().frame.clone()).to_command_terminal(session_id, prompt_id);
    }

    fn close_browser_for_task(&self, owner_key: &str, project_id: &str) {
        let app = self.app();
        let project_id = Some(project_id.to_owned());
        // It goes on by itself, and tells of a failure.
        drop(close_browser_for_task(
            &app.core,
            &app.browser.window,
            &app.stores.sessions,
            owner_key.to_owned(),
            project_id,
        ));
    }

    fn write_to_session(&self, session_id: &str, data: &str) {
        self.app().terminals.line.write(session_id, data);
    }

    fn may_take_arrival_focus(
        &self,
        session_id: &str,
        site: ArrivalFocusSite,
        element: Option<&HtmlElement>,
    ) -> bool {
        let around = &self.app().around;
        around.may_take_arrival_focus(Some(session_id), site, element)
    }

    fn expect_browser(&self, owner_key: &str, project_id: &str) -> Subscription {
        expect_browser(&self.app().windows, owner_key, project_id)
    }

    fn browser_badge_kind(&self, crash: Option<BrowserCrashKind>, driving: bool) -> IconBadgeKind {
        browser_badge_kind(crash, driving)
    }

    fn use_git_actions(&self, checkout: Option<CommandTerminalCheckout>) -> CommandTerminalGit {
        let checkout = checkout.map(|checkout| GitCheckout {
            target: GitActionTarget::Terminal {
                slot: checkout.slot,
            },
            project_id: checkout.project_id,
            project_path: checkout.project_path,
            worktree_path: None,
            base_branch: checkout.base_branch,
            task: None,
            session_id: checkout.session_id,
        });
        let git = use_git_actions(checkout, true);
        let menu = git.clone();
        CommandTerminalGit {
            changes_badge: changes_badge_kind(0, false, git.state.as_ref()),
            changes_facts: changes_facts(0, false, git.state.as_ref()),
            menu_items: Draw::from(move |onclose: Callback<()>| {
                rsx! {
                    GitMenuItems { git: menu.clone(), onclose }
                }
            }),
            dialogs: git.dialogs,
        }
    }

    fn use_header_pill_overflow(
        &self,
        parts: &HeaderParts,
        pills: &[HeaderPill],
        frozen: bool,
    ) -> IndexSet<String> {
        let refs = HeaderRefs {
            header: parts.header.clone(),
            leading: parts.leading.clone(),
            trailing: parts.trailing.clone(),
            title: parts.title.clone(),
            pills: parts.pills.clone(),
            title_suffix: Some(parts.title_suffix.clone()),
        };
        let labels = pills.iter().filter_map(|pill| pill.label.clone()).collect();
        let pills: Vec<HeaderPillSpec> = pills
            .iter()
            .map(|pill| HeaderPillSpec {
                id: pill.id.clone(),
                priority: pill.priority,
            })
            .collect();
        use_header_pill_overflow(&refs, &pills, labels, frozen)
    }

    fn use_task_split_resize(&self, owner_key: &str, container: &ElementRef) -> SplitResize {
        let split = use_task_split_resize(owner_key, container);
        SplitResize {
            ratio: split.ratio,
            is_resizing: split.is_resizing,
            onresizestart: split.onresizestart,
        }
    }

    fn use_terminal(&self, options: TerminalOptions) -> UsedTerminal {
        use_command_pane(options)
    }

    fn use_terminal_refit(&self, refit: TerminalRefit) {
        use_command_refit(refit);
    }

    fn use_file_drop_overlay(
        &self,
        session_id: &str,
        terminal: &TerminalHandle,
        shell_name: Option<String>,
        paste_image_capability: Option<PastedImageCapability>,
    ) -> Element {
        let drop = use_command_file_drop(session_id, terminal, shell_name, paste_image_capability);
        rsx! {
            FileDropOverlay { drop }
        }
    }

    fn terminal_find_bar(
        &self,
        terminal: &TerminalHandle,
        session_id: &str,
        pane: &ElementRef,
    ) -> Element {
        rsx! {
            FindBar { terminal: terminal.clone(), session_id, pane: pane.clone() }
        }
    }

    fn command_palette(&self, palette: CommandPalette) -> Element {
        rsx! {
            CommandPalettePopover {
                trigger: palette.trigger,
                cwd: palette.cwd,
                onselect: palette.onselect,
                onclose: palette.onclose,
            }
        }
    }

    fn changes_panel(&self, panel: CommandTerminalChanges) -> Element {
        let checkout = panel.checkout;
        rsx! {
            ChangesPanel {
                entity_id: panel.entity_id,
                git_target: ChangesGitTarget {
                    target: GitActionTarget::Terminal { slot: checkout.slot },
                    project_id: checkout.project_id,
                    session_id: checkout.session_id,
                },
                project_path: checkout.project_path,
                base_branch: checkout.base_branch,
            }
        }
    }

    fn shell_pane(&self, pane: CommandTerminalShell) -> Element {
        rsx! {
            ShellPane {
                session_id: pane.session_id,
                panel_mode: pane.mode,
                onexpand: pane.onexpand,
                oncollapse: pane.oncollapse,
                pop_out_params: pane.pop_out_params,
            }
        }
    }

    fn browser_pane(&self, pane: CommandTerminalBrowserPane) -> Element {
        rsx! {
            BrowserPane {
                session_id: pane.session_id,
                task_id: pane.owner_key,
                cwd: pane.cwd,
                project_id: pane.project_id,
                visibility: pane.visibility,
            }
        }
    }

    fn context_bar(&self, session_id: &str, agent_fallback: Option<&str>) -> Element {
        rsx! {
            ContextBar { session_id, agent_fallback: agent_fallback.map(str::to_owned) }
        }
    }
}
