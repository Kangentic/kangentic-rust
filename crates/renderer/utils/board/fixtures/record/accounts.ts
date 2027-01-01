import * as names from '../../../../../../src/renderer/utils/agent-display-name';
import { constant, each } from './helpers';

const agents = [
  'claude', 'codex', 'gemini', 'aider', 'warp', 'copilot', 'opencode', 'qwen', 'kimi', 'droid', 'ollama', 'cursor', 'grok', 'antigravity', 'goose', 'kilo',
  '', null, undefined, 'mystery', 'Claude', 'x', 'über-agent', 'ßharp', '🚀rocket', 'constructor', 'ıstanbul',
];

export default {
  'agent-names': {
    call: (agent: string | null | undefined) => [names.agentDisplayName(agent), names.agentShortName(agent), names.agentInstallUrl(agent), names.agentLoginCommand(agent) ?? null],
    inputs: each(agents),
  },
  'recommended-agent-order': constant(names.RECOMMENDED_AGENT_ORDER),
};
