// The real one loads every agent, and some of those read the disk while they load.
interface Named { name: string; sessionType: string; displayName: string }

const CLAUDE: Named = { name: 'claude', sessionType: 'claude_agent', displayName: 'Claude Code' };
let agents: Named[] = [CLAUDE];

/** The agents of a recording that needs more than a name. */
export function useAgents(next: Named[] | null): void {
  agents = next ?? [CLAUDE];
}

export const agentRegistry = {
  getBySessionType: (sessionType: string) => agents.find((agent) => agent.sessionType === sessionType),
  get: (name: string) => agents.find((agent) => agent.name === name),
  list: () => agents.map((agent) => agent.name),
};
