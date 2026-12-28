// Records how the app talks to Bitbucket: src/main/boards/adapters/bitbucket/*.
import { BitbucketAdapter } from '../../../../../../src/main/boards/adapters/bitbucket/adapter';
import { BitbucketHttpError } from '../../../../../../src/main/boards/adapters/bitbucket/bitbucket-error';
import { BitbucketClient } from '../../../../../../src/main/boards/adapters/bitbucket/client';
import type { BitbucketCredential } from '../../../../../../src/main/boards/adapters/bitbucket/credential-store';
import { clearBitbucketRenewals, freshBitbucketCredential } from '../../../../../../src/main/boards/adapters/bitbucket/fresh-credential';
import { clearBitbucketProbeCache } from '../../../../../../src/main/boards/adapters/bitbucket/instance';
import { connectBitbucketToken, detectBitbucketServer, signInToBitbucket } from '../../../../../../src/main/boards/adapters/bitbucket/ipc-handlers';
import { buildBitbucketAuthorizeUrl, describeBitbucketSignInError } from '../../../../../../src/main/boards/adapters/bitbucket/oauth';
import { parseBitbucketTokenAnswer } from '../../../../../../src/main/boards/adapters/bitbucket/oauth-tokens';
import { buildBitbucketLabel, decodeBitbucketRepository, parseBitbucketUrl, projectKeyOf, repositoryRouteOf, repositoryWebUrlOf } from '../../../../../../src/main/boards/adapters/bitbucket/url-parser';
import type { BitbucketConnectResult } from '../../../../../../src/shared/types';
import { inOrder, outcomeOf, withAnswers, type Answer } from '../../../shared/fixtures/fake-fetch';

type Step = [method: string, ...given: unknown[]];

const NOW = '2026-11-17T12:00:00.000Z';
const ORG = 'https://bitbucket.org';
const OWN = 'https://git.example.com/stash';

const pasted = (more: Partial<BitbucketCredential> = {}): BitbucketCredential => ({ site: ORG, method: 'api-token', secret: 'atlassian-1', email: 'dana@example.com', account: 'Dana', savedAt: NOW, ...more });
const own = (more: Partial<BitbucketCredential> = {}): BitbucketCredential => ({ site: OWN, method: 'http-token', secret: 'server-1', account: 'dana', savedAt: NOW, ...more });
const oauth = (more: Partial<BitbucketCredential> = {}): BitbucketCredential => ({ site: ORG, method: 'oauth', secret: 'access-old', refreshToken: 'refresh-old', expiresAt: '2026-11-17T13:00:00.000Z', account: 'Dana', savedAt: NOW, ...more });

// The fields in the order the type declares them. The file they are saved in is encrypted, so nobody compares its text.
const asDeclared = ({ site, method, secret, email, refreshToken, expiresAt, account, savedAt }: BitbucketCredential): BitbucketCredential => ({ site, method, secret, email, refreshToken, expiresAt, account, savedAt });

// The same for what a screen is told.
const told = (result: BitbucketConnectResult): unknown => (result.ok ? result : { ok: result.ok, code: result.code, message: result.message, site: result.site, detail: result.detail });

