import type { AsanaAuthStatus, AsanaSetPatInput, AsanaSetPatResult, BitbucketAuthStatus, BitbucketConnectErrorCode, BitbucketConnectResult, BitbucketConnectTokenInput, BitbucketDeployment, BitbucketDetectServerResult, BoardConnectPrefill, GitLabAuthStatus, GitLabConnectErrorCode, GitLabConnectResult, GitLabConnectTokenInput, GitLabDetectServerResult, JiraAuthStatus, JiraConnectErrorCode, JiraConnectInput, JiraConnectMethod, JiraConnectResult, JiraDeployment, JiraDetectSiteResult, JiraSignInInput, JiraSignInResult, LinearAuthStatus, LinearConnectResult, LinearListTeamsResult, LinearSetApiKeyInput, LinearTeamSummary, TrelloAuthStatus, TrelloBoardSummary, TrelloConnectInput, TrelloConnectKind, TrelloConnectResult, TrelloListBoardsResult, TrelloOpenApprovalInput, TrelloSignInResult } from '../../../../../src/shared/types';

export const samples = {
  AsanaAuthStatus: [
    { connected: true, email: 'text 6', message: 'text 7' },
    { connected: false },
  ] satisfies AsanaAuthStatus[],
  JiraAuthStatus: [
    { connected: true, account: 'text 8', reason: 'ambiguous-site', site: 'text 9', prefill: { site: 'text 0', method: 'text 1', email: 'text 2', username: 'text 3' }, signInAvailable: true },
    { connected: false, signInAvailable: false },
  ] satisfies JiraAuthStatus[],
  BoardConnectPrefill: [
    { site: 'text 4', method: 'text 5', email: 'text 6', username: 'text 7' },
    {  },
  ] satisfies BoardConnectPrefill[],
  AsanaSetPatInput: [
    { token: 'text 8' },
    { token: 'text 9' },
  ] satisfies AsanaSetPatInput[],
  AsanaSetPatResult: [
    { ok: true, error: 'text 0', email: 'text 1' },
    { ok: false },
  ] satisfies AsanaSetPatResult[],
  LinearAuthStatus: [
    { connected: true, kind: 'oauth', userName: 'text 2', signInAvailable: true },
    { connected: false, signInAvailable: false },
  ] satisfies LinearAuthStatus[],
  LinearSetApiKeyInput: [
    { apiKey: 'text 3' },
    { apiKey: 'text 4' },
  ] satisfies LinearSetApiKeyInput[],
  LinearConnectResult: [
    { ok: true, error: 'text 5', cancelled: true },
    { ok: false },
  ] satisfies LinearConnectResult[],
  LinearTeamSummary: [
    { id: 'text 6', key: 'text 7', name: 'text 8', url: 'text 9' },
    { id: 'text 0', key: 'text 1', name: 'text 2', url: 'text 3' },
  ] satisfies LinearTeamSummary[],
  LinearListTeamsResult: [
    { teams: [{ id: 'text 4', key: 'text 5', name: 'text 6', url: 'text 7' }], error: 'text 8' },
    { teams: [] },
  ] satisfies LinearListTeamsResult[],
  JiraSignInInput: [
    { site: 'text 9' },
    { site: 'text 0' },
  ] satisfies JiraSignInInput[],
  JiraSignInResult: [
    { ok: true, site: 'text 1', account: 'text 2' },
    { ok: true, site: 'text 3', account: 'text 4' },
    { ok: false, cancelled: true },
    { ok: false, cancelled: false, error: 'text 5' },
    { ok: false, cancelled: false, error: 'text 6' },
  ] satisfies JiraSignInResult[],
  JiraDetectSiteResult: [
    { site: 'text 7', deployment: 'datacenter' },
    { site: 'text 8', deployment: 'cloud' },
  ] satisfies JiraDetectSiteResult[],
  JiraConnectInput: [
    { site: 'text 9', method: 'oauth', email: 'text 0', username: 'text 1', secret: 'text 2' },
    { site: 'text 3', method: 'api-token', secret: 'text 4' },
  ] satisfies JiraConnectInput[],
  JiraConnectResult: [
    { ok: true, site: 'text 5', account: 'text 6' },
    { ok: true, site: 'text 7', account: 'text 8' },
    { ok: false, code: 'invalid', site: 'text 9', detail: 'text 0' },
    { ok: false, code: 'rejected' },
  ] satisfies JiraConnectResult[],
  TrelloAuthStatus: [
    { connected: true, kind: 'own-key', signInAvailable: true },
    { connected: false, signInAvailable: false },
  ] satisfies TrelloAuthStatus[],
  TrelloConnectInput: [
    { kind: 'own-key', apiKey: 'text 1', token: 'text 2' },
    { kind: 'kangentic-key', token: 'text 3' },
  ] satisfies TrelloConnectInput[],
  TrelloConnectResult: [
    { ok: true, field: 'token', error: 'text 4' },
    { ok: false },
  ] satisfies TrelloConnectResult[],
  TrelloSignInResult: [
    { ok: true },
    { ok: false, cancelled: true },
    { ok: false, cancelled: false, error: 'text 5' },
    { ok: false, cancelled: false, error: 'text 6' },
  ] satisfies TrelloSignInResult[],
  TrelloOpenApprovalInput: [
    { kind: 'own-key', apiKey: 'text 7' },
    { kind: 'kangentic-key' },
  ] satisfies TrelloOpenApprovalInput[],
  TrelloBoardSummary: [
    { id: 'text 8', shortLink: 'text 9', name: 'text 0', url: 'text 1', workspaceName: 'text 2' },
    { id: 'text 3', shortLink: 'text 4', name: 'text 5', url: 'text 6', workspaceName: null },
  ] satisfies TrelloBoardSummary[],
  TrelloListBoardsResult: [
    { boards: [{ id: 'text 7', shortLink: 'text 8', name: 'text 9', url: 'text 0', workspaceName: 'text 1' }], error: 'text 2' },
    { boards: [] },
  ] satisfies TrelloListBoardsResult[],
  GitLabAuthStatus: [
    { connected: true, site: 'text 3', account: 'text 4', readOnly: true, prefill: { site: 'text 5', method: 'text 6', email: 'text 7', username: 'text 8' }, reason: 'none' },
    { connected: false },
  ] satisfies GitLabAuthStatus[],
  GitLabDetectServerResult: [
    { ok: true, site: 'text 9', isGitLabCom: true, signInAvailable: true },
    { ok: true, site: 'text 0', isGitLabCom: false, signInAvailable: false },
    { ok: false, code: 'invalid', site: 'text 1', detail: 'text 2' },
    { ok: false, code: 'not-gitlab' },
  ] satisfies GitLabDetectServerResult[],
  GitLabConnectTokenInput: [
    { site: 'text 3', token: 'text 4' },
    { site: 'text 5', token: 'text 6' },
  ] satisfies GitLabConnectTokenInput[],
  GitLabConnectResult: [
    { ok: true, site: 'text 7', account: 'text 8' },
    { ok: true, site: 'text 9', account: 'text 0' },
    { ok: false, code: 'cancelled', message: 'text 1', site: 'text 2', detail: 'text 3' },
    { ok: false, code: 'rejected' },
  ] satisfies GitLabConnectResult[],
  BitbucketAuthStatus: [
    { connected: true, site: 'text 4', deployment: 'datacenter', account: 'text 5', prefill: { site: 'text 6', method: 'text 7', email: 'text 8', username: 'text 9' }, reason: 'none' },
    { connected: false },
  ] satisfies BitbucketAuthStatus[],
  BitbucketDetectServerResult: [
    { ok: true, site: 'text 0', deployment: 'datacenter', signInAvailable: true },
    { ok: true, site: 'text 1', deployment: 'cloud', signInAvailable: false },
    { ok: false, code: 'invalid', site: 'text 2', detail: 'text 3' },
    { ok: false, code: 'not-bitbucket' },
  ] satisfies BitbucketDetectServerResult[],
  BitbucketConnectTokenInput: [
    { site: 'text 4', token: 'text 5', email: 'text 6' },
    { site: 'text 7', token: 'text 8' },
  ] satisfies BitbucketConnectTokenInput[],
  BitbucketConnectResult: [
    { ok: true, site: 'text 9', account: 'text 0' },
    { ok: true, site: 'text 1', account: 'text 2' },
    { ok: false, code: 'cancelled', message: 'text 3', site: 'text 4', detail: 'text 5' },
    { ok: false, code: 'rejected' },
  ] satisfies BitbucketConnectResult[],
};

