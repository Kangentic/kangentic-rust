// The workflow of a task, from the step `tasks` of `record.ts`.
export function workflowOfTask(task: { id: string }): unknown {
  const { boardTasks } = globalThis as unknown as { boardTasks: { workflows?: Record<string, [string, string, string] | null> } };
  const workflow = boardTasks.workflows?.[task.id];
  if (workflow === null) throw new Error('The workflow cannot be read.');
  return workflow && { id: workflow[0], title: workflow[1], state: workflow[2] };
}
