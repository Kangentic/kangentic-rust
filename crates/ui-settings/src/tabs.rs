//! Which component is which tab: `renderTab` of `AppSettingsPanel.tsx`.

use dioxus::prelude::*;
use kangentic_ui_stats_accounts::settings::app_settings_panel::SettingsTabContext;
use kangentic_ui_stats_accounts::settings::settings_tabs::SettingsTab;

use crate::accounts_tab::AccountsTab;
use crate::agent_tab::AgentTab;
use crate::artifacts_tab::ArtifactsTab;
use crate::behavior_tab::BehaviorTab;
use crate::board_prompts_tab::BoardPromptsTab;
use crate::board_tab::BoardTab;
use crate::browser_automation_tab::BrowserAutomationTab;
use crate::browser_tab::BrowserTab;
use crate::changes_tab::ChangesTab;
use crate::developer_tab::DeveloperTab;
use crate::dictation_tab::DictationTab;
use crate::general_tab::GeneralTab;
use crate::git_tab::GitTab;
use crate::hotkeys_tab::HotkeysTab;
use crate::knowledge_graph_tab::KnowledgeGraphTab;
use crate::language_tab::LanguageTab;
use crate::mcp_server_tab::McpServerTab;
use crate::mobile_devices_tab::MobileDevicesTab;
use crate::notifications_tab::NotificationsTab;
use crate::performance_tab::PerformanceTab;
use crate::privacy_tab::PrivacyTab;
use crate::shortcuts_tab::ShortcutsTab;
use crate::ssh_tab::SshTab;
use crate::task_tab::TaskTab;
use crate::terminal_tab::TerminalTab;
use crate::theme_tab::ThemeTab;
use crate::workflows_tab::WorkflowsTab;

/// Draws a tab. In the app `OpenParts::settings_tab` of `ui-stats-accounts` is this.
pub fn settings_tab(tab: SettingsTab, settings: SettingsTabContext) -> Element {
    let SettingsTabContext {
        config,
        global_config,
        agent_list,
        shells,
        fonts,
        project,
        navigate,
        save_design_guide,
        save_board_prompt,
        ..
    } = settings;
    match tab {
        SettingsTab::General => rsx! {
            GeneralTab {}
        },
        SettingsTab::Browser => rsx! {
            BrowserTab { config }
        },
        SettingsTab::Board => rsx! {
            BoardTab { global_config }
        },
        SettingsTab::Task => rsx! {
            TaskTab { global_config }
        },
        SettingsTab::Changes => rsx! {
            ChangesTab { global_config }
        },
        SettingsTab::Behavior => rsx! {
            BehaviorTab { global_config }
        },
        SettingsTab::BrowserAutomation => rsx! {
            BrowserAutomationTab { global_config }
        },
        SettingsTab::Developer => rsx! {
            DeveloperTab { global_config }
        },
        SettingsTab::Git => rsx! {
            GitTab { config }
        },
        SettingsTab::Language => rsx! {
            LanguageTab {}
        },
        SettingsTab::Performance => rsx! {
            PerformanceTab { global_config }
        },
        SettingsTab::Workflows => rsx! {
            WorkflowsTab { global_config }
        },
        SettingsTab::McpServer => rsx! {
            McpServerTab { global_config }
        },
        SettingsTab::Privacy => rsx! {
            PrivacyTab {}
        },
        SettingsTab::Agent => rsx! {
            AgentTab { config, global_config, agent_list }
        },
        SettingsTab::Theme => rsx! {
            ThemeTab { config }
        },
        SettingsTab::Terminal => rsx! {
            TerminalTab { config, global_config, shells, fonts }
        },
        SettingsTab::Hotkeys => rsx! {
            HotkeysTab { global_config }
        },
        SettingsTab::Notifications => rsx! {
            NotificationsTab { global_config }
        },
        SettingsTab::Artifacts => rsx! {
            ArtifactsTab { global_config, onsave_design_guide: save_design_guide }
        },
        SettingsTab::Shortcuts => rsx! {
            ShortcutsTab {}
        },
        // The panel draws this tab anew for another project.
        SettingsTab::BoardPrompts => rsx! {
            if let Some(project) = project {
                BoardPromptsTab { project_path: project.path.clone(), onchange: save_board_prompt }
            }
        },
        SettingsTab::Accounts => rsx! {
            AccountsTab { global_config }
        },
        SettingsTab::KnowledgeGraph => rsx! {
            KnowledgeGraphTab { global_config }
        },
        SettingsTab::Dictation => rsx! {
            DictationTab { global_config, onopen_hotkeys: move |()| navigate.call(SettingsTab::Hotkeys) }
        },
        SettingsTab::Mobile => rsx! {
            MobileDevicesTab { global_config }
        },
        SettingsTab::Ssh => rsx! {
            SshTab {}
        },
    }
}
