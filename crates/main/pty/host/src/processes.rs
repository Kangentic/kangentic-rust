//! What runs under a terminal's shell, and what stays when that shell ends.

pub mod agent_presence;
pub mod dead_root_orphans;
pub mod exited_root_wait;
pub mod process_table;
#[cfg(test)]
pub(crate) mod testing;
pub mod tree_probe;

use std::collections::{HashMap, HashSet};

/// The rows of a list by the process that started them. A row that names itself is left out.
fn by_parent<Row>(
    rows: &[Row],
    pid_and_parent: impl Fn(&Row) -> (u32, u32),
) -> HashMap<u32, Vec<&Row>> {
    let mut children: HashMap<u32, Vec<&Row>> = HashMap::new();
    for row in rows {
        let (pid, parent) = pid_and_parent(row);
        if pid != parent {
            children.entry(parent).or_default().push(row);
        }
    }
    children
}

/// Pids a search or a wait never touches: the app's own, and those of open terminals.
pub type ProtectedPids = HashSet<u32>;
