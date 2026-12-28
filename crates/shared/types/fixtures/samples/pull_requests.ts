import type { PRCheck, PRChecks, PRCreateBlock, PRHead, PRLinkStatus, PRMergeReadiness, PRState, PrChecksSendResult } from '../../../../../src/shared/types';

export const samples = {
  PRHead: [
    { sha: 'text 0', branch: 'text 1', repository: 'text 2', maintainerCanPush: true },
    { sha: null, branch: null, repository: null, maintainerCanPush: null },
  ] satisfies PRHead[],
  PRCheck: [
    { id: 'text 3', name: 'text 4', group: 'text 5', url: 'text 6', status: 'skipped', hasLog: true },
    { id: 'text 7', name: 'text 8', group: null, url: 'text 9', status: 'passed', hasLog: false },
  ] satisfies PRCheck[],
  PRChecksSignInRequired: [
    { host: 'text 0' },
    { host: 'text 1' },
  ] satisfies NonNullable<PRChecks['signInRequired']>[],
  PRChecks: [
    { checks: [{ id: 'text 2', name: 'text 3', group: 'text 4', url: 'text 5', status: 'skipped', hasLog: true }], checksPageUrl: 'text 6', signInRequired: { host: 'text 7' } },
    { checks: [], checksPageUrl: null },
  ] satisfies PRChecks[],
  PRCreateBlock: [
    { kind: 'sign-in-read-only', provider: 'text 8' },
    { kind: 'sign-in-missing', provider: 'text 9' },
  ] satisfies PRCreateBlock[],
  PrChecksSendResult: [
    { outcome: 'held', count: 1.5 },
    { outcome: 'sent', count: 0 },
  ] satisfies PrChecksSendResult[],
};

export const values = {
  PRState: Object.keys({ open: true, draft: true, merged: true, closed: true } satisfies Record<PRState, true>),
  PRMergeReadiness: Object.keys({ ready: true, failing: true, blocked: true, conflicting: true, queued: true, running: true, unknown: true } satisfies Record<PRMergeReadiness, true>),
  PRCheckStatus: Object.keys({ passed: true, failed: true, pending: true, skipped: true } satisfies Record<NonNullable<PRCheck['status']>, true>),
  PRCreateBlockKind: Object.keys({ 'sign-in-missing': true, 'sign-in-read-only': true } satisfies Record<NonNullable<PRCreateBlock['kind']>, true>),
  PrChecksSendResultOutcome: Object.keys({ sent: true, held: true } satisfies Record<NonNullable<PrChecksSendResult['outcome']>, true>),
  PRLinkStatus: Object.keys({ linked: true, unchanged: true, 'not-found': true, 'no-anchor': true, 'resolver-unavailable': true, 'transient-error': true } satisfies Record<PRLinkStatus, true>),
};
