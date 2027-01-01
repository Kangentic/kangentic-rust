const STATES: Record<string, string> = { 'task-1': 'working', 'task-asks': 'asking', 'task-waits': 'waiting' };
export const useDesignerState = (projectId: string, taskId: string) => (projectId === 'p1' ? (STATES[taskId] ?? null) : null);
