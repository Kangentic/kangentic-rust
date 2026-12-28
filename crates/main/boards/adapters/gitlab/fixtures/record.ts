// Records how the app talks to GitLab: src/main/boards/adapters/gitlab/*.
import { GitLabAdapter } from '../../../../../../src/main/boards/adapters/gitlab/adapter';
import { GitLabClient } from '../../../../../../src/main/boards/adapters/gitlab/client';
import { clearAskedGitLabScopes, withKnownScopes } from '../../../../../../src/main/boards/adapters/gitlab/credential-scopes';
import { credentialForUrl, hostNameOf, type GitLabCredential } from '../../../../../../src/main/boards/adapters/gitlab/credential-store';
import { clearGitLabRenewals, freshCredential } from '../../../../../../src/main/boards/adapters/gitlab/fresh-credential';
import { GitLabHttpError } from '../../../../../../src/main/boards/adapters/gitlab/gitlab-error';
import { clearGitLabProbeCache } from '../../../../../../src/main/boards/adapters/gitlab/instance';
import { connectGitLabToken, detectGitLabServer, signInToGitLab } from '../../../../../../src/main/boards/adapters/gitlab/ipc-handlers';
import { buildGitLabAuthorizeUrl } from '../../../../../../src/main/boards/adapters/gitlab/oauth';
import { exchangeGitLabAuthorizationCode } from '../../../../../../src/main/boards/adapters/gitlab/oauth-tokens';
import { buildGitLabLabel, parseGitLabUrl } from '../../../../../../src/main/boards/adapters/gitlab/url-parser';
import type { GitLabConnectResult } from '../../../../../../src/shared/types';
import { inOrder, outcomeOf, withAnswers, type Answer } from '../../../shared/fixtures/fake-fetch';

type Step = [method: string, ...given: unknown[]];

const NOW = '2026-11-17T12:00:00.000Z';
const COM = 'https://gitlab.com';
const OWN = 'https://git.example.com/gitlab';

const token = (site: string, more: Partial<GitLabCredential> = {}): GitLabCredential => ({ site, method: 'token', secret: 'glpat-1', account: 'dev', savedAt: NOW, scopes: ['api'], ...more });
const oauth = (more: Partial<GitLabCredential> = {}): GitLabCredential => ({ site: COM, method: 'oauth', secret: 'access-old', refreshToken: 'refresh-old', expiresAt: '2026-11-17T13:00:00.000Z', account: 'dev', savedAt: NOW, scopes: ['api'], ...more });

// The fields in the order the type declares them. The file they are saved in is encrypted, so nobody compares its text.
const asDeclared = ({ site, method, secret, refreshToken, expiresAt, account, savedAt, scopes }: GitLabCredential): GitLabCredential => ({ site, method, secret, refreshToken, expiresAt, account, savedAt, scopes });

// The same for what a screen is told.
const told = (result: GitLabConnectResult): unknown => (result.ok ? result : { ok: result.ok, code: result.code, message: result.message, site: result.site, detail: result.detail });

