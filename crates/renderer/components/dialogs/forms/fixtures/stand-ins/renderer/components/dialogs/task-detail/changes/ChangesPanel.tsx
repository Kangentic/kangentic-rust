// Another crate has the panel. Here it draws what it is given, as `tests/shared/mod.rs` does.
export function ChangesPanel({ task, ...given }: { task: { id: string } }) {
  return JSON.stringify({ taskId: task.id, ...given });
}
