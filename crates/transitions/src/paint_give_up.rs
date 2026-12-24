//! How long a message waits for an agent that never draws its screen.

use std::time::Duration;

pub const PAINT_GIVE_UP: Duration = Duration::from_secs(120);
