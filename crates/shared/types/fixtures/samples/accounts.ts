import type { AgentAccount, AgentAccountContinuationReason, AgentAccountKeyFileResult, AgentAccountKind, AgentAccountLoginEnded, AgentAccountLoginRequest, AgentAccountLoginStart, AgentAccountOrderMode, AgentAccountOverride, AgentAccountPlanCheckResult, AgentAccountStatus, AgentAccountSwitchResult, AgentAccountSwitched, AgentAccountsAllFull, AgentAccountsCard, AgentAccountsConfig, AgentAccountsFollowing, AgentAccountsList, AgentUsageWindowShape } from '../../../../../src/shared/agent/agent-accounts';

export const samples = {
  AgentAccountsConfig: [
    { orderMode: 'manual', autoSwitchAtLimit: true },
    { orderMode: 'automatic', autoSwitchAtLimit: false },
  ] satisfies AgentAccountsConfig[],
  AgentAccount: [
    { id: 'text 1', agent: 'text 2', kind: 'key-file', folderPath: 'text 3', keyFilePath: 'text 4', keyNames: ['text 5'], email: 'text 6', orgId: 'text 7', plan: 'text 8', status: 'replaced', position: 1.5, historyPrivate: true, lastUsage: [{ id: 'text 9', label: 'text 0', iconKind: 'period', usedPercentage: 1.5, resetsAt: 1.5, agent: 'text 1', accountId: 'text 2', windowDurationSeconds: 1.5, generation: 1.5 }], lastUsageAt: 'text 3', absentWindowIds: ['text 4'], refusedAt: 'text 5', refusalText: 'text 6', hiddenAt: 'text 7', createdAt: 'text 8' },
    { id: 'text 9', agent: 'text 0', kind: 'default', folderPath: null, keyFilePath: null, keyNames: [], email: null, orgId: null, plan: null, status: 'ok', position: 0, historyPrivate: false, lastUsage: null, lastUsageAt: null, absentWindowIds: [], refusedAt: null, refusalText: null, createdAt: 'text 1' },
    { id: 'text 9', agent: 'text 0', kind: 'default', folderPath: null, keyFilePath: null, keyNames: [], email: null, orgId: null, plan: null, status: 'ok', position: 0, historyPrivate: false, lastUsage: null, lastUsageAt: null, absentWindowIds: [], refusedAt: null, refusalText: null, hiddenAt: null, createdAt: 'text 1' },
  ] satisfies AgentAccount[],
  AgentUsageWindowShape: [
    { id: 'text 2', label: 'text 3', iconKind: 'period', windowDurationSeconds: 1.5 },
    { id: 'text 4', label: 'text 5', iconKind: 'session' },
  ] satisfies AgentUsageWindowShape[],
  AgentAccountOverride: [
    { variable: 'text 6', source: 'environment' },
    { variable: 'text 7', source: 'environment' },
  ] satisfies AgentAccountOverride[],
  AgentAccountsCard: [
    { agent: 'text 8', kind: 'key-file', accounts: [{ id: 'text 9', agent: 'text 0', kind: 'key-file', folderPath: 'text 1', keyFilePath: 'text 2', keyNames: ['text 3'], email: 'text 4', orgId: 'text 5', plan: 'text 6', status: 'replaced', position: 1.5, historyPrivate: true, lastUsage: [{ id: 'text 7', label: 'text 8', iconKind: 'period', usedPercentage: 1.5, resetsAt: 1.5, agent: 'text 9', accountId: 'text 0', windowDurationSeconds: 1.5, generation: 1.5 }], lastUsageAt: 'text 1', absentWindowIds: ['text 2'], refusedAt: 'text 3', refusalText: 'text 4', hiddenAt: 'text 5', createdAt: 'text 6' }], activeAccountId: 'text 7', reportsUsage: true, usageWindows: [{ id: 'text 8', label: 'text 9', iconKind: 'period', windowDurationSeconds: 1.5 }], signInIsInteractive: true, switchMovesSessions: true, overrides: [{ variable: 'text 0', source: 'environment' }], unsupportedTarget: true },
    { agent: 'text 1', kind: null, accounts: [], activeAccountId: null, reportsUsage: false, usageWindows: [], signInIsInteractive: false, switchMovesSessions: false, overrides: [], unsupportedTarget: false },
  ] satisfies AgentAccountsCard[],
  AgentAccountsList: [
    { cards: [{ agent: 'text 2', kind: 'key-file', accounts: [{ id: 'text 3', agent: 'text 4', kind: 'key-file', folderPath: 'text 5', keyFilePath: 'text 6', keyNames: [], email: 'text 7', orgId: 'text 8', plan: 'text 9', status: 'replaced', position: 1.5, historyPrivate: true, lastUsage: [], lastUsageAt: 'text 0', absentWindowIds: [], refusedAt: 'text 1', refusalText: 'text 2', hiddenAt: 'text 3', createdAt: 'text 4' }], activeAccountId: 'text 5', reportsUsage: true, usageWindows: [{ id: 'text 6', label: 'text 7', iconKind: 'period', windowDurationSeconds: 1.5 }], signInIsInteractive: true, switchMovesSessions: true, overrides: [{ variable: 'text 8', source: 'environment' }], unsupportedTarget: true }], checked: true, removedNames: { b: 'text 9', a: 'text 0' } },
    { cards: [], checked: false, removedNames: {} },
  ] satisfies AgentAccountsList[],
  AgentAccountLoginRequest: [
    { agent: 'text 1' },
    { agent: 'text 2' },
    { accountId: 'text 3' },
    { accountId: 'text 4' },
  ] satisfies AgentAccountLoginRequest[],
  AgentAccountLoginStart: [
    { ok: true, loginId: 'text 5', accountId: 'text 6' },
    { ok: true, loginId: 'text 7', accountId: 'text 8' },
    { ok: false, reason: 'failed', message: 'text 9' },
    { ok: false, reason: 'unsupported' },
  ] satisfies AgentAccountLoginStart[],
  AgentAccountLoginEnded: [
    { loginId: 'text 0', account: { id: 'text 1', agent: 'text 2', kind: 'key-file', folderPath: 'text 3', keyFilePath: 'text 4', keyNames: ['text 5'], email: 'text 6', orgId: 'text 7', plan: 'text 8', status: 'replaced', position: 1.5, historyPrivate: true, lastUsage: [{ id: 'text 9', label: 'text 0', iconKind: 'period', usedPercentage: 1.5, resetsAt: 1.5, agent: 'text 1', accountId: 'text 2', windowDurationSeconds: 1.5, generation: 1.5 }], lastUsageAt: 'text 3', absentWindowIds: ['text 4'], refusedAt: 'text 5', refusalText: 'text 6', hiddenAt: 'text 7', createdAt: 'text 8' }, duplicateOf: { id: 'text 9', agent: 'text 0', kind: 'key-file', folderPath: 'text 1', keyFilePath: 'text 2', keyNames: ['text 3'], email: 'text 4', orgId: 'text 5', plan: 'text 6', status: 'replaced', position: 1.5, historyPrivate: true, lastUsage: [{ id: 'text 7', label: 'text 8', iconKind: 'period', usedPercentage: 1.5, resetsAt: 1.5, agent: 'text 9', accountId: 'text 0', windowDurationSeconds: 1.5, generation: 1.5 }], lastUsageAt: 'text 1', absentWindowIds: ['text 2'], refusedAt: 'text 3', refusalText: 'text 4', hiddenAt: 'text 5', createdAt: 'text 6' }, cancelled: true },
    { loginId: 'text 7', account: null, duplicateOf: null, cancelled: false },
  ] satisfies AgentAccountLoginEnded[],
  AgentAccountKeyFileResult: [
    { ok: true, account: { id: 'text 8', agent: 'text 9', kind: 'key-file', folderPath: 'text 0', keyFilePath: 'text 1', keyNames: ['text 2'], email: 'text 3', orgId: 'text 4', plan: 'text 5', status: 'replaced', position: 1.5, historyPrivate: true, lastUsage: [{ id: 'text 6', label: 'text 7', iconKind: 'period', usedPercentage: 1.5, resetsAt: 1.5, agent: 'text 8', accountId: 'text 9', windowDurationSeconds: 1.5, generation: 1.5 }], lastUsageAt: 'text 0', absentWindowIds: ['text 1'], refusedAt: 'text 2', refusalText: 'text 3', hiddenAt: 'text 4', createdAt: 'text 5' } },
    { ok: true, account: { id: 'text 6', agent: 'text 7', kind: 'default', folderPath: null, keyFilePath: null, keyNames: [], email: null, orgId: null, plan: null, status: 'ok', position: 0, historyPrivate: false, lastUsage: null, lastUsageAt: null, absentWindowIds: [], refusedAt: null, refusalText: null, createdAt: 'text 8' } },
    { ok: false, reason: 'duplicate' },
    { ok: false, reason: 'unsupported' },
  ] satisfies AgentAccountKeyFileResult[],
  AgentAccountSwitchResult: [
    { ok: true, agent: 'text 9', accountName: 'text 0', moved: 1.5, pending: 1.5, failed: 1.5 },
    { ok: false, agent: null, accountName: null, moved: 0, pending: 0, failed: 0 },
  ] satisfies AgentAccountSwitchResult[],
  AgentAccountPlanCheckResult: [
    { outcome: 'refused', agent: 'text 1', accountName: 'text 2' },
    { outcome: 'answered', agent: null, accountName: null },
  ] satisfies AgentAccountPlanCheckResult[],
  AgentAccountSwitched: [
    { projectId: 'text 3', taskId: 'text 4', agent: 'text 5', accountName: 'text 6', reason: 'no-subscription' },
    { projectId: 'text 7', taskId: 'text 8', agent: 'text 9', accountName: null, reason: 'limit' },
  ] satisfies AgentAccountSwitched[],
  AgentAccountsAllFull: [
    { reason: 'limit', agent: 'text 0', resetsAt: 1.5 },
    { reason: 'limit', agent: 'text 1', resetsAt: null },
    { reason: 'no-subscription', agent: 'text 2', resetsAt: null, projectId: 'text 3', taskId: 'text 4' },
    { reason: 'no-subscription', agent: 'text 5', resetsAt: null, projectId: 'text 6', taskId: 'text 7' },
  ] satisfies AgentAccountsAllFull[],
  AgentAccountsFollowing: [
    { agent: 'text 8', accountName: 'text 9' },
    { agent: 'text 0', accountName: null },
  ] satisfies AgentAccountsFollowing[],
};