function call(saved: BitbucketCredential[], given: Step[], answers: Answer[]): Promise<unknown> {
  clearBitbucketRenewals();
  clearBitbucketProbeCache();
  const sites = Object.fromEntries(saved.map((credential) => [credential.site, credential]));
  const loadCredentials = async () => ({ ...sites });
  const saveCredential = async (credential: BitbucketCredential) => { sites[credential.site] = credential; };
  return withAnswers(answers, async () => {
    const adapter = new BitbucketAdapter({ loadCredentials, saveCredential, fetchImpl: fetch });
    const run = async ([method, first, second, third]: Step): Promise<unknown> => {
      const text = first as string;
      const client = new BitbucketClient(Object.values(sites)[0], fetch);
      switch (method) {
        case 'fetch': return inOrder(await adapter.fetch(first as never, () => new Set(['bitbucket.org:acme/web#7'])));
        case 'check': return adapter.checkCli(text ?? undefined);
        case 'prepare': return adapter.prepareSource(text);
        case 'auth': { const { connected, site, deployment, account, prefill, reason } = await adapter.getAuthStatus(text ?? undefined); return { connected, site, deployment, account, prefill, reason }; }
        case 'issue': return adapter.getIssue(first as never);
        case 'keep': return adapter.keepSignInAlive(Date.parse(text));
        case 'fresh': return asDeclared(await freshBitbucketCredential(first as BitbucketCredential, { fetchImpl: fetch, save: saveCredential }, { force: second as boolean }));
        case 'saved': return Object.values(sites).map(asDeclared);
        case 'detect': return detectBitbucketServer(text, fetch);
        case 'connect': return told(await connectBitbucketToken(first as never, fetch, saveCredential));
        case 'sign-in': return told(await signInToBitbucket({ signIn: async () => first as never, fetchImpl: fetch, save: saveCredential }));
        case 'paginate': return client.paginate(text, second as never, (third as number) ?? undefined);
        case 'request': { const { data, status, headers } = await client.request(text, second as never); return { data, status, user: headers.get('X-AUSERNAME') }; }
        case 'on-site': return (await client.requestOnSite(text, second as never)).data;
        case 'send': return client.send(text, second as never);
        case 'text': return client.requestText(text);
        case 'about': return [client.site, client.flavor === 'cloud', client.apiBase, client.hostLabel];
        default: throw new Error(method);
      }
    };
    const outcomes: unknown[] = [];
    for (const step of given) {
      outcomes.push(await outcomeOf(async () => {
        try {
          return await run(step);
        } catch (error) {
          if (error instanceof BitbucketHttpError) Object.assign(error, { code: error.providerMessage });
          // Node's own code for a broken address, which nothing in the app reads.
          if (error instanceof TypeError) throw new TypeError(error.message);
          throw error;
        }
      }));
    }
    return outcomes;
  });
}

const json = (value: unknown, status = 200, headers?: Record<string, string>): Answer => [status, JSON.stringify(value), headers];
const refused = (status: number, message?: string): Answer => json(message === undefined ? {} : { type: 'error', error: { message } }, status);
const none = refused(404, 'Not found');
const web = `${ORG}|acme/web`;
const api = `${OWN}|PROJ/api`;
const fetchOf = (repository: string, extra: object = {}): Step => ['fetch', { source: 'bitbucket', repository, page: 1, perPage: 50, ...extra }];
const next = 'https://api.bitbucket.org/2.0/repositories/acme/web/pullrequests?page=2';

