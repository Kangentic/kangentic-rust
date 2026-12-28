// Records how the app talks to Linear: src/main/boards/adapters/linear/*.
import { LinearAdapter } from '../../../../../../src/main/boards/adapters/linear/adapter';
import { LinearClient } from '../../../../../../src/main/boards/adapters/linear/client';
import { parseLinearCredential, type LinearCredential } from '../../../../../../src/main/boards/adapters/linear/credential-store';
// @ts-expect-error The recorder can import a name its file does not export.
import { credentialBase } from '../../../../../../src/main/boards/adapters/linear/ipc-handlers';
import { buildAuthorizeUrl } from '../../../../../../src/main/boards/adapters/linear/oauth';
import { exchangeAuthorizationCode, refreshAccessToken, revokeToken } from '../../../../../../src/main/boards/adapters/linear/oauth-tokens';
import { buildLinearLabel, buildLinearTeamUrl, parseLinearUrl } from '../../../../../../src/main/boards/adapters/linear/url-parser';
import issuesResponse from '../../../../../../tests/fixtures/linear-issues-response.json';
import { inOrder, outcomeOf, withAnswers, type Answer } from '../../../shared/fixtures/fake-fetch';

type Step = [method: string, ...given: unknown[]];

const NOW = '2026-11-17T12:00:00.000Z';
const base = { userName: 'dana', organizationUrlKey: 'Acme', savedAt: NOW };
const apiKey: LinearCredential = { ...base, kind: 'api_key', apiKey: 'lin_api_test' };
const browser: LinearCredential = { ...base, kind: 'oauth', accessToken: 'access', refreshToken: 'refresh', expiresAt: '2026-11-17T12:05:00.000Z' };

function call(credential: LinearCredential, steps: Step[], answers: Answer[]): Promise<unknown> {
  const client = new LinearClient(credential);
  const adapter = new LinearAdapter(client);
  const run = ([method, ...given]: Step): unknown => {
    switch (method) {
      case 'fetch': return adapter.fetch(given[0] as never, () => new Set(given[1] as string[])).then(inOrder);
      case 'check': return adapter.checkCli();
      case 'label': return adapter.resolveLabel(given[0] as string);
      case 'issue': return adapter.getIssue({ tracker: 'linear', repository: 'aCME', issueId: 'ENG-7', ...given[0] as object } as never);
      case 'teams': return client.listTeams();
      case 'validate-key': return LinearClient.validateApiKey(given[0] as string).then(credentialBase);
      case 'validate-token': return LinearClient.validateAccessToken(given[0] as string).then(credentialBase);
      case 'exchange': return exchangeAuthorizationCode(given[0] as never);
      case 'refresh': return refreshAccessToken(given[0] as string);
      case 'revoke': return revokeToken(given[0] as string);
      default: throw new Error(method);
    }
  };
  return withAnswers(answers, async () => {
    const outcomes: unknown[] = [];
    for (const step of steps) outcomes.push(await outcomeOf(() => run(step)));
    return outcomes;
  });
}

const json = (value: unknown, status = 200, headers?: Record<string, string>): Answer => [status, JSON.stringify(value), ...headers ? [headers] as const : []];
const data = (value: unknown): Answer => json({ data: value });
const refused = (message: unknown, code: unknown, status = 200, headers?: Record<string, string>): Answer =>
  json({ errors: [{ message, extensions: { code } }] }, status, headers);
