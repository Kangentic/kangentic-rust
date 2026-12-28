import which from 'which';
import { AgentCliNotFoundError, agentCliNotFoundMessage } from '../../../../../../src/main/agent/shared/agent-cli-not-found';
import * as store from '../../../../../../src/main/agent/shared/agent-probe-store';
import { isUserConfigurationError } from '../../../../../../src/shared/error-reporting/user-configuration-error';

const STORE = 'C:\\config\\agent-probe-cache.json';

const programs = Object.fromEntries([
  'C:/here/claude.exe', 'C:/one/claude.cmd', 'C:/one/claude', 'C:/one/claude.CMD', 'C:/two/claude.EXE', 'C:/two/a.b', 'C:/two/a.b.exe', 'C:/two/noext', 'C:/two/script.ps1', 'C:/with space/claude.bat', 'C:/two/folder.exe/inside', 'C:/up/x.com',
].map((path) => [path, 'x']));
const EXTENSIONS = '.COM;.EXE;.BAT;.CMD';
const searches: [string, string | null, string | null][] = [
  ['claude', 'C:\\one;C:\\two', EXTENSIONS], ['claude', 'C:\\two;C:\\one;C:\\one', EXTENSIONS], ['claude', '', EXTENSIONS], ['claude', '"C:\\with space";C:\\two\\', EXTENSIONS], ['claude', ';C:\\one;;', EXTENSIONS],
  ['claude.cmd', 'C:\\one', EXTENSIONS], ['a.b', 'C:\\two', EXTENSIONS], ['a.b', 'C:\\two', `;${EXTENSIONS}`], ['noext', 'C:\\two', EXTENSIONS], ['noext', 'C:\\two', `${EXTENSIONS};`], ['script', 'C:\\two', '.PS1'], ['script.ps1', 'C:\\two', EXTENSIONS],
  ['folder', 'C:\\two', EXTENSIONS], ['missing', 'C:\\two', EXTENSIONS], ['claude', 'C:\\one', ''], ['x', 'C:\\up', ''], ['C:\\one\\claude', 'C:\\two', EXTENSIONS], ['C:/two/claude.exe', '', EXTENSIONS], ['claude', 'C:/one/', EXTENSIONS], ['claude', '"', EXTENSIONS], ['claude', '""', EXTENSIONS],
];

const identity = { realPath: 'C:\\a.exe', device: '1', inode: '2', size: '3', modifiedAtNs: '4' };
const probe = { detector: 'cli', args: '--version', path: 'C:\\a.exe', files: [identity], outcome: { ok: true, version: '1.0' }, probedAt: '2026-11-23T00:00:00.000Z' };
const entry = { agent: 'cli', path: 'C:\\a.exe', version: '1.0', readAt: '2026-11-23T00:00:00.000Z' };
const probes: unknown[] = [
  probe, null, 'text', [], { ...probe, detector: 1 }, { ...probe, args: null }, { ...probe, path: undefined }, { ...probe, probedAt: 5 }, { ...probe, files: {} }, { ...probe, files: [] }, { ...probe, files: [{ ...identity, inode: 2 }] }, { ...probe, files: [{ ...identity, more: 1 }], more: 2 }, { ...probe, files: [identity, null] },
  { ...probe, outcome: { ok: true, version: '' } }, { ...probe, outcome: { ok: true } }, { ...probe, outcome: { ok: false, detail: '' } }, { ...probe, outcome: { ok: false, version: '1' } }, { ...probe, outcome: { ok: 1, version: '1' } }, { ...probe, outcome: { ok: false, detail: 'no', version: 'x' } }, { ...probe, outcome: [] },
];
const capabilities: unknown[] = [
  {}, null, [], 'x', { supportsModelOverride: true, models: ['a'], modelDisplayNames: { a: 'A' } }, { supportsModelOverride: 'yes' }, { supportsModelOverride: null }, { models: null }, { models: 'x' }, { models: [1] }, { models: [] }, { modelDisplayNames: [] }, { modelDisplayNames: { a: 7 } }, { modelDisplayNames: null },
  { effortLevels: ['low'] }, { effortLevels: null }, { effortLevels: [null] }, { effortLevelsByModel: { a: ['low'] } }, { effortLevelsByModel: { a: 'low' } }, { effortLevelsByModel: null }, { sessionEffortFollowsModel: false }, { sessionEffortFollowsModel: null }, { sessionEffortFollowsModel: 0 },
  { modelAliases: [{ id: 'fast' }] }, { modelAliases: [{ id: 'fast', resolvesTo: 'a' }] }, { modelAliases: [{ id: 'fast', resolvesTo: null }] }, { modelAliases: [{ resolvesTo: 'a' }] }, { modelAliases: null }, { modelAliases: {} }, { modelAliases: ['fast'] },
  { permissions: [{ mode: 'auto', label: 'Auto' }] }, { permissions: [{ mode: 'everything', label: 'x' }] }, { permissions: [{ mode: 'auto' }] }, { permissions: null }, { permissions: [] },
];
const inventory: unknown[] = [
  entry, null, { ...entry, agent: 1 }, { ...entry, path: null }, { ...entry, readAt: undefined }, { ...entry, version: null }, { ...entry, version: undefined }, { ...entry, version: 7 }, { ...entry, authenticated: true }, { ...entry, authenticated: null }, { ...entry, authenticated: 'yes' },
  ...capabilities.map((value) => ({ ...entry, capabilities: value })),
];
// What an entry holds whose error text was cut inside an emoji. Nobody asks for it, and the others still count.
const cut = { ...probe, detector: 'cut', outcome: { ok: false, detail: 'no \ud83d' } };
const saved = (value: unknown) => (typeof value === 'string' ? value : JSON.stringify(value));
const storeOf = (saveds: unknown[]) => saveds.map((value) => [saved(value)]);
const same = { detector: 'cli', args: '--version', path: 'c:\\A.EXE' };

