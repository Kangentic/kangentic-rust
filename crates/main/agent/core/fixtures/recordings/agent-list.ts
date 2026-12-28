/** The list of agents as the original builds it for a host, and the names it gives to learned models. */
import { invalidateHostAgentList, listAgentsOnHost, nameLearnedModels } from '../../../../../../src/main/agent/agent-list';
import type { HostAgentProbe } from '../../../../../../src/main/remote/host-agent-probe';
import type { AgentDetectionInfo } from '../../../../../../src/shared/types';

const MISSING: HostAgentProbe = { status: 'missing', version: null, detail: null };

/** The keys of an entry in the order of the alphabet: the original's own order says nothing. */
function sorted(entry: AgentDetectionInfo): Record<string, unknown> {
  const members = Object.entries(entry).filter(([, value]) => value !== undefined);
  return Object.fromEntries(members.sort(([left], [right]) => (left < right ? -1 : 1)));
}

const entry = (name: string, capabilities?: AgentDetectionInfo['capabilities']) => ({
  name, displayName: name, found: true, path: `/opt/${name}`, version: '1.0.0', permissions: [], defaultPermission: 'default',
  ...(capabilities ? { capabilities } : {}),
}) as AgentDetectionInfo;

export const recordings = {
  'agent-list-host': {
    call: async (probes: Record<string, HostAgentProbe>) => {
      invalidateHostAgentList('host-a');
      const list = await listAgentsOnHost('host-a', async (cliName) => probes[cliName] ?? MISSING);
      return list.map(sorted);
    },
    inputs: [
      [{}],
      [{
        claude: { status: 'found', version: '2.1.80', detail: null },
        codex: { status: 'unknown', version: null, detail: 'Host Lab is not connected' },
        agy: { status: 'found', version: null, detail: '' },
        gemini: { status: 'found', version: '0.64.0', detail: 'a warning' },
        'cursor-agent': { status: 'missing', version: null, detail: 'spawn cursor-agent ENOENT' },
      }],
    ],
  },
  'agent-list-learned-models': {
    call: (agents: AgentDetectionInfo[], learned?: Record<string, string[]>) => nameLearnedModels(agents, learned),
    inputs: [
      [[entry('claude', { models: ['claude-opus-5-5'] })]],
      [[entry('claude', { models: ['claude-opus-5-5'] })], {}],
      [[entry('claude', { models: ['claude-opus-5-5'] })], { claude: [] }],
      [
        [entry('claude', { models: ['claude-opus-5-5'], modelDisplayNames: { 'claude-opus-5-5': 'Opus' } }), entry('gemini', { models: [] })],
        { claude: ['claude-opus-4-1-20250805', 'claude-opus-5-5', 'claude-haiku-4-5'], gemini: ['gemini-3-pro-preview'] },
      ],
      [[entry('claude', { modelDisplayNames: { 'claude-opus-5-5': '' } })], { claude: ['claude-haiku-4-5', 'claude-opus-5-5'] }],
      [[entry('claude', { models: [] })], { claude: ['gateway-model', ''] }],
      [[entry('claude')], { claude: ['claude-opus-5-5'] }],
      [[entry('aider', { models: [] })], { aider: ['gpt-5.5'] }],
      [[entry('nobody', { models: [] })], { nobody: ['claude-opus-5-5'] }],
      [
        ['copilot', 'opencode', 'kilo'].map((name) => entry(name, { models: [] })),
        Object.fromEntries(['copilot', 'opencode', 'kilo'].map(
          (name) => [name, ['gpt-5.5-codex', 'anthropic/claude-sonnet-5-5', 'grok-5-fast', 'kimi-k3']],
        )),
      ],
    ],
  },
};