export const values = {
  AgentAccountOrderMode: Object.keys({ automatic: true, manual: true } satisfies Record<AgentAccountOrderMode, true>),
  AgentAccountKind: Object.keys({ default: true, folder: true, 'key-file': true } satisfies Record<AgentAccountKind, true>),
  AgentAccountsCardKind: Object.keys({ folder: true, 'key-file': true } satisfies Record<NonNullable<AgentAccountsCard['kind']>, true>),
  AgentAccountStatus: Object.keys({ ok: true, 'signed-out': true, 'no-subscription': true, 'not-found': true, 'link-failed': true, replaced: true } satisfies Record<AgentAccountStatus, true>),
  AgentAccountOverrideSource: Object.keys({ environment: true } satisfies Record<NonNullable<AgentAccountOverride['source']>, true>),
  AgentAccountLoginStartFailedReason: Object.keys({ unsupported: true, 'no-cli': true, failed: true } satisfies Record<NonNullable<Extract<AgentAccountLoginStart, { "ok": false }>['reason']>, true>),
  AgentAccountKeyFileResultFailedReason: Object.keys({ unsupported: true, unreadable: true, 'no-keys': true, duplicate: true } satisfies Record<NonNullable<Extract<AgentAccountKeyFileResult, { "ok": false }>['reason']>, true>),
  AgentAccountPlanCheckResultOutcome: Object.keys({ answered: true, refused: true } satisfies Record<NonNullable<AgentAccountPlanCheckResult['outcome']>, true>),
  AgentAccountContinuationReason: Object.keys({ limit: true, 'no-subscription': true } satisfies Record<AgentAccountContinuationReason, true>),
};