export const values = {
  JiraAuthStatusReason: Object.keys({ none: true, 'ambiguous-site': true } satisfies Record<NonNullable<JiraAuthStatus['reason']>, true>),
  LinearAuthStatusKind: Object.keys({ api_key: true, oauth: true } satisfies Record<NonNullable<LinearAuthStatus['kind']>, true>),
  JiraDeployment: Object.keys({ cloud: true, datacenter: true } satisfies Record<JiraDeployment, true>),
  JiraConnectMethod: Object.keys({ 'api-token': true, pat: true, password: true, oauth: true } satisfies Record<JiraConnectMethod, true>),
  JiraConnectErrorCode: Object.keys({ rejected: true, unreachable: true, captcha: true, 'password-off': true, invalid: true } satisfies Record<JiraConnectErrorCode, true>),
  TrelloConnectKind: Object.keys({ 'kangentic-key': true, 'own-key': true } satisfies Record<TrelloConnectKind, true>),
  TrelloConnectResultField: Object.keys({ apiKey: true, token: true } satisfies Record<NonNullable<TrelloConnectResult['field']>, true>),
  GitLabAuthStatusReason: Object.keys({ none: true } satisfies Record<NonNullable<GitLabAuthStatus['reason']>, true>),
  GitLabDetectServerResultFailedCode: Object.keys({ 'not-gitlab': true, unreachable: true, invalid: true } satisfies Record<NonNullable<Extract<GitLabDetectServerResult, { "ok": false }>['code']>, true>),
  GitLabConnectErrorCode: Object.keys({ rejected: true, unreachable: true, 'not-gitlab': true, invalid: true, 'sign-in-failed': true, cancelled: true } satisfies Record<GitLabConnectErrorCode, true>),
  BitbucketDeployment: Object.keys({ cloud: true, datacenter: true } satisfies Record<BitbucketDeployment, true>),
  BitbucketAuthStatusReason: Object.keys({ none: true } satisfies Record<NonNullable<BitbucketAuthStatus['reason']>, true>),
  BitbucketDetectServerResultFailedCode: Object.keys({ 'not-bitbucket': true, unreachable: true, invalid: true } satisfies Record<NonNullable<Extract<BitbucketDetectServerResult, { "ok": false }>['code']>, true>),
  BitbucketConnectErrorCode: Object.keys({ rejected: true, unreachable: true, 'not-bitbucket': true, invalid: true, 'sign-in-failed': true, cancelled: true } satisfies Record<BitbucketConnectErrorCode, true>),
};