const states = [
  { id: 'done', type: 'completed', position: 0 }, { id: 'review', type: 'started', position: 2.5 }, { id: 'progress', type: 'started', position: -1 },
  { id: 'new', type: 'invented', position: 0 }, { id: 'todo', type: 'unstarted', position: 0 }, { id: 'dup', type: 'duplicate', position: 0 },
  { id: 'triage', type: 'triage', position: 9 }, { id: 'todo-2', type: 'unstarted', position: 0 }, { id: 'gone', type: 'canceled', position: 0 }, { id: 'later', type: 'backlog', position: 0 },
];
const team = (name = ' Platform '): Answer => data({ teams: { nodes: [{ id: 't', key: 'ENG', name, states: { nodes: states } }] } });
const page = (nodes: unknown[], hasNextPage = false, endCursor: string | null = null): Answer => data({ issues: { nodes, pageInfo: { hasNextPage, endCursor } } });
const issue = {
  id: 'uuid-1', identifier: 'ENG-1', title: 'Retry', description: '  Text ![a](https://uploads.linear.app/x/a.png)\n', url: 'https://linear.app/acme/issue/ENG-1',
  priority: 2, priorityLabel: 'High', estimate: 3, dueDate: '2026-11-28', createdAt: '2026-11-10T09:00:00.000Z', updatedAt: '2026-11-15T09:00:00.000Z',
  state: { id: 'progress', name: 'In Progress', type: 'started', position: 0 }, assignee: { name: 'Dana Park', displayName: 'dana' },
  labels: { nodes: [{ name: 'backend' }, { name: '' }, { name: ' x ' }] }, cycle: { number: 24, name: null }, project: { name: 'Webhooks v2' },
};
const plain = { ...issue, priority: 0, priorityLabel: 'No priority', estimate: null, dueDate: null, cycle: null, project: null, description: null };
const input = (more: object = {}): object => ({ source: 'linear', repository: 'ENG', page: 1, perPage: 100, ...more });
const viewer = { id: 'u', name: 'Dana Park', displayName: 'dana', email: null, organization: { urlKey: 'acme' } };
const fixture = json(issuesResponse);
const now = { 'retry-after': '0' };
const tokens = { access_token: 'a', refresh_token: 'r', expires_in: 86399, scope: 'read' };
const exchange = { code: 'c/1 +', codeVerifier: 'v~', redirectUri: 'http://127.0.0.1:37421/callback' };

const fetches = (answers: Answer[], ...inputs: object[]): [LinearCredential, Step[], Answer[]] =>
  [apiKey, (inputs.length > 0 ? inputs : [input()]).map((one): Step => ['fetch', one, ['uuid-1']]), answers];
const variants: object[] = [
  issue, plain, { ...issue, id: 'uuid-2', title: '', assignee: null }, { ...issue, assignee: { name: 'Dana Park', displayName: '' } }, { ...issue, assignee: { name: '', displayName: '' } },
  { ...issue, state: { id: 'unlisted', name: 'Odd', type: 'invented' } }, ...states.map((state) => ({ ...plain, state: { ...state, name: state.id } })),
  { ...issue, cycle: { number: 7, name: ' Launch week ' }, estimate: 1 }, { ...issue, cycle: { number: 7, name: '  ' }, estimate: 0.5 }, { ...issue, estimate: 0, description: '' },
  ...[1, 3, 4, 5, -1, 2.5].map((priority) => ({ ...plain, priority, priorityLabel: 'Label' })), { ...plain, priority: 1, priorityLabel: '' }, { ...plain, project: { name: '' } },
];

