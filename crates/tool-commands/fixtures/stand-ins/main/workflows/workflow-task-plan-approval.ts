// Sets the plan approval of a task in the recorded world. `kangentic-workflow-core` has the original's own checks.
export const setTaskPlanApproval = (_context: unknown, homeProjectId: string, workflowId: string, task: { projectId: string; taskId: string }, value: 'automatic' | 'manual' | null) => globalThis.recordedCalls.setPlanApproval(homeProjectId, workflowId, task, value);
