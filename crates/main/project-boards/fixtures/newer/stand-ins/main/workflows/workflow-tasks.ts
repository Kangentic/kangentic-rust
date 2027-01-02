// The plans for a board, from the step `tasks` of `record.ts`.
export function draftsPlannedOnBoard(_context: unknown, projectId: string, boardId: string): string[] {
  const { boardTasks } = globalThis as unknown as { boardTasks: { plans?: Record<string, string[]> } };
  return boardTasks.plans?.[`${projectId}/${boardId}`] ?? [];
}
