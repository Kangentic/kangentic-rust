// Whether an agent can judge the steps. 0.74.0 does not ask. Only a world with an answer writes the question down.
export const describeAutomationAgentForReply = async (_context: unknown, projectIds: readonly string[]): Promise<string> =>
  (globalThis.recordedWorld.flow?.['automation-agent'] === undefined ? '' : (globalThis.recordedCalls.flow('automation-agent', projectIds) as string));