export default {
  'linear-requests': {
    call,
    now: NOW,
    inputs: [
      fetches([team(), page(variants)]), fetches([data({ teams: { nodes: [{ id: 't', key: 'ENG', name: 'E', states: { nodes: [] } }] } }), fixture]),
      fetches([team(), page([], true, 'cursor-2'), page([], true, 'cursor-3'), page([issue])], input({ since: '2026-11-01T00:00:00.000Z', perPage: 20 }), input({ since: '2026-11-01T00:00:00.000Z', page: 2 }), input({ since: '2026-11-01T00:00:00.000Z', page: 3 })),
      fetches([team(), page([], true, 'a'), page([], true, 'b')], input(), input({ page: 3 }), input({ page: 2, since: 'other' }), input({ page: 2, since: '' })),
      fetches([team(), page([], true, 'a'), team(), page([])], input(), input(), input({ page: 2 })), fetches([team(), page([], true, null), page([], true, '')], input(), input({ page: 2 })),
      fetches([team(), page([], true, '')], input(), input({ page: 2 })),
      fetches([team(), data({ issues: { nodes: [], pageInfo: { hasNextPage: true } } })], input(), input({ page: 2 })), fetches([team(), data({ issues: { nodes: [], pageInfo: { hasNextPage: false } } })]), fetches([data({ teams: { nodes: [] } })]), fetches([team()], input({ page: 2 })),
      ...[null, { issues: null }, { issues: { nodes: [], pageInfo: null } }, { issues: { nodes: null, pageInfo: {} } }, { issues: { nodes: [{ ...issue, state: null }], pageInfo: {} } }, { issues: { nodes: [{ ...issue, labels: null }], pageInfo: {} } }]
        .map((answer) => fetches([team(), data(answer)])),
      ...[null, { teams: null }, { teams: { nodes: [{ id: 't', name: 'x' }] } }].map((answer) => fetches([data(answer)])),
      [browser, [['check'], ['label', 'ENG']], [data({ viewer }), team()]],
      ...[
        [refused('Rate limited', 'RATELIMITED', 429, now), data({ viewer })], [json({}, 503, now), json({}, 500, now), json({}, 599, now)], [[500, 'null', now], [500, '<html>', now], data({ viewer })],
        [refused('Bad', 'INVALID_INPUT', 400)], [refused('Entity not found: Team', 'INVALID_INPUT')], [refused('', 'X', 403)], [refused(5, 6, 404)], [json({ errors: [] }, 418)], [json({ errors: [null], data: { viewer } })],
        [json({})], [json([])], [json('text')], [[200, '']], [data(null)], [data({})],
      ].map((answers): [LinearCredential, Step[], Answer[]] => [apiKey, [['check']], answers as Answer[]]),
      ...[team(), team('  '), data({ teams: { nodes: [] } }), refused('No', 'FORBIDDEN', 403), data(null)].map((answer): [LinearCredential, Step[], Answer[]] => [apiKey, [['label', 'ENG']], [answer]]),
      ...[
        data({ issue: { title: 'Speed up' } }), data({ issue: { title: '' } }), data({ issue: null }), data({}), data({ issue: {} }), data(null), data({ issue: { title: 5 } }),
        refused('ENTITY not Found: Issue', 'INVALID_INPUT'), refused('Entity not found', 'FORBIDDEN', 403), refused('No', 'AUTHENTICATION_ERROR_2'), refused('No', 'FORBIDDEN'), refused('No', 'RATELIMITED'), refused('No', 'invalid_grant', 400),
        refused('No', 'invalid_grant'), refused('No', 'invalid-grant', 400), refused('No', '', 400), refused('No', undefined, 400), refused('No', 'X', 403), refused('No', 'X', 408), refused('No', 'X', 404),
      ].map((answer): [LinearCredential, Step[], Answer[]] => [apiKey, [['issue', {}]], [answer]]),
      [apiKey, [['issue', {}]], [json({}, 502, now), json({}, 502, now), json({}, 502, now)]],
      [apiKey, [['issue', { repository: 'other' }], ['issue', { repository: null }], ['issue', { repository: '' }], ['issue', { tracker: 'github' }]], []],
      [apiKey, [['teams']], [
        data({ teams: { nodes: [{ id: '3', key: 'OPS', name: 'operations' }, { id: '1', key: 'DES', name: 'Design' }, { id: '4', key: 'E', name: '\u00c9quipe' }], pageInfo: { hasNextPage: true, endCursor: 'next' } } }),
        data({ teams: { nodes: [{ id: '2', key: 'ENG', name: 'Engineering' }, { id: '5', key: 'F', name: 'Fun' }], pageInfo: { hasNextPage: false, endCursor: 'x' } } }),
      ]],
      [apiKey, [['teams'], ['teams'], ['teams']], [data({ teams: { nodes: [], pageInfo: { hasNextPage: true, endCursor: null } } }), data({ teams: { nodes: [] } }), refused('No', 'X', 403)]],
      [apiKey, [['validate-key', 'lin_api_x'], ['validate-token', 'tok'], ['validate-key', 'x'], ['validate-key', 'x'], ['validate-key', 'x'], ['validate-key', 'x']], [
        data({ viewer }), data({ viewer: { ...viewer, displayName: '' } }), refused('Authentication required', 'AUTHENTICATION_ERROR', 401), data({ viewer: null }), data({ viewer: { ...viewer, organization: null } }), json({}, 503),
      ]],
      [apiKey, [['exchange', exchange], ['refresh', 'r&1'], ['revoke', 't 1']], [json(tokens), json({ ...tokens, scope: ['read'] }), [200, '{}']]],
      ...[
        json({ ...tokens, expires_in: 0 }), json({ ...tokens, expires_in: -5 }), json({ ...tokens, expires_in: '60' }), json({ ...tokens, expires_in: 0.0015 }), json({ ...tokens, expires_in: 1e15 }), json({ access_token: 'a' }), json({ refresh_token: 'r' }),
        json({ access_token: '', refresh_token: '' }), json(null), json([]), json(tokens, 500), [200, 'x'] as Answer, json({ error: 'invalid_grant', error_description: 'It is invalid.' }, 400), json({ error: 'invalid_grant' }, 401), json({ error: '', error_description: 5 }, 400),
      ].map((answer): [LinearCredential, Step[], Answer[]] => [apiKey, [['refresh', 'r']], [answer]]),
      [apiKey, [['revoke', 't'], ['revoke', 't'], ['revoke', 't'], ['revoke', 't']], [[400, ''], [401, ''], [500, '{}'], [204, null as never]]],
    ] as Array<[LinearCredential, Step[], Answer[]]>,
  },
  'linear-credential': {
    call: (plaintext: string) => {
      const credential = parseLinearCredential(plaintext);
      return { saved: credential && JSON.stringify(credential) };
    },
    inputs: [
      apiKey, browser, { ...apiKey, apiKey: '' }, { ...apiKey, apiKey: 5 }, { ...apiKey, organizationUrlKey: '' }, { ...apiKey, organizationUrlKey: undefined }, { ...apiKey, kind: undefined }, { ...apiKey, kind: 'oauth' },
      { ...browser, refreshToken: undefined }, { ...browser, accessToken: '' }, { ...browser, expiresAt: '' }, { ...browser, kind: 'api_key' }, { kind: 'api_key', apiKey: 'k', organizationUrlKey: 'o', userName: 1, extra: true }, null, [], 5,
    ].map((stored) => [JSON.stringify(stored)]),
  },
  'linear-authorize-url': {
    call: (redirectUri: string, challenge: string, state: string) => buildAuthorizeUrl({ redirectUri, challenge, state }),
    inputs: [['http://127.0.0.1:37421/callback', 'chal-_1', 'st&a te']],
  },
  'linear-url': {
    call: (url: string) => buildLinearLabel(parseLinearUrl(url).repository),
    inputs: [
      'https://linear.app/acme/team/ENG/all', 'http://linear.app/acme/team/eng', 'https://linear.app/acme/team/eng?view=1', 'https://linear.app/acme/team/eng#x', buildLinearTeamUrl('acme', 'DES'), 'https://linear.app/acme/team/',
      'https://linear.app/acme/team/EN-G', 'https://linear.app/a/b/team/ENG', 'https://linear.app/acme/issue/ENG-214/title', ' https://linear.app/acme/team/ENG', 'https://linear.app/acme/team/ENG\n', 'https://linear.app/a\nb/team/ENG', 'https://www.linear.app/acme/team/ENG', '',
    ].map((url) => [url]),
  },
};
