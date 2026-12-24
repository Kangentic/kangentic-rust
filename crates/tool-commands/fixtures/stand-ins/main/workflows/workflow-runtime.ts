// The recorded world has no running app.
export const requireWorkflowRuntimeContext = () => null;

// Other modules name these as they load, and no command that is recorded asks for one.
export const [setWorkflowRuntimeContext, workflowRuntimeContext] = [] as undefined[];
