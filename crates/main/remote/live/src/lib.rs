//! What an SSH host asks of the sessions that run here: the relay of a terminal's output, and the sessions that stop and
//! come back when the program on the host is updated.

pub mod relay;
pub mod updates;
