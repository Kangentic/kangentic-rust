// An account's row in its states, and the dialog a sign-in runs in. `examples/original/settings.tsx` shows them in a browser.
import { DndContext } from '@dnd-kit/core';
import { SortableContext } from '@dnd-kit/sortable';
import type { ReactElement } from 'react';
import { AccountLoginDialog } from '../../../../../../../src/renderer/components/settings/accounts/AccountLoginDialog';
import { AccountRow, AccountRowOverlay } from '../../../../../../../src/renderer/components/settings/accounts/AccountRow';
import type { AccountRowProps } from '../../../../../../../src/renderer/components/settings/accounts/AccountRow';
import { AccountRowSkeleton } from '../../../../../../../src/renderer/components/settings/accounts/AccountRowSkeleton';
import * as layout from '../../../../../../../src/renderer/components/settings/accounts/account-row-layout';
import { useAccountsStore } from '../../../../../../../src/renderer/stores/accounts-store';
import type { AccountLoginInFlight } from '../../../../../../../src/renderer/stores/accounts-store';
import { DND_ACCESSIBILITY } from '../../../../../../../src/renderer/utils/dnd-accessibility';
import type { AgentAccount, AgentAccountLoginEnded, AgentAccountsCard, AgentAccountStatus, AgentUsageWindowShape } from '../../../../../../../src/shared/agent/agent-accounts';
import type { RateLimitWindow } from '../../../../../../../src/shared/types';

const NOW = Date.UTC(2026, 5, 9, 12);
/** The clock of the recorder. A date of this year is drawn without its year. */
const TODAY = new Date(NOW).toISOString();
const MINUTE = 60_000;
const HOUR = 60 * MINUTE;
const DAY = 24 * HOUR;
const nothing = () => {};

const shapes: AgentUsageWindowShape[] = [
  { id: 'five', label: '5h', iconKind: 'session', windowDurationSeconds: 5 * 3600 },
  { id: 'week', label: '7d', iconKind: 'period', windowDurationSeconds: 7 * 24 * 3600 },
];
const used = (index: number, usedPercentage: number, resetsInMs: number | null): RateLimitWindow => ({
  ...shapes[index], usedPercentage, resetsAt: resetsInMs === null ? 0 : (NOW + resetsInMs) / 1000,
});
const usual = [used(0, 42.4, 2 * HOUR + 10 * MINUTE), used(1, 7.5, 20 * HOUR)];

const account = (changes: Partial<AgentAccount> = {}): AgentAccount => ({
  id: 'first', agent: 'claude', kind: 'folder', folderPath: 'C:\\Users\\dev\\accounts\\3', keyFilePath: null, keyNames: [], email: 'one@example.com', orgId: null, plan: 'Max',
  status: 'ok', position: 1, historyPrivate: false, lastUsage: usual, lastUsageAt: '2026-06-09T11:58:00.000Z', absentWindowIds: [], refusedAt: null, refusalText: null, hiddenAt: null, createdAt: '2026-01-05T12:00:00.000Z',
  ...changes,
});

/** A row without its functions. */
export type RowCase = Omit<AccountRowProps, 'onSwitchTo' | 'onSignIn' | 'onRemove' | 'onTryAgain'>;
const row = (changes: Partial<AgentAccount> = {}, facts: Partial<RowCase> = {}): RowCase => ({
  account: account(changes), active: false, reorderable: true, orderEditable: false, reportsUsage: true, usageWindows: shapes, switchMovesSessions: true, keyFileAgent: false,
  ownSignInAvailable: true, ownRemovable: false, now: NOW, checking: false, ...facts,
});
const keyFile = { kind: 'key-file' as const, folderPath: null, email: null, plan: null, lastUsage: null, keyFilePath: 'C:\\Users\\dev\\keys\\work.env' };
const own = { kind: 'default' as const, folderPath: null, email: null, plan: null };
const refused = { status: 'no-subscription' as const, refusedAt: '2026-06-08T09:00:00.000Z', refusalText: 'No plan here.' };

export const ROWS: Record<string, RowCase> = {
  'active': row({}, { active: true }),
  'active with a grip': row({}, { active: true, orderEditable: true }),
  'alone': row({}, { active: true, reorderable: false }),
  'another one': row({}, { orderEditable: true }),
  'another one whose sessions stay': row({}, { switchMovesSessions: false }),
  'not active and alone': row({}, { reorderable: false }),
  'full': row({ lastUsage: [used(0, 100, HOUR), used(1, 60, 20 * HOUR)] }),
  'full with no reset': row({ lastUsage: [used(0, 130.6, null)] }),
  'full and active': row({ lastUsage: [used(0, 99.6, HOUR), used(1, 100, 20 * HOUR)] }, { active: true }),
  'full before its reset': row({ lastUsage: [used(0, 100, -HOUR), used(1, 60, 20 * HOUR)] }),
  'no plan': row(refused),
  'no plan, checked now': row(refused, { checking: true }),
  'no plan, by its sign-in': row({ status: 'no-subscription' }, { reorderable: false }),
  'no plan, with no words': row({ ...refused, refusalText: null }),
  'no plan since nobody knows when': row({ ...refused, refusedAt: 'gone' }),
  'signed out': row({ status: 'signed-out' }),
  'signed out with no name': row({ status: 'signed-out', email: null, plan: null }),
  'replaced': row({ status: 'replaced' }, { orderEditable: true }),
  'file not found': row({ ...keyFile, status: 'not-found' }),
  'history not shared': row({ status: 'link-failed' }),
  'a status nobody knows': row({ status: 'gone' as AgentAccountStatus }),
  'own prompt history': row({ historyPrivate: true }),
  'own login': row(own, { active: true }),
  'own login that can go': row(own, { ownRemovable: true }),
  'own login, signed out': row({ ...own, status: 'signed-out' }),
  'own login, signed out for good': row({ ...own, status: 'signed-out' }, { ownSignInAvailable: false, reorderable: false }),
  'own login beside key files': row(own, { keyFileAgent: true, reportsUsage: false }),
  'key file': row({ ...keyFile, keyNames: ['ONE_KEY', 'TWO_KEY'] }, { keyFileAgent: true, active: true }),
  'key file without keys': row(keyFile, { keyFileAgent: true }),
  'numbered': row({ email: null }),
  'numbered by nothing': row({ email: null, folderPath: '/home/dev/accounts/' }),
  'empty words': row({ email: '', plan: '', refusalText: '' }),
  'no reading': row({ lastUsage: null }),
  'no reading of an agent with no windows': row({ lastUsage: null }, { usageWindows: [] }),
  'nothing opened': row({ lastUsage: [] }),
  'one opened': row({ lastUsage: [usual[1]] }),
  'one it does not have': row({ lastUsage: [usual[1]], absentWindowIds: ['five'] }),
  'a window of its own': row({ lastUsage: [...usual, { ...used(1, 3, 2 * HOUR), id: 'other', label: 'Opus', windowDurationSeconds: undefined }] }),
  'no usage': row({}, { reportsUsage: false }),
  'long ago': row({ lastUsage: [used(0, 80, -DAY), used(1, 80, -DAY)] }),
};