const cloudRequest = {
  id: 7, title: 'Add retry', description: ' Retries a 429. ![shot](https://example.com/a.png) ', state: 'OPEN', draft: true, author: { display_name: 'Dana Person', nickname: 'dana' },
  source: { branch: { name: 'feature/retry' } }, destination: { branch: { name: 'main' } }, links: { html: { href: `${ORG}/acme/web/pull-requests/7` } }, created_on: '2026-11-01T10:00:00.000000+00:00', updated_on: '2026-11-02T10:00:00.000000+00:00',
};
const cloudRequests = [
  cloudRequest,
  { id: 8, title: ' x ', state: 'OPEN', author: { nickname: 'dana' }, source: { branch: { name: 'only' } }, destination: { branch: null }, created_on: 'a', updated_on: 'b' },
  { id: 9, title: '', description: null, state: 'OPEN', draft: 'yes', author: null, source: null, destination: null, links: { html: null }, created_on: 'a', updated_on: 'b' },
  { id: 10, title: 'y', description: 'text', state: 'OPEN', author: { display_name: '', nickname: 'dana' }, links: null, created_on: 'a', updated_on: 'b' },
];
const serverRequest = {
  id: 12, title: 'Fix the paging', description: 'Starts at zero.', state: 'OPEN', draft: true, author: { user: { name: 'dana', displayName: 'Dana Person' } }, fromRef: { displayId: 'bugfix/paging' }, toRef: { displayId: 'main' },
  links: { self: [{ href: `${OWN}/projects/PROJ/repos/api/pull-requests/12` }] }, createdDate: 1793527200123, updatedDate: 0,
};
const serverRequests = [
  serverRequest,
  { id: 13, title: 'x', state: 'OPEN', author: { user: { name: 'dana' } }, links: { self: [] }, createdDate: 1, updatedDate: null },
  { id: 14, title: 'y', state: 'OPEN', author: { user: null }, fromRef: null, toRef: null, links: { self: null }, createdDate: -1, updatedDate: 1.9 },
];
const link = (extra: object = {}) => ({ tracker: 'bitbucket', issueId: '7', displayId: '#7', repository: 'acme/web', url: `${ORG}/acme/web/pull-requests/7`, pullRequest: true, ...extra });
const properties = json({ version: '8.19.4', displayName: 'Bitbucket' });
const user = json({ display_name: 'Dana Person', nickname: 'dana' });
const inbox = json({ count: 0 }, 200, { 'x-ausername': 'dana' });
const connect = (site: string, token = ' new-token ', email?: string): Step => ['connect', { site, token, email }];
const tokens = json({ access_token: 'access-new', refresh_token: 'refresh-new', expires_in: 7200.5, scopes: 'repository' });
const soon = '2026-11-17T12:05:00.000Z';
const signedIn = { ok: true, value: { accessToken: 'a', refreshToken: 'r', expiresAt: soon } };

