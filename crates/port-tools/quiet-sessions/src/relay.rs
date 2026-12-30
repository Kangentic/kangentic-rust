//! The way to the tools from inside WSL, which no quiet session takes.

use futures_util::future::LocalBoxFuture;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_pty_lifecycle::readers::wsl_mcp_relay::{RelayAnswer, RelayHttp, RelayPost};

pub struct NoRelay;

impl RelayHttp for NoRelay {
    fn post(&self, post: RelayPost) -> LocalBoxFuture<'static, Result<RelayAnswer, Caught>> {
        unreachable!("{} was called by a quiet session manager", post.url)
    }
}
