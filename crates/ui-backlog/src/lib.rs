//! The backlog and what it is filled from, and the issues a task is linked to.
//!
//! A component has its original's name and stands in a module named after the original's file. These have no
//! original:
//!
//! - [`asking`] asks the core for something that goes on when the screen that asked is gone.
//! - [`core_shell`] opens a link or a file through the core.
//! - [`hex_color_picker`] stands in for `react-colorful`.
//! - [`import_dialog::rows_in_view`] and [`keyed_rows`] say which rows of a long list are drawn.
//! - [`linear`] is what the crate with the Linear screens hands over.
//! - `manage_labels::parts` is what the menus for labels and for priorities have in common.
//! - [`messages`] names what these screens ask the core.
//! - [`page_text`] measures a text as the page draws it.
//! - [`rich`] draws a text with bright words in it.
//! - [`stores`] holds the stores these screens use.
//! - [`connect::server_connect`] is what the dialogs for GitLab and for Bitbucket have in common.
//!
//! The settings take [`manage_labels::color_picker_popover`], and the dialog for boards
//! [`hex_color_picker::HexColorPicker`].
//!
//! What a task's window takes from here:
//!
//! - [`issue_links::issues_field::IssuesField`] tells an [`issue_links::issue_link_draft::IssueLinkEdit`], not the
//!   new changes, because a lookup can end after another edit. Apply it to the changes as they are then.
//! - [`issue_links::pending_issue_lookups::pending_issue_lookup`] is the lookup a save has to wait for.
//! - [`connect::use_browser_sign_in::use_browser_sign_in`] and [`connect::connect_parts`] are what the dialogs
//!   that connect a tracker are made of. Their properties are [`import_providers::ProviderSetupDialogProps`], and
//!   those of a list of teams or boards [`import_providers::SourcePickerProps`].

pub mod asana;
pub mod asking;
pub mod backlog_bulk_toolbar;
pub mod backlog_context_menu;
pub mod backlog_dialogs;
pub mod backlog_view;
pub mod bitbucket;
pub mod connect;
pub mod core_shell;
pub mod github_icon;
pub mod gitlab;
pub mod hex_color_picker;
pub mod import_dialog;
pub mod import_popover;
pub mod import_providers;
pub mod import_source_form;
pub mod import_source_label;
pub mod import_submenu;
pub mod issue_links;
pub mod jira;
pub mod keyed_rows;
pub mod linear;
pub mod manage_labels;
pub mod messages;
pub mod new_backlog_task_dialog;
pub mod page_text;
pub mod promote_popover;
pub mod rich;
pub mod stores;
pub mod trello;
pub mod view;