function call(saved: GitLabCredential[], given: Step[], answers: Answer[]): Promise<unknown> {
  clearAskedGitLabScopes();
  clearGitLabRenewals();
  clearGitLabProbeCache();
  const sites = Object.fromEntries(saved.map((credential) => [credential.site, credential]));
  const loadCredentials = async () => ({ ...sites });
  const saveCredential = async (credential: GitLabCredential) => { sites[credential.site] = credential; };
  return withAnswers(answers, async () => {
    const adapter = new GitLabAdapter({ loadCredentials, saveCredential, fetchImpl: fetch });
    const run = async ([method, first, second]: Step): Promise<unknown> => {
      const text = first as string;
      const client = () => new GitLabClient(Object.values(sites)[0], fetch);
      switch (method) {
        case 'fetch': return inOrder(await adapter.fetch(first as never, () => new Set(['gitlab.com:101'])));
        case 'check': return adapter.checkCli(text ?? undefined);
        case 'prepare': { const { label, repository, scopeKind, host } = await adapter.prepareSource(text); return { label, repository, scopeKind, host }; }
        case 'auth': { const { connected, site, account, readOnly, prefill, reason } = await adapter.getAuthStatus(text ?? undefined); return { connected, site, account, readOnly, prefill, reason }; }
        case 'issue': return adapter.getIssue(first as never);
        case 'keep': return adapter.keepSignInAlive(Date.parse(text));
        case 'fresh': return asDeclared(await freshCredential(first as GitLabCredential, { fetchImpl: fetch, save: saveCredential }, { force: second as boolean }));
        case 'scopes': return asDeclared(await withKnownScopes(first as GitLabCredential, { fetchImpl: fetch, load: loadCredentials, save: saveCredential }));
        case 'saved': return Object.values(sites).map(asDeclared);
        case 'detect': return detectGitLabServer(text, fetch);
        case 'connect': return told(await connectGitLabToken(first as never, fetch, saveCredential));
        case 'sign-in': return told(await signInToGitLab(text, { signIn: async () => second as never, fetchImpl: fetch, save: saveCredential }));
        case 'exchange': { const { accessToken, refreshToken, expiresAt, scopes } = await exchangeGitLabAuthorizationCode(first as never, fetch); return { accessToken, refreshToken, expiresAt, scopes }; }
        case 'paginate': return client().paginate(text, { state: 'all' });
        case 'send': return client().send(text, second as never);
        case 'text': return client().requestText(text);
        default: throw new Error(method);
      }
    };
    const outcomes: unknown[] = [];
    for (const step of given) {
      outcomes.push(await outcomeOf(async () => {
        try {
          return await run(step);
        } catch (error) {
          if (error instanceof GitLabHttpError) Object.assign(error, { code: error.providerMessage });
          throw error;
        }
      }));
    }
    return outcomes;
  });
}

const json = (value: unknown, status = 200, headers?: Record<string, string>): Answer => [status, JSON.stringify(value), headers];
const refused = (status: number, message?: string): Answer => json(message === undefined ? {} : { message }, status);
const project = json({ id: 7, path_with_namespace: 'Acme/web' });
const group = json({ id: 9, full_path: 'acme' });
const none = refused(404, '404 Not Found');
const more = (value: unknown, next = '2'): Answer => json(value, 200, { 'x-next-page': next });

const web = `${COM}|acme/web`;
const fetchOf = (repository: string, extra: object = {}): Step => ['fetch', { source: 'gitlab', repository, page: 1, perPage: 50, ...extra }];
const list = (name: unknown, position?: unknown) => ({ id: 1, label: { name }, position });
const boards = [
  { id: 5, name: 'Zebra', lists: [list('Never')] },
  { id: 12, name: 'development', lists: [list('Review', 1), list('Doing', 0), list('', 2), { id: 4, label: null }, list('Last', 3), list('First')] },
  { id: 3, name: 'Development', lists: [list('Small id')] },
];
const secret = '0123456789abcdef0123456789abcdef';
const issue = {
  id: 101, iid: 4, project_id: 7, title: ' Fix it ', state: 'opened', labels: ['bug', 'Doing', 'Review'], assignees: [{ username: 'dana' }, { username: '' }, {}, { username: 'sam' }], assignee: { username: 'old' },
  description: ` See ![shot](/uploads/${secret}/a%20b.png){width=600 height=400} and [log](/uploads/${secret}/x.log)\n/uploads/${secret}/bare.txt "/uploads/${secret}/q.txt" x/uploads/${secret}/no.txt ![b](https://cdn.example.com/b.png){}\u00a0/uploads/0123/short.png\n`,
  milestone: { title: ' v1 ' }, iteration: { title: ' ', start_date: '2026-11-01', due_date: '2026-11-14' }, weight: 3, due_date: '2026-12-01', web_url: `${COM}/acme/web/-/issues/4`, created_at: '2026-11-10T09:30:00.000Z', updated_at: '2026-11-12T15:07:00.000Z',
  type: 'ISSUE', issue_type: 'incident', references: { short: '#4', relative: 'web#4', full: 'acme/web#4' },
};
const issues = [
  issue,
  { id: 102, iid: 5, title: 'Closed', state: 'closed', labels: ['Review'], description: null, web_url: `${COM}/acme/web/-/issues/5`, created_at: 'a', updated_at: 'b', type: null, issue_type: 'test_case', references: null, weight: 0 },
  { id: 103, iid: 6, title: 'Few', state: 'opened', labels: ['Review'], description: `![a](/uploads/${secret}/a.png)`, web_url: `${COM}/acme/web/-/issues/6`, created_at: 'a', updated_at: 'b', type: 'key_result_x', assignees: [], assignee: { username: 'sam' }, iteration: { title: ' Sprint 4 ' }, milestone: { title: ' ' } },
  { id: 104, iid: 7, title: 'None', state: 'opened', description: `![a](/uploads/${secret}/a.png)`, web_url: 'https://other.example.com/x', created_at: 'a', updated_at: 'b', assignees: null, iteration: { start_date: '2026-11-01' }, references: { full: 'no number', relative: '' } },
  { id: 105, iid: 8, title: 'Task', state: 'opened', labels: [], description: '', web_url: `${COM}/-/x`, created_at: 'a', updated_at: 'b', type: 'Task', references: { full: '#8' } },
];
const link = (extra: object = {}) => ({ tracker: 'gitlab', issueId: '4', displayId: '#4', repository: 'acme/web', url: `${COM}/acme/web/-/issues/4`, ...extra });
const version = json({ message: '401 Unauthorized' }, 401);
const user = json({ id: 1, username: 'dana' });
const connect = (site: string, given = ' glpat-new '): Step => ['connect', { site, token: given }];
const tokens = json({ access_token: 'access-new', refresh_token: 'refresh-new', expires_in: 3600.5, scope: ' api  read_user ' });
const soon = '2026-11-17T12:05:00.000Z';

