// What a workflow lets an agent do, from the recorded world.
export const taskHoldRefusal = (task: { id: string }) => globalThis.recordedCalls.holdRefusal(task);
export const checkWorkflowMoveForAgent = (projectId: string, task: { id: string }, toSwimlaneId: string, moverIsTaskAgent: boolean) => globalThis.recordedCalls.moveRefusal(projectId, task, toSwimlaneId, moverIsTaskAgent);

// Other modules name these as they load, and no command that is recorded asks for one.
export const [checkWorkflowMove, isReopenMove, workflowTitleOf, readTaskForWorkflowPrecheck, isWorkflowTaskStopped] = [] as undefined[];
