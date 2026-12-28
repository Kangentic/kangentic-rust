// The Knowledge Graph and Accounts tabs.
import type { AgentAccount, AgentAccountsCard } from '../../../../../../../src/shared/agent/agent-accounts';
import type { RateLimitWindow } from '../../../../../../../src/shared/types';
import { AGENTS, CODEX, DROID, OPENCODE } from './agents';
import type { TabState } from './state';

/** The moment of the recordings and the walks, in seconds. */
const NOW = Date.parse('2026-11-02T09:05:00.000Z') / 1000;
const HOUR = 3600;
const DAY = 24 * HOUR;
const FIVE_HOUR = { id: 'five-hour', label: '5h session', iconKind: 'session' as const, windowDurationSeconds: 5 * HOUR };
const SEVEN_DAY = { id: 'seven-day', label: '7d weekly', iconKind: 'period' as const, windowDurationSeconds: 7 * DAY };
/** Within a day, so that no text has a date in it, which would depend on the time zone. */
const used = (shape: typeof FIVE_HOUR | typeof SEVEN_DAY, usedPercentage: number, resetsIn: number): RateLimitWindow => ({ ...shape, usedPercentage, resetsAt: NOW + resetsIn });

export const account = (agent: string, id: string, more: Partial<AgentAccount> = {}): AgentAccount => ({
  id, agent, kind: 'folder', folderPath: `C:\\Users\\dev\\accounts\\${id}`, keyFilePath: null, keyNames: [], email: `${id}@example.com`, orgId: null, plan: 'Max', status: 'ok',
  position: 1, historyPrivate: false, lastUsage: null, lastUsageAt: null, absentWindowIds: [], refusedAt: null, refusalText: null, createdAt: '2026-05-01T08:00:00.000Z', ...more,
});
export const card = (agent: string, accounts: AgentAccount[], more: Partial<AgentAccountsCard> = {}): AgentAccountsCard => ({
  agent, kind: 'folder', accounts, activeAccountId: accounts[0]?.id ?? null, reportsUsage: true, usageWindows: [FIVE_HOUR, SEVEN_DAY], signInIsInteractive: false,
  switchMovesSessions: true, overrides: [], unsupportedTarget: false, ...more,
});

export const ONE = account('claude', 'one', { kind: 'default', folderPath: null, lastUsage: [used(FIVE_HOUR, 81, 2 * HOUR + 600), used(SEVEN_DAY, 64, 22 * HOUR)] });
export const TWO = account('claude', 'two', { plan: 'Pro', lastUsage: [used(SEVEN_DAY, 100, 20 * HOUR)] });
const THREE = account('claude', 'three', { status: 'signed-out' });
export const REFUSED = account('claude', 'four', { status: 'no-subscription', refusedAt: '2026-11-01T08:00:00.000Z', refusalText: 'Your plan has ended.' });
export const CLAUDE_CARD = card('claude', [ONE, TWO, THREE]);
const key = (id: string, name: string) => account('codex', id, { kind: 'key-file', folderPath: null, keyFilePath: `C:\\Users\\dev\\keys\\${name}.env`, keyNames: ['FIRST_KEY', 'SECOND_KEY'], email: null, plan: null });
export const KEY_CARD = card('codex', [account('codex', 'own', { kind: 'default', folderPath: null, email: null, plan: null }), key('work', 'work')], { kind: 'key-file', reportsUsage: false, usageWindows: [], switchMovesSessions: false });
/** Agents with nothing of their own to show. */
export const PLAIN = [card('droid', [account('droid', 'droid-own', { kind: 'default', folderPath: null, email: null, plan: null })], { reportsUsage: false, usageWindows: [] }), card('gemini', [], { activeAccountId: null, reportsUsage: false, usageWindows: [] })];

export const accounts = (cards: AgentAccountsCard[], more: object = {}): TabState => ({ agents: AGENTS, accounts: { cards, loaded: true, checked: true, ...more } });
export const MANUAL = { agent: { accounts: { orderMode: 'manual' } } };
const graph = (knowledgeGraph: object, more: TabState = {}): TabState => ({ agents: AGENTS, global: { knowledgeGraph }, ...more });
export const ANSWERING = graph({ enabled: true, agent: 'claude', model: 'claude-opus-5-5' });
export const INTEL_MAC = { platform: 'darwin', arch: 'x64' };

export const accountTabs: [string, TabState][] = [
  ['knowledgeGraph', {}],
  ['knowledgeGraph', graph({ enabled: true })],
  ['knowledgeGraph', ANSWERING],
  ['knowledgeGraph', graph({ enabled: true, agent: 'claude' })],
  ['knowledgeGraph', graph({ enabled: true, localModel: 'bge-small', acceleration: 'cpu', taskSummaries: false, sourceCode: false })],
  ['knowledgeGraph', graph({ enabled: true, localModel: 'bge-large' })],
  ['knowledgeGraph', graph({ enabled: true, indexingEnabled: false })],
  ['knowledgeGraph', { agents: [OPENCODE], global: { knowledgeGraph: { enabled: true, agent: 'claude' } } }],
  ['knowledgeGraph', { agents: [CODEX, DROID], global: { knowledgeGraph: { enabled: true, agent: 'codex' } } }],
  ['knowledgeGraph', graph({ enabled: true }, INTEL_MAC)],
  ['knowledgeGraph', graph({ enabled: true }, { platform: 'darwin', arch: 'arm64' })],
  ['accounts', {}],
  ['accounts', accounts([], { checked: false })],
  ['accounts', accounts([])],
  ['accounts', accounts([CLAUDE_CARD])],
  ['accounts', { ...accounts([CLAUDE_CARD, KEY_CARD, ...PLAIN]), global: MANUAL }],
  ['accounts', accounts([card('claude', [ONE])], { usageReads: 1 })],
  ['accounts', accounts([CLAUDE_CARD, KEY_CARD], { usageReads: 2, checkingAccountIds: ['four'] })],
  ['accounts', accounts([card('claude', [REFUSED, TWO], { activeAccountId: 'two' })])],
  ['accounts', accounts([card('claude', [REFUSED, TWO], { activeAccountId: 'two' })], { checkingAccountIds: ['four'] })],
  ['accounts', accounts([KEY_CARD])],
  ['accounts', accounts(PLAIN)],
  ['accounts', accounts([card('claude', [ONE], { unsupportedTarget: true })])],
  ['accounts', accounts([{ ...CLAUDE_CARD, overrides: [{ variable: 'FIRST_KEY', source: 'environment' }, { variable: 'SECOND_KEY', source: 'environment' }] }])],
  ['accounts', { ...accounts([CLAUDE_CARD, card('codex', [account('codex', 'five'), account('codex', 'six')]), card('gemini', [account('gemini', 'seven'), account('gemini', 'eight')])]), global: { agent: { accounts: { autoSwitchAtLimit: false } } } }],
  ['accounts', accounts([CLAUDE_CARD, card('codex', [account('codex', 'five'), account('codex', 'six')])])],
];
