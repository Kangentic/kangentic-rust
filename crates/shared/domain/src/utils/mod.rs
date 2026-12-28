//! Quoting for each shell, and names for branches and folders.

mod shell_quote;
mod slugify;

pub use shell_quote::{
    POWERSHELL_CURLY_DOUBLE_QUOTES, escape_for_double_quoted_shell, escape_for_powershell_single_quoted,
    escape_percent_for_cmd, is_bare_shell_token, is_cmd_shell, is_fish_shell, is_nushell_shell,
    is_powershell_shell, is_unix_like_shell, quote_cmd_executable, quote_for_fish, quote_for_nushell,
    sanitize_for_pty, shell_program_name,
};
pub use slugify::{SLUG_LENGTH, compute_auto_branch_name, has_auto_branch_shape, slugify};
