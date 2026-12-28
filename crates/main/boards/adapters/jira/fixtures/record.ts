// Records how the app talks to Jira: src/main/boards/adapters/jira/*.
import { JiraAdapter } from '../../../../../../src/main/boards/adapters/jira/adapter';
import { JiraClient } from '../../../../../../src/main/boards/adapters/jira/client';
import type { JiraSiteCredential } from '../../../../../../src/main/boards/adapters/jira/credential-store';
import { connectJiraSite } from '../../../../../../src/main/boards/adapters/jira/ipc-handlers';
import { splitOrderBy, withUpdatedSince } from '../../../../../../src/main/boards/adapters/jira/jql';
import { buildJiraAuthorizeUrl, describeSignInError, resolveCloudId } from '../../../../../../src/main/boards/adapters/jira/oauth';
import { freshJiraCredential, keepJiraSignInsAlive, parseAtlassianTokenAnswer } from '../../../../../../src/main/boards/adapters/jira/oauth-tokens';
import { detectDeployment, normalizeSiteBase, siteLabel } from '../../../../../../src/main/boards/adapters/jira/site';
import { buildJiraLabel, parseJiraInput } from '../../../../../../src/main/boards/adapters/jira/url-parser';
import { inOrder, outcomeOf, withAnswers, type Answer } from '../../../shared/fixtures/fake-fetch';

type Step = [method: string, ...given: unknown[]];

const NOW = '2026-11-17T12:00:00.000Z';
const CLOUD = 'https://acme.atlassian.net';
const SERVER = 'https://jira.example.com/jira';

const signIn = (more: Partial<JiraSiteCredential> = {}): JiraSiteCredential => ({
  site: CLOUD, deployment: 'cloud', method: 'api-token', email: 'dev@example.com', secret: 'token-value', account: 'dev@example.com', savedAt: NOW, ...more,
});
const cloud = signIn();
const scoped = signIn({ cloudId: 'cloud-123', viaGateway: true });
const pat: JiraSiteCredential = { site: SERVER, deployment: 'datacenter', method: 'pat', secret: 'pat-1', account: 'dpark', savedAt: NOW };
const password: JiraSiteCredential = { site: 'http://10.0.0.5:8080', deployment: 'datacenter', method: 'password', username: 'dpärk', secret: 'pä:ss', account: 'dpark', savedAt: NOW };

function steps(run: (step: Step) => unknown, given: Step[], answers: Answer[]): Promise<unknown> {
  return withAnswers(answers, async () => {
    const outcomes: unknown[] = [];
    for (const step of given) outcomes.push(await outcomeOf(() => run(step)));
    return outcomes;
  });
}

function call(saved: JiraSiteCredential[], given: Step[], answers: Answer[]): Promise<unknown> {
  const loadCredentials = async () => Object.fromEntries(saved.map((credential) => [credential.site, credential]));
  let adapter: JiraAdapter | undefined;
  return steps(([method, first, second]) => {
    // Made here, because it takes the network that is there at that time.
    adapter ??= new JiraAdapter({ loadCredentials });
    const text = first as string;
    switch (method) {
      case 'fetch': return adapter.fetch(first as never, () => new Set(['10001'])).then(inOrder);
      case 'check': return adapter.checkCli(text ?? undefined);
      case 'prepare': return adapter.prepareSource(text);
      case 'ids': return adapter.listExternalIds({ source: 'jira', repository: text });
      case 'hydrate': return adapter.hydrateForImport(text, second as never);
      case 'issue': return adapter.getIssue(first as never);
      case 'auth': return adapter.getAuthStatus(text ?? undefined).then(({ connected, account, reason, site, prefill, signInAvailable }) => ({ connected, account, reason, site, prefill, signInAvailable }));
      case 'detect': return Promise.resolve().then(async () => { const site = normalizeSiteBase(text); return { site, deployment: await detectDeployment(site) }; });
      case 'cloud-id': return resolveCloudId(text, 'access-1', fetch);
      case 'connect': {
        const kept: JiraSiteCredential[] = [];
        return connectJiraSite(first as never, fetch, async (credential) => { kept.push(credential); }).then((result) => ({ result, saved: kept.map(asDeclared) }));
      }
      default: throw new Error(method);
    }
  }, given, answers);
}