export const recordings = {
  'which-win32': {
    platform: 'win32' as const,
    files: () => programs,
    call: (command: string, path: string | null, pathExt: string | null) => {
      const cwd = process.cwd;
      process.cwd = () => 'C:\\here';
      return which(command, { all: true, nothrow: true, path: path ?? undefined, pathExt: pathExt ?? undefined }).finally(() => (process.cwd = cwd));
    },
    inputs: searches,
  },
  'cli-not-found': {
    call: (agent: string, name: string) => {
      const error = new AgentCliNotFoundError(agent, name);
      return [agentCliNotFoundMessage(name), error.message, error.name, error.agentName, error.displayName, isUserConfigurationError(error)];
    },
    inputs: [['claude', 'Claude Code'], ['x', '']],
  },
  'probe-store-read': {
    platform: 'win32' as const,
    files: (text: string) => ({ [STORE.replaceAll('\\', '/')]: text }),
    call: async () => {
      store.resetAgentProbeStoreForTests();
      store.enableAgentProbeStore(STORE);
      return [
        await store.rememberedProbe(same), await store.rememberedProbe({ ...same, detector: 'other' }),
        await store.rememberedInventory({ agent: 'cli', path: 'c:\\A.EXE', version: '1.0' }), await store.rememberedInventory({ agent: 'cli', path: 'C:\\a.exe', version: null }),
      ];
    },
    inputs: storeOf([
      '', '{ not json', 'null', '[]', '1', { schema: 1 }, { schema: 2, probes: [probe] }, { schema: '1', probes: [probe] }, { schema: 1.0, probes: probe }, { schema: 1, probes: [probe, { ...probe, outcome: { ok: true, version: '2.0' } }] },
      { schema: 1, probes: [{ ...probe, detector: 'broken', files: 1 }, { ...probe, detector: 'other' }, probe], inventory: [entry, { ...entry, version: null }] },
      { schema: 1, probes: [cut, probe], inventory: [entry] },
      ...probes.map((value) => ({ schema: 1, probes: [value] })), ...inventory.map((value) => ({ schema: 1, inventory: [value] })),
    ]),
  },
  'probe-store-write': {
    platform: 'win32' as const,
    files: (text: string | null) => (text === null ? {} : { [STORE.replaceAll('\\', '/')]: text }),
    call: async (_text: string | null, newProbes: store.RememberedProbe[], entries: store.RememberedInventory[]) => {
      store.resetAgentProbeStoreForTests();
      store.enableAgentProbeStore(STORE);
      newProbes.forEach(store.recordProbe);
      entries.forEach(store.recordInventory);
      await store.flushAgentProbeStoreForTests();
    },
    inputs: [
      [null, [], []], [null, [probe], [{ agent: 'cli', path: entry.path, version: '1.0', authenticated: null, capabilities: { models: ['a'] }, readAt: entry.readAt }]],
      [saved({ schema: 1, probes: [probe, { ...probe, detector: 'old' }], inventory: [entry] }), [{ ...probe, path: 'c:\\a.EXE', outcome: { ok: false, detail: 'new' } }], [{ ...entry, version: '2.0' }]],
      [saved({ schema: 1, inventory: [{ ...entry, more: 1, capabilities: { models: ['a'], later: { b: 1 }, effortLevels: [] }, authenticated: true }] }), [probe], []],
      [null, [probe, { ...probe, detector: 'b' }, probe], [entry, { ...entry, agent: 'b' }, { ...entry, path: 'c:\\A.exe', version: null }]],
      [null, Array.from({ length: 402 }, (_, index) => ({ ...probe, detector: `d${index}`, files: [] })), Array.from({ length: 101 }, (_, index) => ({ ...entry, agent: `a${index}` }))],
    ],
  },
};
