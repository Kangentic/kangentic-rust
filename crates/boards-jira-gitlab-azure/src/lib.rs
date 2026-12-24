//! Importing issues from Asana, Azure DevOps, Bitbucket, GitLab and Jira.
//!
//! Each module is one board: its adapter, its `URL_PARSER`, and the connection its dialog asks. What every
//! board shares, and what the app hands in, is `kangentic-boards-github-linear`.

mod answer;
pub mod asana;
pub mod azure_devops;
pub mod bitbucket;
mod downloads;
pub mod gitlab;
pub mod jira;
mod js;
mod programs;
mod secret_file;
mod service;
mod site_accounts;
mod site_service;
#[cfg(test)]
mod testing;

pub use programs::Programs;
pub use service::is_sign_in_refused;
pub use site_accounts::{SiteAccount, SiteAccounts, credential_for_url, host_name_of};
pub use site_service::{SiteAnswer, SiteService};
