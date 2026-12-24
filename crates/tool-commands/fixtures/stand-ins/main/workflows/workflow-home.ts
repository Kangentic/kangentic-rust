// Whether a task is in a workflow, from the recorded world.
export const isInWorkflow = (task: { id: string }) => globalThis.recordedCalls.isInWorkflow(task);

// Other modules name these as they load, and no command that is recorded asks for one.
export const [workflowOfTask, taskWorkflowState, isTaskWorkflowPaused, isTaskHeldByWorkflowPause, isRunningWorkflowStepTask] = [] as undefined[];
