// The numbers of a workflow, from the recorded world. `kangentic-workflow-core` has the original's own.
export const summarizeWorkflow = (_context: unknown, _home: string, workflow: { id: string }) => {
  globalThis.recordedCalls.flow('summarize');
  return { workflow, inProgressCount: 0, pausedTasks: [], ...globalThis.recordedWorld.flow?.summary?.[workflow.id] };
};

// Other modules name these as they load, and no command that is recorded asks for one.
export const [listWorkflowSummaries, listAllWorkflowSummaries, readWorkflowDetail, listWorkflowSupersessions] = [] as undefined[];
