//! `accounts.ts`: the keys a Qwen account may be. The adapter does not offer them yet, as in the original.

use kangentic_agent_launch::accounts::{AccountSupportBase, KeyFileAccountSupport};

const KEY_VARIABLES: [&str; 18] = [
    "OPENAI_API_KEY",
    "ANTHROPIC_API_KEY",
    "GEMINI_API_KEY",
    "GOOGLE_API_KEY",
    "DASHSCOPE_API_KEY",
    "BAILIAN_CODING_PLAN_API_KEY",
    "BAILIAN_TOKEN_PLAN_API_KEY",
    "QWENCLOUD_API_KEY",
    "QWENCLOUD_TOKEN_PLAN_API_KEY",
    "OPENROUTER_API_KEY",
    "REQUESTY_API_KEY",
    "DEEPSEEK_API_KEY",
    "XAI_API_KEY",
    "MINIMAX_API_KEY",
    "ZAI_API_KEY",
    "MODELSCOPE_API_KEY",
    "IDEALAB_API_KEY",
    "QWEN_CUSTOM_API_KEY_*",
];

/// `QWEN_ACCOUNT_SUPPORT`
#[must_use]
pub fn account_support() -> KeyFileAccountSupport {
    KeyFileAccountSupport {
        base: AccountSupportBase::default(),
        key_env_vars: KEY_VARIABLES.map(str::to_owned).into(),
        env_file_var: None,
    }
}