// The fields in the order the type declares them. The file they are saved in is encrypted, so nobody compares its text.
const asDeclared = ({ site, deployment, method, email, username, secret, cloudId, viaGateway, account, savedAt }: JiraSiteCredential): JiraSiteCredential => ({ site, deployment, method, email, username, secret, cloudId, viaGateway, account, savedAt });

const oauth = (site: string, more: Partial<JiraSiteCredential> = {}): JiraSiteCredential => ({
  site, deployment: 'cloud', method: 'oauth', secret: 'access-old', refreshToken: 'refresh-old', expiresAt: '2026-11-17T13:00:00.000Z', cloudId: 'cloud-123', viaGateway: true, account: 'dana@acme.example', savedAt: NOW, ...more,
});

function renew(saved: JiraSiteCredential[], given: Step[], answers: Answer[]): Promise<unknown> {
  const sites = Object.fromEntries(saved.map((credential) => [credential.site, credential]));
  const store = {
    loadCredentials: async () => ({ ...sites }),
    saveCredential: async (credential: JiraSiteCredential) => { sites[credential.site] = credential; },
  };
  return steps(async ([method, first, second]) => {
    try {
      if (method === 'keep') return await keepJiraSignInsAlive({ ...store, fetchImpl: fetch, now: () => Date.parse(first as string) });
      if (method === 'saved') return Object.values(sites);
      return await freshJiraCredential(first as JiraSiteCredential, { force: second as boolean }, { ...store, fetchImpl: fetch });
    } catch (error) {
      if (error instanceof Error && 'oauthError' in error) Object.assign(error, { code: error.oauthError ?? undefined });
      throw error;
    }
  }, given, answers);
}

const json = (value: unknown, status = 200, headers?: Record<string, string>): Answer => [status, JSON.stringify(value), headers];
const refused = (status: number, message?: string): Answer => json(message === undefined ? {} : { errorMessages: [message] }, status);
const page = (issues: unknown, more: object = {}): Answer => json({ issues, ...more });
const ids = (...all: string[]) => all.map((id) => ({ id }));

const fetchOf = (repository: string, more: object = {}): Step => ['fetch', { source: 'jira', repository, page: 1, perPage: 50, ...more }];
const project = `${CLOUD}::project::ENG`;
const jql = `${CLOUD}::jql::project = ENG ORDER BY rank`;
const board = `${CLOUD}::board::12`;
const filter = `${CLOUD}::filter::10021`;
const serverJql = `${SERVER}::jql::project = ENG`;
const since = '2026-11-12T15:07:00.000Z';

const file = (id: unknown, more: object = {}) => ({ id, filename: `${id}.log`, size: 2048, content: `${CLOUD}/rest/api/3/attachment/content/${id}`, ...more });
const issue = {
  id: '10001', key: 'ENG-142',
  fields: {
    summary: ' Retry webhook \u{1f680} ', status: { id: '10002', name: 'Code Review', statusCategory: { key: 'indeterminate' } }, issuetype: { name: 'Bug' }, priority: { name: 'High' }, labels: ['backend', '', null, 5, 'web'], assignee: { displayName: 'Dana Park' },
    duedate: '2026-12-01', created: '2026-11-10T09:30:00.000+0000', updated: '2026-11-12T15:07:00.000-0530',
    attachment: [file('20001'), file('20002'), file('20003', { filename: undefined, size: undefined }), file(20004), file('20005', { content: null }), file('20006')],
  },
  renderedFields: { description: '<p>Fails after <b>10 seconds</b>.</p><p><img src="/rest/api/3/attachment/content/20002" alt="shot.png"><IMG SRC=\'/secure/thumbnail/20006/x.png\'></p><a href="//cdn.example.com/x">x</a> <a href="/browse/ENG-1">ENG-1</a><a data-href="/no">n</a>' },
};
const issues = [
  issue, { id: '1' }, { id: '2', key: '', fields: null, renderedFields: null },
  { id: '3', key: 'ENG-3', fields: { summary: '  ', status: null, issuetype: { name: '' }, priority: null, labels: null, assignee: { displayName: null }, duedate: '', created: 'nonsense', updated: null, attachment: null }, renderedFields: { description: null } },
  { id: '4', key: 'ENG-4', fields: { summary: null, status: { name: 'Done', statusCategory: { key: 'done' } }, created: '2026-11-10', updated: '2026-11-10T09:30:00Z', attachment: [] }, renderedFields: { description: '' } },
  { id: '5', fields: { status: { id: '10000', statusCategory: null }, updated: '2026-11-10T09:30:00.000+01:00' } },
];
const columns = json({ columnConfig: { columns: [{ name: 'To Do', statuses: [{ id: '10000' }] }, { name: '', statuses: [{ id: '10002' }] }, { statuses: null }, { name: 'In Review', statuses: [{ id: 7 }, {}, { id: '10002' }] }, { name: 'Empty' }] } });

