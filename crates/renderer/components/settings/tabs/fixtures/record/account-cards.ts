/** Which accounts of an agent have a card of their own, and what a card offers. */
import type { AgentAccount, AgentAccountOrderMode, AgentAccountsCard } from '../../../../../../../src/shared/agent/agent-accounts';
import * as cards from '../../../../../../../src/renderer/utils/account-cards';
import { each, pairs } from '../../../../../utils/board/fixtures/record/helpers';

function account(id: string, overrides: Partial<AgentAccount> = {}): AgentAccount {
  return {
    id, agent: 'agent', kind: 'default', folderPath: null, keyFilePath: null, keyNames: [], email: null, orgId: null, plan: null,
    status: 'ok', position: 1, historyPrivate: false, lastUsage: null, lastUsageAt: null, absentWindowIds: [], refusedAt: null, refusalText: null, createdAt: '2026-01-01T00:00:00.000Z',
    ...overrides,
  };
}
function card(agent: string, overrides: Partial<AgentAccountsCard> = {}): AgentAccountsCard {
  return {
    agent, kind: 'key-file', accounts: [account(`${agent}-own`)], activeAccountId: null, reportsUsage: false, usageWindows: [],
    signInIsInteractive: false, switchMovesSessions: true, overrides: [], unsupportedTarget: false,
    ...overrides,
  };
}
const own = account('own');
const folder = account('work', { kind: 'folder' });
const all: AgentAccountsCard[] = [
  card('cursor'),
  card('none', { accounts: [] }),
  card('none-usage', { accounts: [], reportsUsage: true }),
  card('droid', { accounts: [own, account('key', { kind: 'key-file' })] }),
  card('droid-three', { accounts: [own, account('key-1', { kind: 'key-file' }), account('key-2', { kind: 'key-file' })] }),
  // Two rows with one id leave together.
  card('same-id', { accounts: [own, folder, own] }),
  card('claude', { kind: 'folder', reportsUsage: true, accounts: [own, folder] }),
  card('claude-one', { kind: 'folder', reportsUsage: true, accounts: [own] }),
  card('aider', { overrides: [{ variable: 'OPENAI_API_KEY', source: 'environment' }] }),
  card('aider-two', { accounts: [own, folder], overrides: [{ variable: 'OPENAI_API_KEY', source: 'environment' }] }),
  card('gemini', { kind: 'folder', unsupportedTarget: true }),
  card('gemini-two', { kind: 'folder', accounts: [own, folder], unsupportedTarget: true }),
];

export const accountCards = {
  'has-own-accounts-card': { call: cards.hasOwnAccountsCard, inputs: each(all) },
  'is-own-login-removable': { call: cards.isOwnLoginRemovable, inputs: [...pairs(all, [own, folder]), [all[3], account('other')]] },
  'partition-account-cards': {
    call: (list: AgentAccountsCard[]) => {
      const parts = cards.partitionAccountCards(list);
      return [parts.own.map((entry) => entry.agent), parts.more.map((entry) => entry.agent)];
    },
    inputs: [[all], [[]], [[...all].reverse()]],
  },
  'account-switching-cards': { call: (list: AgentAccountsCard[]) => cards.accountSwitchingCards(list).map((entry) => entry.agent), inputs: [[all], [[]]] },
  'is-account-order-editable': { call: cards.isAccountOrderEditable, inputs: pairs(all, ['automatic', 'manual', 'later'] as AgentAccountOrderMode[]) },
};