export default {
  'gitlab-requests': {
    call,
    now: NOW,
    inputs: ([
      // Pages of issues.
      [[token(COM)], [fetchOf(web), fetchOf(web, { page: 2 }), fetchOf(web, { page: 1, since: '2026-11-12T15:07:00.000Z', perPage: 500 })], [project, json(boards), more(issues), json(issues.slice(0, 1)), project, json([]), more([], ' ')]],
      [[token(COM)], [fetchOf(`${web}|board=5`), fetchOf(`${web}|board=5`, { page: 2 }), fetchOf(`${web}|board=99`, { perPage: 0 })], [project, json(boards), json([]), json([issue]), project, json(boards), json([issue])]],
      // Issues in the lists of a board.
      [[token(COM)], [fetchOf(`${web}|board=12`)], [project, json(boards), json(issues)]],
      [[token(COM)], [fetchOf(web)], [project, json(boards), json([{ ...issue, labels: ['Doing', 'Small id'] }])]],
      // A server inside another one's address: the sign-in of the exact server counts.
      [[token(OWN, { secret: 'inner' }), token('https://git.example.com', { secret: 'outer' })], [fetchOf('https://git.example.com|gitlab/web')], [project, json([]), json([])]],
      [[token(COM)], [fetchOf(`${COM}|acme`, { perPage: 5 }), fetchOf(`${COM}|acme`, { perPage: 6, page: 2 })], [none, group, more(boards.slice(0, 1)), json(boards.slice(1)), json(issues), json(issues)]],
      [[token(OWN)], [fetchOf(`${OWN}|acme/web`), fetchOf('https://git.example.com|gitlab/acme/web')], [project, refused(403), json([{ ...issue, web_url: `${OWN}/acme/web/-/issues/4`, references: null }]), project, none, json([])]],
      [[token(COM)], [fetchOf(web), fetchOf(web), fetchOf(web), fetchOf(web)], [project, json([{ id: 1 }]), json([]), project, json([{ id: 2, name: 'b', lists: null }, { id: 1, name: null, lists: [] }]), json([]), project, json({}), project, refused(400, 'boards')]],
      ...[none, refused(401), refused(401, '401 Unauthorized'), refused(403, '403 Forbidden'), refused(400), [200, '<html>'] as Answer].map((answer) => [[token(COM)], [fetchOf(web)], answer === none ? [none, none] : [answer]]),
      [[token(COM)], [fetchOf(web)], [json({}, 429, { 'retry-after': '1' }), project, json([]), json([])]],
      [[token(COM)], [fetchOf(web)], [refused(500), refused(502), refused(503, 'down')]],
      [[token(COM)], [fetchOf(`${OWN}|a/b`), fetchOf('nonsense'), fetchOf('https://gitlab.com|')], []],
      // What GitLab says is wrong.
      ...[{ message: ['a', '', 5, 'b'] }, { message: [], error: 'e' }, { message: { title: ['is too long', null, 5, ['x', null]], base: 'bad', n: null, o: {}, t: true } }, { message: {}, error: 'e' }, { error: 'e', error_description: 'd', message: 'm' }, { error: '', message: '' }, { message: 5 }, null, 'text', [1]].map((body) => [[token(COM)], [['paginate', '/x']], [json(body, 422)]]),
      // The client by itself, which pull requests use.
      [[token(COM)], [['paginate', '/projects/7/jobs'], ['paginate', '/x'], ['send', '/projects/7/merge_requests', { title: 'A', draft: true }], ['send', '/x', {}], ['send', '/x', {}], ['text', '/projects/7/jobs/1/trace'], ['text', '/x'], ['text', '/x']], [
        more([1, 2]), more([3], ''), json({}), json({ iid: 3 }, 201), refused(500, 'once'), [200, 'no json'], [200, 'line\none'], none, refused(500), refused(500), refused(403),
      ]],
      // Whether it is set up.
      [[token(COM)], [['check'], ['check', ''], ['check', web], ['check', web], ['check', web], ['check', web], ['check', `${OWN}|a`], ['check', 'nonsense']], [user, refused(401), refused(401, 'Token expired'), refused(403)]],
      [[], [['check'], ['check', web]], []],
      // New sources.
      [[token(COM)], [['prepare', web], ['prepare', `${COM}|acme`], ['prepare', `${web}|board=12`], ['prepare', `${web}|board=13`], ['prepare', `${web}|board=14`], ['prepare', `${web}|board=15`], ['prepare', web], ['prepare', web], ['prepare', web], ['prepare', 'nonsense'], ['prepare', `${OWN}|a/b`]], [
        project, none, json({ id: 9 }), project, json({}), project, none, project, refused(403, 'no boards'), project, refused(401), none, none, refused(401), none, refused(400),
      ]],
      [[token(OWN)], [['prepare', 'https://git.example.com|gitlab/acme/web'], ['prepare', `${OWN}|acme/web`], ['prepare', 'https://git.example.com|gitlab'], ['prepare', 'https://git.example.com|other/x']], [json({ id: 7 }), project]],
      // Who is signed in.
      [[token(COM), token(OWN, { scopes: undefined })], [['auth'], ['auth', ' '], ['auth', web], ['auth', 'gitlab.com/acme/web'], ['auth', `${OWN}/acme/web`], ['auth', `${OWN}/acme/web`], ['saved'], ['auth', 'nonsense link']], [json({ scopes: ['read_api', 5] })]],
      [[token(COM, { scopes: undefined })], [['auth', web], ['auth', web], ['saved']], [none]],
      [[token(COM, { scopes: undefined })], [['auth', web], ['auth', web], ['saved']], [refused(401)]],
      [[], [['auth'], ['auth', web], ['auth', 'https://git.example.com/gitlab/acme/web'], ['auth', 'https://git.example.com/gitlab/acme/web'], ['auth', 'https://github.com/acme/web'], ['auth', 'https://sso.example.com/x']], [none, version, none, none, [401, '<html>']]],
      // Which server.
      [[], [['detect', 'gitlab.com/x'], ['detect', 'HTTP://GitLab.com'], ['detect', 'Git.example.com/gitlab/'], ['detect', 'git.example.com/gitlab'], ['detect', 'a.example.com'], ['detect', 'a.example.com'], ['detect', 'b.example.com:8443'], ['detect', 'b.example.com:8443'], ['detect', 'http://c.example.com'], ['detect', 'http://c.example.com'], ['detect', 'd.example.com'], ['detect', ''], ['detect', 'ftp://x']], [
        none, version, json({ version: '17.6' }), json({ message: 'Unauthorized' }, 401), refused(502), json({ version: 17 }), json(null),
      ]],
      // What the token may do.
      [[token(COM, { scopes: undefined, account: 'renamed' })], [['scopes', token(COM, { scopes: undefined })], ['scopes', token(COM, { scopes: undefined })], ['scopes', token(COM, { scopes: undefined, secret: 'other' })], ['scopes', token(COM, { scopes: [] })], ['saved']], [json({ scopes: ['read_api'] }), json({ scopes: ['api'] })]],
      [[oauth({ scopes: undefined })], [['scopes', oauth({ scopes: undefined })], ['saved']], [json({ scope: ['api', 'openid'] })]],
      ...[[200, 'text'] as Answer, json({ scope: 'api' }), json(null), refused(403), refused(500), refused(401)].map((answer) => [[oauth({ scopes: undefined })], [['scopes', oauth({ scopes: undefined })], ['scopes', oauth({ scopes: undefined })], ['saved']], [answer]]),
      ...[json({}), json(null), [200, 'text'] as Answer].map((answer) => [[token(COM, { scopes: undefined })], [['scopes', token(COM, { scopes: undefined })], ['scopes', token(COM, { scopes: undefined })], ['saved']], [answer]]),
      // One issue or merge request.
      [[token(COM), token(OWN)], [['issue', link()], ['issue', link({ pullRequest: true })], ['issue', link({ url: `${OWN}/a/-/issues/4` })], ['issue', link({ url: 'https://other.example.com/a' })], ['issue', link({ tracker: 'github' })], ['issue', link({ repository: null })], ['issue', link({ repository: '' })]], [json({ title: 'The title' }), json({ title: '' }), none]],
      ...[refused(401), refused(403), refused(408), refused(400, 'no'), [200, '<html>'] as Answer, json({}), json(null)].map((answer) => [[token(COM)], [['issue', link()]], [answer]]),
      // New sign-ins.
      [[], [connect('gitlab.com'), ['saved'], connect('gitlab.com/', ' '), connect(''), connect('gitlab.com'), connect('gitlab.com'), connect('gitlab.com'), connect('gitlab.com'), ['saved']], [user, json({ scopes: ['api'] }), refused(401, '401 Unauthorized'), json({ error: 'insufficient_scope', error_description: 'More' }, 403), refused(403), refused(404)]],
      [[], [connect('git.example.com/gitlab'), ['saved'], connect('git.example.com/gitlab'), connect('github.com')], [version, user, none, user, refused(401), none]],
      [[], [connect('gitlab.com')], [json(null)]],
      [[], [connect('gitlab.com')], [refused(502), refused(502), refused(502)]],
      [[], [connect('gitlab.com')], [[200, '<html>']]],
      [[], [
        ['sign-in', 'https://git.example.com', null], ['sign-in', '', null], ['sign-in', 'gitlab.com', { ok: false, cancelled: true }], ['sign-in', 'gitlab.com', { ok: false, cancelled: false, error: 'GitLab sign-in timed out.' }],
        ['sign-in', 'http://gitlab.com/', { ok: true, tokens: { accessToken: 'a', refreshToken: 'r', expiresAt: soon, scopes: ['api'] } }], ['saved'], ['sign-in', 'gitlab.com', { ok: true, tokens: { accessToken: 'b', refreshToken: 's', expiresAt: soon } }], ['saved'],
      ], [user, user, json({ scope: ['api'] })]],
    ] as Array<[GitLabCredential[], Step[], Answer[]]>),
  },
  'gitlab-renewals': {
    call,
    now: NOW,
    inputs: (() => {
      const old = oauth({ expiresAt: soon });
      const fresh = (credential: GitLabCredential, force = false): Step => ['fresh', credential, force];
      const kept = (site: string, extra: Partial<GitLabCredential> = {}) => oauth({ site, savedAt: '2026-11-01T00:00:00.000Z', ...extra });
      const code = { code: 'the code', codeVerifier: 'verifier', redirectUri: 'http://127.0.0.1:50000/callback' };
      return [
        [[token(COM)], [fresh(token(COM), true), fresh(oauth()), fresh(oauth({ expiresAt: '2026-11-17T12:05:00.001Z' })), fresh(oauth({ refreshToken: undefined }), true), fresh(oauth({ expiresAt: undefined }), true)], []],
        [[old], [fresh(old), ['saved'], fresh(old), fresh(old, true), fresh(oauth({ refreshToken: 'refresh-new' }), true), ['saved']], [tokens, json({ access_token: 'access-3', refresh_token: 'refresh-3' })]],
        [[old], [fresh(oauth({ expiresAt: 'nonsense' })), ['saved']], [json({ access_token: 'a', refresh_token: 'r', expires_in: 0, scope: ' ' })]],
        [[], [fresh(old)], [json({ access_token: '', refresh_token: '', expires_in: '5' })]],
        ...[json({ error: 'invalid_grant', error_description: 'It is revoked.' }, 400), json({ error: 'invalid_grant' }, 401), refused(400), refused(403, 'm'), refused(500), json({ error: 'e' }, 429, { 'retry-after': '3' }), json({ access_token: 'a' }), json(null), [200, 'text'] as Answer].map((answer) => [[old], [fresh(old), ['saved']], [answer]]),
        [[old], [fetchOf(web), ['saved']], [tokens, project, json([]), json([])]],
        [[old], [fetchOf(web)], [refused(400)]],
        [[old], [['prepare', web], ['check', web], ['issue', link()]], [refused(500), refused(400), refused(400)]],
        [[
          kept('https://a.example.com'), oauth({ site: 'https://recent.example.com', savedAt: '2026-11-16T00:00:00.000Z' }), token('https://token.example.com', { savedAt: '2026-01-01T00:00:00.000Z' }),
          kept('https://refused.example.com'), kept('https://down.example.com'), kept('https://last.example.com', { savedAt: 'nonsense' }), kept('https://none.example.com', { refreshToken: undefined }),
        ], [['keep', NOW], ['saved'], ['keep', '2026-11-20T00:00:00.000Z']], [tokens, refused(400), refused(502, 'down'), tokens, refused(401), refused(401)]],
        [[], [['exchange', code], ['exchange', code]], [tokens, json({ error: 'invalid_grant' }, 400)]],
      ] as Array<[GitLabCredential[], Step[], Answer[]]>;
    })(),
  },
  'gitlab-source': {
    call: (text: string) => { const { repository } = parseGitLabUrl(text); return [repository, buildGitLabLabel(repository)]; },
    inputs: [
      `${COM}/acme/web`, 'gitlab.com/acme/web/', ' HTTP://GitLab.com/Acme/Web ', `${COM}/acme/web/-/issues/4`, `${COM}/acme/web/-/boards/12?x=1`, `${COM}/groups/acme/-/boards/7`, `${COM}/groups/acme/sub`, `${COM}/groups`, `${COM}/groups/`, `${COM}/acme/web/-`, `${COM}/acme/web/-/`, `${COM}/acme//web`, `${COM}//acme/web`, 'http://Git.Example.com:8080/gitlab/a/b',
      `${COM}/-/boards/3`, `${COM}/explore`, `${COM}/Explore/x`, `${COM}/api/v4`, `${COM}/`, COM, `${COM}/a%20b/c`, `${COM}/a%7Cb`, `${COM}/a%zz`, `${COM}/a%2Fb`, `${COM}/%C3%A9t%C3%A9/web`, 'ftp://gitlab.com/a', '', '  ', 'https://', 'exa mple', 'acme', `${COM}/a/-/boards/x`, `${COM}/a/-/boards/12x`, `${COM}/a-/boards/12`,
    ].map((text) => [text]),
  },
  'gitlab-authorize-url': { call: buildGitLabAuthorizeUrl, inputs: [[{ redirectUri: 'http://127.0.0.1:50000/callback', challenge: 'chal-lenge_1', state: 'a b+/=' }]] },
  'gitlab-credential-for': {
    call: (sites: string[], url: string) => credentialForUrl(Object.fromEntries(sites.map((site) => [site, token(site)])), url)?.site ?? null,
    inputs: ['https://git.example.com', 'https://GIT.example.com/GitLab/a/b', 'https://git.example.com/gitlabs', 'https://git.example.com/gitlab', 'https://git.example.com.evil.example/x', 'http://git.example.com/x', '']
      .map((url): [string[], string] => [['https://git.example.com', OWN, 'https://Git.example.com/GitLab', COM], url]),
  },
  'gitlab-host-name': { call: hostNameOf, inputs: ['https://GitLab.Example.com:8443/team', COM, 'not a url', ''].map((site) => [site]) },
};
