// Whether a workflow's agent may read a project, from the recorded world.
export const requestWorkflowAgentProjectAccess = (_context: unknown, home: string, workflowId: string, projectId: string) => globalThis.recordedCalls.flow('access', home, workflowId, projectId);

// Other modules name these as they load, and no command that is recorded asks for one.
export const [restartWorkflowAgentOn, endWorkflowAgentsOfProject, endWorkflowAgent, workflowAgentSummary] = [] as undefined[];