export default {
  'bitbucket-requests': {
    call,
    now: NOW,
    inputs: ([
      // Pages of pull requests at bitbucket.org.
      [[pasted()], [fetchOf(web), fetchOf(web, { page: 2, perPage: 500 }), fetchOf(web, { page: 0, perPage: 0 })], [json({ values: cloudRequests, next }), json({ values: [cloudRequest], next: 5 }), json({ values: [] })]],
      ...[none, refused(401), refused(401, 'Token is invalid or expired'), refused(403, 'Insufficient scope'), refused(400), json({ message: 'hello' }), json(null), json({ values: null }), [200, '<html>'] as Answer].map((answer) => [[pasted()], [fetchOf(web)], [answer]]),
      [[pasted()], [fetchOf(web)], [json({}, 429, { 'retry-after': '1' }), json({ values: [] })]],
      [[pasted()], [fetchOf(web)], [refused(500), refused(502), refused(503, 'down')]],
      [[pasted()], [fetchOf(api), fetchOf('nonsense'), fetchOf(`${ORG}|acme`), fetchOf(`${ORG}|a/b/c`), fetchOf(`${ORG}|a/`)], []],
      // The same on a server of the user's own.
      [[own()], [fetchOf(api), fetchOf(api, { page: 3, perPage: 20 }), fetchOf(api, { page: 2, perPage: 500 }), fetchOf(api, { page: 0, perPage: 0 })], [json({ values: serverRequests, isLastPage: true }), json({ values: [] }), json({ values: [], isLastPage: false, nextPageStart: 200 }), json({ values: [serverRequest], isLastPage: false, nextPageStart: 1 })]],
      [[own()], [fetchOf(`${OWN}|~dana/notes`, { perPage: 5 })], [json({ values: serverRequests.slice(1), isLastPage: false, nextPageStart: 2 }), json({ values: serverRequests.slice(1), isLastPage: false, nextPageStart: 4 }), json({ values: serverRequests.slice(2), isLastPage: false, nextPageStart: 5 })]],
      // Dates past the year 9999 and before the year 0, and one past the last date there is.
      ...[[253402300800000, -62198755200000], [8.64e15, -8.64e15], [8640000000000001, 1]].map(([createdDate, updatedDate]) => [[own()], [fetchOf(api)], [json({ values: [{ ...serverRequest, createdDate, updatedDate }] })]]),
      // A server inside another one's address: the sign-in of the exact server counts.
      [[own({ site: 'https://git.example.com/projects', secret: 'inner' }), own({ site: 'https://git.example.com', secret: 'outer' })], [fetchOf('https://git.example.com|PROJ/api')], [json({ values: [] })]],
      ...[{ nextPageStart: 0 }, { nextPageStart: '3' }, { nextPageStart: null }, {}].map((extra) => [[own()], [fetchOf(api, { perPage: 5 })], [json({ values: [serverRequest], isLastPage: false, ...extra })]]),
      [[own()], [fetchOf(api), fetchOf(api), fetchOf(api)], [json({ values: [serverRequest], isLastPage: false, nextPageStart: 1 }), json({}), json({ values: [{ id: 1, title: 'x' }] }), json({ errors: [{ message: 'Authentication failed.' }] }, 401)]],
      // What Bitbucket says is wrong.
      ...[
        { error: { message: 'Bad request', detail: 'Branch is missing.', fields: { title: ['is required', 5, null], base: 'bad', n: null, o: {}, t: true } } }, { error: { message: 'm', detail: { required: ['repository'] } } }, { error: { detail: 'd' } }, { error: { fields: ['a', ['b', 'c']] } }, { error: { fields: { x: [] } } },
        { error: {}, message: 'm' }, { error: { message: '', fields: 'no' }, errors: [{ message: 'e' }] }, { errors: [{ message: 'First' }, { message: '' }, null, 'x', { message: 5 }, { message: 'Second' }], message: 'm' }, { errors: [], message: 'm' }, { errors: 'x', error: 'e' },
        { error: 'e', error_description: 'd', message: 'm' }, { error: 'e', message: 'm' }, { error: 'e', error_description: '' }, { error: '', message: '' }, { message: 5 }, null, 'text', [1],
      ].map((body) => [[pasted()], [['request', '/x']], [json(body, 422)]]),
      // The client by itself, which pull requests use.
      [[pasted()], [
        ['about'], ['paginate', '/x', { state: ['OPEN', 'MERGED'], q: 'source.branch.name = "a \\"b"' }], ['paginate', '/x', {}, 2], ['paginate', '/x', {}, 3], ['paginate', '/x', {}, 0], ['paginate', '/x'], ['paginate', '/x'], ['paginate', '/x'],
        ['request', '/repositories/a/b/commit/c/pullrequests', { pagelen: 50 }], ['on-site', '/x', { a: 'b c' }], ['send', '/repositories/a/b/pullrequests', { title: 'A', draft: true }], ['send', '/x', {}], ['send', '/x', {}], ['text', '/log'], ['text', '/x'], ['text', '/x'],
      ], [
        json({ values: [1, 2], next }), json({ values: [3], next: 'https://evil.example.com/2.0/x' }), json({ values: [1, 2, 3], next }), json({ values: [1, 2], next }), json({ values: [3, 4], next }), json({ values: [1], next: 'no address' }), json({ values: [1], next: 'http://api.bitbucket.org/2.0/x' }), json({ values: {} }),
        json({ values: [] }, 202), json([1]), json({ id: 3 }, 201), refused(503, 'once'), [200, 'no json'], [200, 'line\none'], none, refused(500), refused(500), refused(403),
      ]],
      [[own()], [['about'], ['paginate', '/x', { state: 'ALL' }], ['paginate', '/x', {}, 2], ['paginate', '/x', {}, 3], ['paginate', '/x', {}, 0], ['paginate', '/x'], ['paginate', '/x'], ['request', '/x'], ['on-site', '/rest/build-status/1.0/commits/abc', { limit: 100 }]], [
        json({ values: [1, 2], isLastPage: false, nextPageStart: 7 }), json({ values: [3], isLastPage: true, nextPageStart: 9 }), json({ values: [1, 2, 3], isLastPage: false, nextPageStart: 3 }), json({ values: [1, 2], isLastPage: false, nextPageStart: 2 }), json({ values: [3, 4], isLastPage: false, nextPageStart: 4 }),
        json({ values: [1], isLastPage: false }), json({}), inbox, json({ values: [] }),
      ]],
      // No more than 50 pages.
      [[pasted()], [['paginate', '/x']], Array.from({ length: 50 }, (_, index) => json({ values: [index], next }))],
      [[own()], [['paginate', '/x']], Array.from({ length: 50 }, (_, index) => json({ values: [index], isLastPage: false, nextPageStart: index + 1 }))],
      [[pasted({ site: 'https://Bitbucket.org' })], [['about'], ['request', '/x']], [json({})]],
      // Whether it is set up.
      [[pasted(), own()], [['check'], ['check', ''], ['check', web], ['check', web], ['check', web], ['check', web], ['check', api], ['check', api], ['check', 'https://other.example.com|A/b'], ['check', 'nonsense']], [user, refused(401), refused(401, 'Token expired'), refused(403), inbox, json({ errors: [{ message: 'No.' }] }, 401)]],
      [[], [['check'], ['check', web], ['check', api]], []],
      // New sources.
      [[pasted(), own()], [['prepare', web], ['prepare', api], ['prepare', web], ['prepare', web], ['prepare', web], ['prepare', api], ['prepare', web], ['prepare', 'nonsense'], ['prepare', 'https://other.example.com|A/b']], [json({ slug: 'web' }), json(null), none, refused(401), refused(403, 'Insufficient scope'), json({ errors: [{ message: 'Authentication failed.' }] }, 401), [200, '<html>']]],
      // Who is signed in.
      [[pasted(), own()], [['auth'], ['auth', ' '], ['auth', web], ['auth', 'bitbucket.org/Acme/Web/pull-requests/7'], ['auth', `${OWN}/users/Dana/repos/notes`], ['auth', api], ['auth', 'nonsense link'], ['auth', `${ORG}/ws/.git`], ['auth', `${ORG}/dashboard`]], []],
      [[], [['auth'], ['auth', web], ['auth', `${OWN}/projects/proj/repos/api`], ['auth', api], ['auth', 'https://jira.example.com/projects/K/repos/r'], ['auth', 'https://jira.example.com:8443/projects/K/repos/r']], [properties, none, refused(503)]],
      // Which server.
      [[], [
        ['detect', 'bitbucket.org'], ['detect', 'http://www.Bitbucket.org/acme/web'], ['detect', `${OWN}/projects/PROJ/repos/api`], ['detect', 'Git.example.com/stash/'], ['detect', 'git.example.com/Users/dana'], ['detect', 'git.example.com/a/dashboard'], ['detect', 'git.example.com/a/dashboards'], ['detect', 'http://b.example.com:8080/rest/x/scm/y'],
        ['detect', 'c.example.com'], ['detect', 'c.example.com'], ['detect', 'd.example.com'], ['detect', 'e.example.com'], ['detect', 'f.example.com'], ['detect', 'f.example.com'], ['detect', ''], ['detect', 'ftp://x'],
      ], [properties, json({ version: '4.14.0', displayName: 'Atlassian STASH' }), json({ version: '9', displayName: 'Jira' }), json({ version: 8, displayName: 'Bitbucket' }), json({ version: '8' }), refused(429), none, json(null), [200, '<html>'], json({ version: '8', displayName: 'Bitbucket' }, 201)]],
      // One pull request.
      [[pasted(), own()], [
        ['issue', link()], ['issue', link({ issueId: 'a/b' })], ['issue', link({ url: `${OWN}/x` })], ['issue', link({ url: 'https://other.example.com/a' })], ['issue', link({ tracker: 'gitlab' })], ['issue', link({ pullRequest: undefined })], ['issue', link({ pullRequest: false })], ['issue', link({ repository: null })], ['issue', link({ repository: 'acme' })], ['issue', link({ repository: '/web' })], ['issue', link({ repository: 'a b/c/d' })],
      ], [json({ title: ' The title ' }), json({ title: ' \n' }), none, json({ title: 'x' })]],
      ...[refused(401), refused(403), refused(408), refused(400, 'no'), [200, '<html>'] as Answer, json({}), json(null)].map((answer) => [[pasted()], [['issue', link()]], [answer]]),
      // New sign-ins.
      [[], [connect('bitbucket.org', undefined, ' dana@example.com '), ['saved'], connect('bitbucket.org', ' ', 'dana@example.com'), connect('bitbucket.org', 'x', ' '), connect('bitbucket.org'), connect('', 'x', 'dana@example.com')], [user]],
      ...[json({ display_name: '', nickname: 'dana' }), json({ nickname: 5, username: 'legacy' }), json({}), json(null), refused(401, 'Token is invalid or expired'), refused(403), refused(404), [200, '<html>'] as Answer].map((answer) => [[], [connect('bitbucket.org', 'x', 'dana@example.com'), ['saved']], [answer]]),
      [[], [connect('bitbucket.org', 'x', 'dana@example.com')], [refused(502), refused(502), refused(502)]],
      [[], [connect(`${OWN}/projects/PROJ/repos/api`, undefined, 'dana@example.com'), ['saved'], connect(OWN), connect(OWN), connect(OWN), connect('jira.example.com')], [properties, inbox, json({ count: 0 }), json({ count: 0 }, 200, { 'x-ausername': '' }), json({ errors: [{ message: 'Authentication failed.' }] }, 401), none]],
      [[], [['sign-in', { ok: false, cancelled: true }], ['sign-in', { ok: false, cancelled: false, error: 'Bitbucket sign-in timed out.' }], ['sign-in', signedIn], ['saved'], ['sign-in', signedIn]], [user, refused(401, 'Invalid token')]],
    ] as Array<[BitbucketCredential[], Step[], Answer[]]>),
  },
  'bitbucket-renewals': {
    call,
    now: NOW,
    inputs: (() => {
      const old = oauth({ expiresAt: soon });
      const fresh = (credential: BitbucketCredential, force = false): Step => ['fresh', credential, force];
      const kept = (site: string, extra: Partial<BitbucketCredential> = {}) => oauth({ site, savedAt: '2026-11-01T00:00:00.000Z', ...extra });
      return [
        [[pasted()], [fresh(pasted(), true), fresh(own({ refreshToken: 'r', expiresAt: soon }), true), fresh(oauth()), fresh(oauth({ expiresAt: '2026-11-17T12:05:00.001Z' })), fresh(oauth({ refreshToken: undefined }), true), fresh(oauth({ expiresAt: undefined }), true)], []],
        [[old], [fresh(old), ['saved'], fresh(old), fresh(old, true), fresh(oauth({ refreshToken: 'refresh-new' }), true), ['saved']], [tokens, json({ access_token: 'access-3', refresh_token: 'refresh-3' })]],
        ...[
          json({ error: 'invalid_request', error_description: 'Invalid refresh_token' }, 400), json({ error: 'invalid_grant' }, 401), refused(403), [404, '<html>'] as Answer, refused(500), json({ error: 'temporarily_unavailable' }, 503), json({ error: 'e' }, 429, { 'retry-after': '3' }), refused(408),
          json({ access_token: 'a' }), json({ access_token: '', refresh_token: 'r' }), json(null), [200, 'text'] as Answer,
        ].map((answer) => [[old], [fresh(old), ['saved']], [answer]]),
        [[old], [fetchOf(web), ['saved']], [tokens, json({ values: [] })]],
        [[old], [fetchOf(web), ['prepare', web], ['check', web], ['issue', link()], ['issue', link()]], [refused(400), refused(500), refused(400), refused(400), json({}, 429)]],
        [[
          kept('https://a.example.com'), oauth({ site: 'https://recent.example.com', savedAt: '2026-11-16T00:00:00.000Z' }), own({ savedAt: '2026-01-01T00:00:00.000Z' }),
          kept('https://refused.example.com'), kept('https://down.example.com'), kept('https://last.example.com', { savedAt: 'nonsense' }), kept('https://none.example.com', { refreshToken: undefined }),
        ], [['keep', NOW], ['saved'], ['keep', '2026-11-20T00:00:00.000Z']], [tokens, refused(400), refused(502, 'down'), tokens, refused(401), refused(401)]],
      ] as Array<[BitbucketCredential[], Step[], Answer[]]>;
    })(),
  },
  'bitbucket-source': {
    call: (text: string) => { const { repository } = parseBitbucketUrl(text); const source = decodeBitbucketRepository(repository); return [repository, buildBitbucketLabel(repository), repositoryWebUrlOf(source), repositoryRouteOf(source)]; },
    inputs: [
      `${ORG}/acme/web`, 'bitbucket.org/acme/web/', ' HTTP://www.BitBucket.org/Acme/Web.GIT ', `${ORG}/acme/web/pull-requests/7?x=1#y`, `${ORG}//acme//web`, `${ORG}/acme/web.git.git`, `${ORG}/a(b)/c'd!*`, `${ORG}/%C3%89t%C3%A9/web`, `${ORG}/account/x`, `${ORG}/Dashboard/x`, `${ORG}/workspace/x`, `${ORG}/acme`, ORG, `${ORG}/a%20b/c`, `${ORG}/a%7Cb/c`, `${ORG}/a/b/c%20d`, `${ORG}/a%zz/b`, `${ORG}/a%2Fb`, 'https://bitbucket.org:8443/projects/a/repos/b',
      `${OWN}/projects/proj/repos/App/pull-requests/12/overview`, 'https://Code.example.com:8443/Stash/Projects/proj/REPOS/app', `${OWN}/users/Dev/repos/notes/browse`, `${OWN}/projects/~Dev/repos/notes`, `${OWN}/projects/a/b/users/c/repos/d`, `${OWN}/projects/proj`, `${OWN}/projects/proj/repos`, `${OWN}/projects/proj/repos/`, `${OWN}/projects/proj/repo/x`, `${OWN}/some/other/page`, `${OWN}/projects/P/repos/a%7Cb`, 'ftp://git.example.com/projects/P/repos/a', '', ' ', 'https://', 'exa mple', 'http://git.example.com/projects/P&Q/repos/a+b',
    ].map((text) => [text]),
  },
  'bitbucket-label': { call: buildBitbucketLabel, inputs: [web, api, `${web}|more`, 'garbage', `${ORG}|acme`, 'bitbucket.org|acme/web', `HTTPS://x|a/b`, `${ORG}|/b`, ''].map((text) => [text]) },
  'bitbucket-project-key': { call: projectKeyOf, inputs: ['proj', '~Dev', 'Straße', ''].map((text) => [text]) },
  'bitbucket-token-answer': {
    call: parseBitbucketTokenAnswer,
    inputs: [
      ...[{ expires_in: 7200 }, {}, { expires_in: 0 }, { expires_in: -5 }, { expires_in: '7200' }, { expires_in: 0.0015 }, { expires_in: 1e300 }, { expires_in: 1e300, access_token: '' }, { refresh_token: '' }, { access_token: 5 }].map((extra) => JSON.stringify({ access_token: 'a', refresh_token: 'r', ...extra })),
      'null', '"token"', '<html>', '[]',
    ].map((text): [string, number] => [text, Date.parse(NOW)]),
  },
  'bitbucket-sign-in-error': {
    call: describeBitbucketSignInError,
    inputs: [['access_denied', '  The user denied access.  '], ['access_denied', null], ['server_error', ''], ['weird_code', ' '], ['', null]] as Array<[string, string | null]>,
  },
  'bitbucket-authorize-url': { call: buildBitbucketAuthorizeUrl, inputs: [['state-value'], ['a b+/=']] },
};
