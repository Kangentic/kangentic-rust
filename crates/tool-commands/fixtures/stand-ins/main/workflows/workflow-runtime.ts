// There is no running app. The recorded world says whether there would be.
export const requireWorkflowRuntimeContext = () => { globalThis.recordedCalls.ready(); return null; };

// Other modules name these as they load, and no command that is recorded asks for one.
export const [setWorkflowRuntimeContext, workflowRuntimeContext] = [] as undefined[];
