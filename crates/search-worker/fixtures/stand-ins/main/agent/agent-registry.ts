// The real one loads every agent, and some of those read the disk while they load.
export const agentRegistry = {
  getBySessionType(sessionType: string) {
    return sessionType === 'claude_agent' ? { displayName: 'Claude Code' } : undefined;
  },
};