const rowOf = (shown: RowCase, act: (what: string) => void = nothing): ReactElement => (
  <AccountRow {...shown} onSwitchTo={() => act('switch')} onSignIn={() => act('sign in')} onRemove={() => act('remove')} onTryAgain={() => act('try again')} />
);
export const rowInList = (shown: RowCase, act?: (what: string) => void): ReactElement => (
  <DndContext accessibility={DND_ACCESSIBILITY}>
    <SortableContext items={[shown.account.id]}>{rowOf(shown, act)}</SortableContext>
  </DndContext>
);

/** What the store holds while somebody signs in. */
export interface LoginCase {
  login: AccountLoginInFlight | null;
  ended: AgentAccountLoginEnded | null;
  cards: AgentAccountsCard[];
}
const card = (agent: string, signInIsInteractive: boolean): AgentAccountsCard => ({
  agent, kind: 'folder', accounts: [], activeAccountId: null, reportsUsage: true, usageWindows: shapes, signInIsInteractive, switchMovesSessions: true, overrides: [], unsupportedTarget: false,
});
const login = (changes: Partial<AccountLoginInFlight> = {}): AccountLoginInFlight => ({ loginId: 'login', accountId: 'first', agent: 'claude', attempt: 1, ...changes });
const over = (changes: Partial<AgentAccountLoginEnded> = {}): AgentAccountLoginEnded => ({ loginId: 'login', account: null, duplicateOf: null, cancelled: false, ...changes });
const cards = [card('claude', false), card('gemini', true)];

export const LOGINS: Record<string, LoginCase> = {
  'none': { login: null, ended: null, cards },
  'starting': { login: login({ loginId: null }), ended: null, cards },
  'starting on its own screen': { login: login({ loginId: null, agent: 'gemini' }), ended: null, cards },
  'starting with an agent of no card': { login: login({ loginId: null, agent: 'codex' }), ended: null, cards },
  'running': { login: login(), ended: null, cards },
  'did not finish': { login: login(), ended: over(), cards },
  'in the list already': { login: login(), ended: over({ duplicateOf: account() }), cards },
  'in the list already with no name': { login: login(), ended: over({ duplicateOf: account({ email: null }) }), cards },
  'another one signed in': { login: login(), ended: over({ account: account({ status: 'replaced' }) }), cards },
  'signed in': { login: login(), ended: over({ account: account() }), cards },
  'running on its own screen': { login: login({ agent: 'gemini' }), ended: null, cards },
  'with an empty id': { login: login({ loginId: '' }), ended: null, cards },
  'in the list already with an empty name': { login: login(), ended: over({ duplicateOf: account({ email: '' }) }), cards },
  'signed in with a status nobody knows': { login: login(), ended: over({ account: account({ status: 'gone' as AgentAccountStatus }) }), cards },
  'called off': { login: login(), ended: over({ cancelled: true }), cards },
};

export const fillLogin = (shown: LoginCase): void => useAccountsStore.setState({ login: shown.login, loginEnded: shown.ended, cards: shown.cards });

/** The rows drawn on the pointer: each action slot, with a menu and without. */
const ON_THE_POINTER = ['active', 'active with a grip', 'another one', 'full with no reset', 'no plan', 'signed out', 'own login beside key files'];

const named = <Case,>(cases: Record<string, Case>) => Object.entries(cases).map(([name, shown]): [string, Case] => [name, shown]);

export const accounts = (drawn: (element: ReactElement) => string) => ({
  'account-row': { call: (_name: string, shown: RowCase) => drawn(rowInList(shown)), inputs: named(ROWS), now: TODAY },
  'account-row-overlay': {
    call: (_name: string, shown: RowCase) => drawn(<AccountRowOverlay {...shown} onSwitchTo={nothing} onSignIn={nothing} onRemove={nothing} onTryAgain={nothing} />),
    inputs: named(ROWS).filter(([name]) => ON_THE_POINTER.includes(name)),
    now: TODAY,
  },
  'account-row-skeleton': { call: () => drawn(<AccountRowSkeleton />), inputs: [[]] as [][] },
  'account-row-layout': { call: () => ({ ...layout }), inputs: [[]] as [][] },
  'account-login-dialog': {
    call: (_name: string, shown: LoginCase) => {
      fillLogin(shown);
      return drawn(<AccountLoginDialog />);
    },
    inputs: named(LOGINS),
  },
});