const toImport = (externalId: string, body = '') => ({ externalId, externalUrl: `${CLOUD}/browse/ENG-${externalId}`, title: `Issue ${externalId}`, body, labels: [], assignee: null });
const comment = (author: unknown, renderedBody: unknown, created: unknown = '2026-11-10T09:30:00.000+0000') => ({ author, created, renderedBody });
const link = (more: object = {}) => ({ tracker: 'jira', issueId: 'ENG-12', displayId: 'ENG-12', repository: CLOUD, url: `${CLOUD}/browse/ENG-12`, ...more });
const connect = (more: object = {}): Step => ['connect', { site: 'acme.atlassian.net', method: 'api-token', email: ' dana@acme.example ', secret: ' token ', ...more }];
const own = (more: object = {}): Step => connect({ site: 'jira.example.com/jira/browse/ENG', method: 'pat', email: undefined, ...more });
const info = (deploymentType: unknown): Answer => json({ deploymentType });

export default {
  'jira-requests': {
    call,
    now: NOW,
    inputs: ([
      // Pages of a search at Atlassian, which has cursors.
      [[cloud], [fetchOf(project), fetchOf(project, { page: 2 }), fetchOf(project, { page: 3 }), fetchOf(project, { page: 2 })], [page(issues, { nextPageToken: 'a=1&b', isLast: false }), page([issue], { nextPageToken: 'c' }), page([], { isLast: true })]],
      [[cloud], [fetchOf(jql), fetchOf(jql, { page: 2 })], [page([], { nextPageToken: 'x', isLast: true, total: 90 })]],
      [[cloud], [fetchOf(jql), fetchOf(jql)], [page([issue], { startAt: 5, total: 6 }), page([issue], { startAt: 5, total: 7 })]],
      [[cloud], [fetchOf(jql), fetchOf(jql), fetchOf(jql), fetchOf(jql, { page: 2 })], [page([issue], { nextPageToken: null, total: 9 }), page([issue], { nextPageToken: '', isLast: false }), page([issue], { total: 9 })]],
      [[scoped], [fetchOf(jql, { perPage: 10 })], [page([issue], { isLast: true })]],
      // Pages of a server that counts.
      [[pat], [fetchOf(serverJql), fetchOf(serverJql, { page: 2 }), fetchOf(serverJql, { page: 3 }), fetchOf(serverJql, { page: 1 }), fetchOf(serverJql, { page: 2 })], [page([issue, issues[1]], { total: 3 }), page([issues[3]], { total: 3 }), page([], { total: 40 })]],
      [[pat], [fetchOf(serverJql), fetchOf(serverJql, { page: 2 })], [page([issue])]],
      [[password], [fetchOf(`${password.site}::project::OPS`)], [page([issue], { total: 1 })]],
      // Boards, with their columns.
      [[cloud], [fetchOf(board), fetchOf(board, { page: 2 }), fetchOf(board, { page: 1 })], [columns, page(issues, { total: 9 }), page([issue], { total: 9 }), json({}), page([issue], { total: 1 })]],
      [[cloud], [fetchOf(board), fetchOf(board), fetchOf(board)], [refused(404), page([issue], { total: 1 }), json(null), json({ columnConfig: { columns: [null] } })]],
      [[cloud], [fetchOf(board, { since }), fetchOf(board, { since, page: 2 }), fetchOf(board, { since: 'nonsense' })], [json({ timeZone: 'America/New_York' }), columns, page([issue], { total: 5 }), page([issue], { total: 5 }), json({}), json({}), page([], { total: 0 })]],
      // What changed since.
      [[cloud], [fetchOf(jql, { since }), fetchOf(jql, { since }), fetchOf(jql, { since: '' }), fetchOf(jql, { since })], [json({ timeZone: 'Asia/Tokyo' }), page([], { isLast: true }), json({ timeZone: 'Not/AZone' }), page([]), page([]), json(null)]],
      [[cloud], [fetchOf(jql, { since })], [refused(401)]],
      // Filters.
      [[cloud], [fetchOf(filter), fetchOf(filter, { page: 2 }), fetchOf(filter), fetchOf(filter), fetchOf(filter), fetchOf(filter)], [json({ jql: ' project = OPS ORDER BY created ' }), page([], { nextPageToken: 'n' }), page([]), json({ jql: ' ' }), page([]), json({}), page([]), json(null), refused(404, 'No such filter')]],
      [[pat], [fetchOf(`${SERVER}::filter::5`)], [json({ jql: 'x' }), page([], { total: 0 })]],
      // Answers that are no page.
      ...[json({}), json({ issues: null }), json(null), page([null]), page([{ id: '7', fields: { status: 'x' } }]), refused(401), refused(400, 'bad query'), refused(400, ''), json({ errors: { jql: 'bad field', other: 'x' } }, 400), json({ errorMessages: [5], errors: { a: 5 } }, 400), json({ errorMessages: [], errors: {} }, 400), json({ errors: ['first', 'second'] }, 400), json({ errors: [5, 'second'] }, 400), [400, 'plain'] as Answer, [200, '<html>Sign in</html>'] as Answer, json({ errorMessages: ['x'.repeat(2500)] }, 400)]
        .map((answer) => [[cloud], [fetchOf(jql)], [answer]]),
      [[cloud], [fetchOf(jql)], [json({}, 429, { 'retry-after': '1' }), page([])]],
      [[cloud], [fetchOf(jql)], [refused(500), refused(502), refused(503, 'down')]],
      [[], [fetchOf(jql), fetchOf('nonsense')], []],
      // Whether it is set up.
      [[cloud], [['check'], ['check', ''], ['check', project], ['check', project], ['check', project], ['check', `${SERVER}::project::A`], ['check', 'nonsense']], [json({}), refused(401), refused(403)]],
      [[], [['check'], ['check', project]], []],
      // New sources.
      [[cloud], [['prepare', board], ['prepare', board], ['prepare', project], ['prepare', project], ['prepare', filter], ['prepare', filter], ['prepare', '::jql::project = ENG'], ['prepare', jql], ['prepare', `${SERVER}::board::1`], ['prepare', 'nonsense']], [json({ name: ' ENG board ' }), json({}), json({ name: 'Engine' }), json({ name: ' ' }), json({ name: 'Mine' }), json({ name: null }), json({}), json(null)]],
      [[pat], [['prepare', '::jql::a = b'], ['prepare', `${SERVER}::project::A/B`]], [json({}), json({ name: 'A' })]],
      [[], [['prepare', '::jql::a'], ['prepare', board]], []],
      [[cloud, pat], [['prepare', '::jql::a']], []],
      ...[401, 403, 404, 400, 410].map((status) => [[cloud], [['prepare', board], ['prepare', project], ['prepare', filter], ['prepare', jql]], [refused(status), refused(status), refused(status, 'said'), refused(status)]]),
      [[scoped], [['prepare', board], ['prepare', project], ['prepare', board]], [refused(401), refused(401), json(null)]],
      [[cloud], [['prepare', jql], ['prepare', jql]], [refused(400, 'UNBOUNDED JQL queries are not allowed'), refused(400, 'said')]],
      // Every id.
      [[cloud], [['ids', jql], ['ids', jql], ['ids', jql], ['ids', board], ['ids', filter]], [page(ids('1', '2'), { nextPageToken: 'a' }), page(ids('3'), { nextPageToken: 'b', isLast: true }), page(ids('1'), { nextPageToken: 'same' }), page([], { nextPageToken: 'same' }), page([], { nextPageToken: '' }), page(ids('1', '2'), { total: 3 }), page(ids('3'), { total: 3 }), json({ jql: 'f' }), page(ids('9'), { isLast: true })]],
      [[pat], [['ids', serverJql], ['ids', serverJql], ['ids', serverJql]], [page(ids('1')), page(ids('2')), page([]), page([], { total: 5 }), refused(404, 'gone')]],
      [[], [['ids', jql]], []],
      // Comments.
      [[cloud], [['hydrate', project, [toImport('1', 'Body'), toImport('2')]]], [json({ comments: [comment({ displayName: 'Dana' }, '<p>Looks <b>good</b>.</p>'), comment({}, '<p>two</p>', null), comment(null, '<p>three</p>', 'nonsense'), comment({ displayName: ' ' }, ' '), comment({ displayName: 'x' }, null)], total: 5 }), json({ comments: [comment({ displayName: 'Dana' }, '<p>one</p>')], total: 2 }), json({ comments: [comment({ displayName: 'Sam' }, '<p>last</p>')], total: 2 })]],
      [[cloud], [['hydrate', project, ['1', '2', '3', '4', '5'].map((id) => toImport(id, 'Body'))], ['hydrate', project, []]], [refused(403), refused(404), json({}), json({ comments: [] , total: 4 }), json({ comments: [comment(null, '<p>x</p>')] })]],
      [[pat], [['hydrate', serverJql, [toImport('a/b')]], ['hydrate', serverJql, [toImport('1')]], ['hydrate', serverJql, [toImport('1')]]], [json({ comments: [comment(null, 'x')], total: 1 }), refused(401, 'no'), json(null)]],
      // One issue.
      [[cloud, pat], [['issue', link()], ['issue', link({ url: `${SERVER}/browse/ENG-12` })], ['issue', link({ url: 'https://other.example.com/browse/A-1' })], ['issue', link({ tracker: 'github' })], ['issue', link({ repository: null })], ['issue', link({ repository: '' })]], [json({ fields: { summary: 'The title' } }), json({ fields: { summary: '' } })]],
      ...[refused(404), refused(401), refused(403), refused(408), refused(400, 'no'), [200, '<html>'] as Answer, json({}), json({ fields: null }), json({ fields: { summary: null } }), json(null)].map((answer) => [[cloud], [['issue', link()]], [answer]]),
      // Who is signed in.
      [[cloud], [['auth'], ['auth', ' '], ['auth', `${CLOUD}/jira/software/projects/ENG/boards/12`], ['auth', project], ['auth', 'project = ENG'], ['auth', `${SERVER}/browse/ENG`], ['auth', 'https://acme.atlassian.net/wiki']], []],
      [[], [['auth'], ['auth', 'project = ENG'], ['auth', project]], []],
      [[password, pat], [['auth'], ['auth', 'project = ENG'], ['auth', `${password.site}::project::A`], ['auth', serverJql]], []],
      // Which Jira.
      [[], [['detect', 'acme.atlassian.net/x'], ['detect', 'jira.example.com'], ['detect', 'jira.example.com'], ['detect', 'acme.atlassian.net'], ['detect', 'acme.atlassian.net'], ['detect', 'jira.example.com'], ['detect', ''], ['detect', 'not a site']], [info('Cloud'), info('Server'), info('Cloud'), info(5), refused(403), json(null)]],
      [[], [['cloud-id', CLOUD], ['cloud-id', CLOUD], ['cloud-id', CLOUD], ['cloud-id', CLOUD], ['cloud-id', CLOUD]], [
        json([{ id: 'other', url: 'https://other.atlassian.net' }, { id: 't', url: 'https://x.example' }]), json({ cloudId: 't' }),
        json([null, 5, { id: 5, url: CLOUD }, { id: 'no', url: 'nonsense' }, { id: 'h', url: 'https://ACME.atlassian.net/' }]), refused(404),
        json([{ id: 'other', url: 'https://other.atlassian.net' }]), json({ cloudId: 'not-granted' }), json({}), json(null), refused(403),
      ]],
      // New sign-ins.
      [[], [connect(), connect(), connect(), connect({ email: '' }), connect({ secret: ' ' }), connect({ method: 'oauth' }), connect({ site: 'not a site' }), connect({ site: '' }), connect({ method: 'password' })], [info('Cloud'), json({ emailAddress: 'd@x.example', name: 'n' }), info('Cloud'), json({ emailAddress: '', name: '', displayName: '' }), info('Cloud'), json(null)]],
      [[], [own(), own(), own({ username: ' dana ' }), own({ email: 'a@b.example' }), own({ method: 'password', username: ' dana ' })], [info('Server'), json({ name: 'dpark', displayName: 'Dana' }), info('Server'), json({ displayName: 'Dana' }), info('Server'), json({}), info('Server'), json({}), info('Server'), json({})]],
      [[], [own(), own(), own(), own(), own()], [info('Server'), refused(401), info('Server'), refused(403), info('Server'), refused(404), info('Server'), [200, '<html>'], info('Server'), refused(302)]],
      [[], ['w', 'x', 'y', 'z'].map((username) => own({ method: 'password', username })), [info('Server'), json({}, 403, { 'x-seraph-loginreason': 'AUTHENTICATION_DENIED' }), info('Server'), [401, 'BASIC Authentication with passwords is off.'], info('Server'), [404, 'basic auth'], info('Server'), json({}, 401, { 'X-Seraph-LoginReason': 'AUTHENTICATED_FAILED' })]],
      [[], [connect(), connect(), connect(), connect(), connect(), connect()], [
        info('Cloud'), refused(401), json({ cloudId: 'cloud-123' }), json({ emailAddress: 'gate@x.example', name: 'n' }), info('Cloud'), refused(404), json({ cloudId: 'cloud-123' }), json({ name: 'n' }),
        info('Cloud'), refused(401), json({ cloudId: 'cloud-123' }), refused(401), info('Cloud'), refused(401), refused(404), info('Cloud'), refused(404), json({ cloudId: '' }), info('Cloud'), refused(403),
      ]],
      [[], [connect(), own()], [info('Cloud'), refused(401), json({ cloudId: 'c' }), json(null), info('Server'), refused(500), refused(500), refused(500)]],
    ] as Array<[JiraSiteCredential[], Step[], Answer[]]>),
  },
  'jira-renewals': {
    call: renew,
    now: NOW,
    inputs: (() => {
      const site = (name: string) => `https://${name}.atlassian.net`;
      const tokens = json({ access_token: 'access-new', refresh_token: 'refresh-new', expires_in: 3600.5, scope: 'x' });
      const old = oauth(CLOUD, { expiresAt: '2026-11-17T12:05:00.000Z' });
      const force = (credential: JiraSiteCredential): Step => ['fresh', credential, true];
      const fresh = (credential: JiraSiteCredential): Step => ['fresh', credential, false];
      return [
        [[cloud], [force(cloud), fresh(oauth(CLOUD)), fresh(oauth(CLOUD, { expiresAt: '2026-11-17T12:05:00.001Z' }))], []],
        [[old], [fresh(old), ['saved'], fresh(old), force(old), force(oauth(CLOUD, { refreshToken: 'refresh-new' })), ['saved']], [tokens, json({ access_token: 'access-3', refresh_token: 'refresh-3', expires_in: 1 })]],
        [[old], [fresh(oauth(CLOUD, { expiresAt: 'nonsense' })), ['saved']], [tokens]],
        [[oauth(CLOUD, { expiresAt: '2026-11-17T11:00:00.000Z', refreshToken: 'refresh-stored' })], [fresh(old), ['saved']], [tokens]],
        [[], [force(old), ['saved']], [tokens]],
        [[cloud], [force(old), ['saved']], [tokens]],
        ...[json({ error: 'invalid_grant' }, 403), json({ error: 'Not a code' }, 400), json({ error: 'x'.repeat(65) }, 400), json(null, 401), [404, 'no'] as Answer, refused(408), refused(429), refused(500), json({ access_token: 'a' }), [200, 'text'] as Answer].map((answer) => [[old], [fresh(old), ['saved']], [answer]]),
        [[
          oauth(site('old'), { savedAt: '2026-11-09T00:00:00.000Z' }), oauth(site('recent'), { savedAt: '2026-11-16T00:00:00.000Z' }), signIn({ site: site('token'), savedAt: '2026-01-01T00:00:00.000Z' }),
          oauth(site('refused'), { savedAt: '2026-11-01T00:00:00.000Z' }), oauth(site('down'), { savedAt: '2026-11-01T00:00:00.000Z' }), oauth(site('last'), { savedAt: 'nonsense' }),
        ], [['keep', NOW], ['saved'], ['keep', '2026-11-20T00:00:00.000Z']], [tokens, refused(403), refused(502), tokens, refused(400), refused(400)]],
      ] as Array<[JiraSiteCredential[], Step[], Answer[]]>;
    })(),
  },
  // Times without a zone, which are the computer's own.
  'jira-requests-new-york': {
    call,
    now: NOW,
    timeZone: 'America/New_York',
    inputs: [[[cloud], [fetchOf(jql)], [page([{ id: '1', key: 'ENG-1', fields: { created: '2026-11-10T09:30:00.000', updated: '2026-07-10T09:30:00' } }, issues[4]])]]] as Array<[JiraSiteCredential[], Step[], Answer[]]>,
  },
  'jira-renewals-new-york': {
    call: renew,
    now: NOW,
    timeZone: 'America/New_York',
    inputs: [[[], [['fresh', oauth(CLOUD, { expiresAt: '2026-11-17T07:05:00.001' }), false], ['fresh', oauth(CLOUD, { expiresAt: '2026-11-17T07:05:00.000' }), false]], [json({ access_token: 'access-new', refresh_token: 'refresh-new', expires_in: 3600 })]]] as Array<[JiraSiteCredential[], Step[], Answer[]]>,
  },
  'jira-source': {
    call: (text: string) => { const { repository } = parseJiraInput(text); return [repository, buildJiraLabel(repository)]; },
    inputs: [
      `${CLOUD}/jira/software/projects/ENG/boards/12`, `${CLOUD}/jira/software/c/projects/ENG/boards/7/backlog?selectedIssue=ENG-142`, 'https://example.com/jira/secure/RapidBoard.jspa?rapidView=12&filter=3', 'https://example.com/jira/secure/RapidBoard.jspa?rapidView=x&filter=3', `${CLOUD}/issues/?filter=10021`, `${CLOUD}/issues/?filter=-1`,
      `${CLOUD}/issues/?filter=-1&jql=project%20%3D%20ENG%20ORDER%20BY%20created`, `${CLOUD}/issues/?jql=+a+%3D+b%0a+`, `${CLOUD}/issues/?jql=+`, `${CLOUD}/browse/ENG`, `${CLOUD}/browse/ENG-142`, `${CLOUD}/browse/ENG-142/x`, `${CLOUD}/browse/ENG-x`, `${CLOUD}/browse/1ENG`, `${CLOUD}/jira/software/projects/eng_2/list`, `${CLOUD}/projects/ENG?x`, 'HTTP://Acme.Atlassian.net/browse/eng',
      'acme.atlassian.net/browse/ENG', 'jira:8080/browse/ENG-1', 'localhost:8080/secure/RapidBoard.jspa?rapidView=3', 'localhost/browse/A', 'http://jira:8080/browse/ENG-1', 'http://[::1]:8080/browse/ENG-1', 'http://10.0.0.5:80/a/b//browse/ENG-1', 'https://example.com:443/browse/A', 'jira/browse/A', 'project = ENG AND sprint in openSprints()', 'text ~ "a::board::b"',
      ' assignee = currentUser() ', 'a.b/c d', `${CLOUD}/jira/your-work`, 'http://', 'https://exa mple', '', '  ', 'https://acme.jira.com/browse/A',
    ].map((text) => [text]),
  },
  'jira-site': {
    call: (text: string) => { const site = normalizeSiteBase(text); return [site, siteLabel(site)]; },
    inputs: ['Acme.atlassian.net', ' https://jira.example.com:8443/jira/browse/ENG ', 'http://jira:8080/browse/ENG-1', 'http://10.0.0.5:8080/jira/browse/ENG-1', 'jira:8080', 'http://acme.atlassian.net', 'http://jira.example.com:8080', 'example.com/jira', 'https://example.com/jira/', 'example.com//jira//', 'acme.atlassian.net:8443/x', 'x.JIRA.com/y', 'https://example.com/a/login.jsp?x', 'https://example.com/a/rest/browse/', 'example.com?x=1', 'https://', 'not a site', '', ' '].map((text) => [text]),
  },
  'jira-jql': {
    call: (query: string, from: string | undefined, zone: string | undefined) => [splitOrderBy(query).condition, splitOrderBy(query).orderBy, withUpdatedSince(query, from, zone)],
    inputs: [
      ['project = ENG ORDER BY rank', since, 'UTC'], ['project = ENG', since, 'America/New_York'], ['', since, 'UTC'], ['project = ENG', undefined, 'UTC'], ['project = ENG', 'nonsense', 'UTC'], ['project = ENG', since, 'Not/AZone'], ['project = ENG', since, ''], ['a', since, undefined], ['a', '2026-01-01T00:04:59.000Z', 'Asia/Kolkata'],
      ['summary ~ "order by" ORDER BY created DESC', since, 'UTC'], ['ORDER BY created DESC', since, 'UTC'], ["a ~ 'x order by \\' order by' order\u00a0\n by b", since, 'UTC'], ['summary ~ "é order by" and reorder by order bye', since, 'UTC'], ['é order by x "unclosed order by', since, 'UTC'], [' a "x\\" order by" ', since, 'UTC'],
    ] as Array<[string, string | undefined, string | undefined]>,
  },
  'jira-token-answer': {
    call: (text: string) => parseAtlassianTokenAnswer(text, Date.parse(NOW)),
    inputs: [{ access_token: 'a', refresh_token: 'r', expires_in: 3600, scope: 's' }, { access_token: 'a', refresh_token: 'r', expires_in: 0.0015 }, { access_token: 'a', refresh_token: 'r', expires_in: 0 }, { access_token: 'a', refresh_token: 'r', expires_in: 1e300 }, { access_token: '', refresh_token: 'r', expires_in: 1e300 }, { access_token: 'a', refresh_token: 'r', expires_in: '3600' }, { access_token: 'a', refresh_token: 'r' }, { access_token: '', refresh_token: 'r', expires_in: 1 }, { access_token: 'a', refresh_token: '', expires_in: 1 }, { access_token: 5, refresh_token: 'r', expires_in: 1 }, null, [], 'text'].map((answer) => [JSON.stringify(answer)]).concat([['not json'], ['']]),
  },
  'jira-sign-in-error': {
    call: describeSignInError,
    inputs: [['access_denied', null], ['access_denied', ' User did not authorize '], ['access_denied', '  '], ['temporarily_unavailable', null], ['temporarily_unavailable', 'Try later'], ['server_error', null], ['other_code', null]] as Array<[string, string | null]>,
  },
  'jira-authorize-url': { call: buildJiraAuthorizeUrl, inputs: [['the-state'], ['a b.c+/=&é']] },
  'jira-client-urls': {
    call: (credential: JiraSiteCredential, url: string) => { const client = new JiraClient(credential); return [client.authorizationHeader(), client.ownsUrl(url), client.attachmentDownloadUrl('2/1', url)]; },
    inputs: [cloud, scoped, pat, password, oauth(CLOUD), signIn({ email: undefined }), signIn({ cloudId: 'c' })].flatMap((credential) => [`${CLOUD}/secure/attachment/1/a.png`, 'https://ACME.Atlassian.NET:443/a.png', 'http://acme.atlassian.net/a.png', 'https://api.atlassian.com/ex/jira/x', 'http://api.atlassian.com/x', 'https://api.atlassian.com:8443/x', 'https://jira.example.com/other', 'http://10.0.0.5:8080/a', 'http://10.0.0.5/a', 'https://acme.atlassian.net.evil.example/a.png', 'not a url'].map((url): [JiraSiteCredential, string] => [credential, url])),
  },
};
