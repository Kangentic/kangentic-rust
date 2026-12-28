// The Bitbucket connector over the real client and sign-ins, with a scripted network. Most cases run for both
// products, which are Cloud and Data Center.
import { forgetCachedBitbucketCredentials, saveBitbucketCredential, store, warmBitbucketCredentialCache } from '../../../../src/main/boards/adapters/bitbucket/credential-store';
import { clearBitbucketRenewals } from '../../../../src/main/boards/adapters/bitbucket/fresh-credential';
import { bitbucketPRConnector, clearBitbucketRepositoriesSeen, resetRefusedBitbucketSignIns } from '../../../../src/main/pr/adapters/bitbucket/bitbucket-connector';
import type { PRCreateInput } from '../../../../src/main/pr/shared/pr-connector';
import { driver, FILES, texts, type Answer, type Outside, type Step } from './outside';

const drive = driver(bitbucketPRConnector, () => {
  clearBitbucketRenewals();
  clearBitbucketRepositoriesSeen();
  resetRefusedBitbucketSignIns();
}, { store, save: saveBitbucketCredential, forget: forgetCachedBitbucketCredentials, warm: warmBitbucketCredentialCache } as never);
/** Forgets every sign-in and all it learned. */
export const resetBitbucket = () => drive({ remotes: null, answers: [] }, []);

const json = JSON.stringify;
const ESC = '\u001b';
const SHA = 'a'.repeat(40);
const INPUT: PRCreateInput = { head: 'work', base: 'main', title: 'Add é', body: 'Why\n\n- "one"', draft: false };
type Script = [string, ...Answer[]];
const page = (...values: unknown[]) => json({ values });
const cloudError = (status: number, message?: string): Answer => ({ status, body: json(message ? { type: 'error', error: { message } } : {}) });
const serverError = (status: number, message?: string): Answer => ({ status, body: json(message ? { errors: [{ message }] } : {}) });

const CLOUD_LINK = 'https://bitbucket.org/team/web/pull-requests/7';
const CLOUD_SIGN_IN = { site: 'https://bitbucket.org', method: 'api-token', email: 'dev@example.com', secret: 'first', account: 'dev', savedAt: '2026-01-01T00:00:00.000Z' };
const SERVER = 'https://git.example.com:7990/code';
const SERVER_LINK = `${SERVER}/projects/TEAM/repos/web/pull-requests/7`;
const SERVER_SIGN_IN = { ...CLOUD_SIGN_IN, site: SERVER, method: 'http-token', email: undefined, secret: 'second' };

const cloudEnd = (branch: string, repository: string | undefined = 'team/web', hash: string | undefined = undefined) => ({ branch: { name: branch }, repository: repository && { full_name: repository }, commit: hash && { hash } });
const cloudPull = (id = 7, more: object = {}) => ({
  id, state: 'OPEN', draft: false, source: cloudEnd('work', 'team/web', SHA.slice(0, 12)), destination: cloudEnd('main'), merge_commit: null, links: { html: { href: CLOUD_LINK.replace('7', String(id)) } }, updated_on: '2026-06-01T10:00:00.000000+00:00', ...more,
});
const serverEnd = (branch: string, project = 'TEAM', slug = 'web') => ({ id: `refs/heads/${branch}`, displayId: branch, latestCommit: SHA, repository: { slug, project: { key: project } } });
const serverPull = (id = 7, more: object = {}) => ({ id, state: 'OPEN', draft: false, fromRef: serverEnd('work'), toRef: serverEnd('main'), links: { self: [{ href: SERVER_LINK.replace(/7$/, String(id)) }] }, updatedDate: 1_780_000_000_000, ...more });

const CLOUD = {
  link: CLOUD_LINK, signIn: CLOUD_SIGN_IN, remote: 'git@bitbucket.org:Team/web.git', repository: '/repositories/Team/web as', one: '/pullrequests/7 as', list: '/pullrequests?', commit: '/commit/', refusal: cloudError, pull: cloudPull,
  ready: [['/mergeability/checks', page()], ['/statuses', page()]] as Script[],
};
const DATA_CENTER = {
  link: SERVER_LINK, signIn: SERVER_SIGN_IN, remote: 'https://git.example.com:7990/code/scm/team/web.git', repository: '/repos/web as', one: '/pull-requests/7 as', list: '/pull-requests?', commit: '/commits/', refusal: serverError, pull: serverPull,
  ready: [['/merge as', json({ canMerge: true, conflicted: false })], ['/commits/stats/', json({ successful: 1, failed: 0, inProgress: 0 })]] as Script[],
};
type Flavor = typeof CLOUD | typeof DATA_CENTER;
const both = (cases: (flavor: Flavor) => unknown[]) => [...cases(CLOUD), ...cases(DATA_CENTER)] as Array<[Outside, Step[]]>;
const at = (flavor: Flavor, ...answers: Script[]): Outside => ({ remotes: [flavor.remote], signIns: [flavor.signIn], answers: [[flavor.repository, '{}'], ...answers, ...flavor.ready] });
const one = (flavor: Flavor, ...answers: Answer[]) => at(flavor, [flavor.one, ...answers]);
const pulled = (flavor: Flavor, more: object = {}) => one(flavor, json(flavor.pull(7, more)));

const check = (type: string, status: string, blocking?: boolean) => ({ type, status, blocking });
const build = (state: string, key = 'ci', more: object = {}) => ({ key, name: `Build ${key}`, state, url: `https://ci.example.com/${key}`, updated_on: '2026-06-01T10:00:00Z', ...more });
const CLOUD_CHECKS = [
  [], [check('git_mergeability_check', 'FAILED')], [check('git_mergeability_check', 'UNKNOWN')], [check('git_mergeability_check', 'PASSED')], [check('git_mergeability_check', 'FAILED', false)], [check('standard_merge_check', 'FAILED')],
  [check('standard_merge_check', 'failed', true), check('custom', 'UNKNOWN')], [check('merge_queue_check', 'PENDING')], [check('custom', 'FAILED')], [check('custom', 'UNKNOWN'), check('custom', 'passed')], [{}],
];
const CLOUD_BUILDS = [[], [build('SUCCESSFUL')], [build('FAILED')], [build('STOPPED')], [build('INPROGRESS')], [build('inprogress'), build('FAILED', 'b')], [{}]];
const cloudReady = (draft: boolean, checks: Answer, statuses: Answer): Outside => ({ ...one(CLOUD), answers: [[CLOUD.repository, '{}'], [CLOUD.one, json(cloudPull(7, { draft }))], ['/mergeability/checks', checks], ['/statuses', statuses]] });
const serverReady = (merge: Answer, stats: Answer, more: object = {}): Outside => ({ ...one(DATA_CENTER), answers: [[DATA_CENTER.repository, '{}'], [DATA_CENTER.one, json(serverPull(7, more))], ['/merge as', merge], ['/commits/stats/', stats]] });

const PIPELINE = 'https://bitbucket.org/team/web/pipelines/results/41';
const STATUSES = [
  build('SUCCESSFUL', 'ci', { url: PIPELINE }), build('FAILED', 'ci', { url: PIPELINE, updated_on: '2026-05-01T00:00:00Z' }), build('FAILED', 'lint', { name: null }), build('STOPPED', 'old', { url: 'https://bitbucket.org/Team/Web/addon/pipelines/home#!/results/12' }),
  build('INPROGRESS', 'fork', { url: 'https://bitbucket.org/them/web/pipelines/results/3' }), { name: 'named', state: 'CANCELLED' }, { state: 'other' }, build('SUCCESSFUL', 'x', { url: null, name: '' }), build('SUCCESSFUL', 'y', { url: `${PIPELINE}x` }), build('SUCCESSFUL', 'z', { url: `${PIPELINE}?a=1` }),
];
const step = (uuid: string | undefined, result?: string) => ({ uuid, state: { name: 'COMPLETED', result: result && { name: result } } });
const LOG = '2026-01-01T00:00:00.000Z first\nsecond é\n+ npm test\nfailed\n';
const pipeline = (steps: Answer, log: Answer = LOG, found: Answer = json({ uuid: '{one}' })) => at(CLOUD, ['/pipelines/41 as', found], ['/steps?', steps], ['/log', log]);
const refusals = (flavor: Flavor): Answer[] => [
  flavor.refusal(401), flavor.refusal(403, 'Your token lacks a scope.'), flavor.refusal(403), flavor.refusal(400, 'Bad'), flavor.refusal(408), flavor.refusal(429, 'Slow down'), flavor.refusal(500), { status: 503, body: 'busy', headers: { 'retry-after': '2' } },
  { offline: 'ECONNREFUSED' }, { offline: 'timeout' }, '<html>', 'null', '[]', '{}',
];
const oauth = (more: object = {}) => ({ ...CLOUD_SIGN_IN, method: 'oauth', email: undefined, refreshToken: 'again', expiresAt: '2025-12-31T00:00:00.000Z', ...more });
const elsewhere = (remote: string, ...sites: string[]): Outside => ({ remotes: [remote], signIns: sites.map((site) => ({ ...SERVER_SIGN_IN, site })), answers: [[DATA_CENTER.one, json(serverPull())], ...DATA_CENTER.ready, ['/repos/', '{}']] });

export default {
  'bitbucket-readiness': {
    call: drive,
    files: FILES,
    platform: 'linux',
    inputs: [
      ...[false, true].flatMap((draft) => CLOUD_CHECKS.flatMap((checks) => CLOUD_BUILDS.map((builds) => [cloudReady(draft, page(...checks), page(...builds)), [['readiness', 7]]]))),
      ...[build('SUCCESSFUL', 'ci', { updated_on: '2026-06-02T00:00:00Z' }), build('SUCCESSFUL', 'ci', { updated_on: '2026-05-02T00:00:00Z' }), build('SUCCESSFUL', 'ci', { updated_on: undefined })].map((again) => [cloudReady(false, page(), page(build('FAILED'), again)), [['readiness', 7]]]),
      ...[cloudError(500), cloudError(404), cloudError(403), page(null), '{}'].flatMap((answer) => [[cloudReady(false, answer, page()), [['number', 7]]], [cloudReady(false, page(), answer), [['number', 7]]]]),
      ...[{ canMerge: true }, { canMerge: false }, { canMerge: false, conflicted: true }, {}].flatMap((merge) => [{ successful: 1 }, { failed: 1 }, { cancelled: 1 }, { inProgress: 1 }, {}].flatMap((stats) =>
        [false, true].map((draft) => [serverReady(json(merge), json(stats), { draft }), [['readiness', 7]]]))),
      ...[serverError(409), serverError(404), serverError(500), 'null'].flatMap((answer) => [[serverReady(answer, '{}'), [['number', 7]]], [serverReady(json({ canMerge: true }), answer), [['number', 7]]]]),
      [serverReady(json({ canMerge: true }), json({ failed: 1 }), { fromRef: { ...serverEnd('work'), latestCommit: undefined } }), [['number', 7]]],
    ] as Array<[Outside, Step[]]>,
  },
  'bitbucket-pull-request': {
    call: drive,
    files: FILES,
    platform: 'linux',
    inputs: [
      ...both((flavor) => [
        ...[{}, { state: 'MERGED' }, { state: 'DECLINED' }, { state: 'SUPERSEDED' }, { state: 'open' }, { state: undefined }, { draft: true }, { draft: true, state: 'MERGED' }, { links: undefined }].map((more) => [pulled(flavor, more), [['number', 7]]]),
        [one(flavor, flavor.refusal(404)), [['number', 7], ['url', flavor.link]]], [pulled(flavor), [['url', `${flavor.link}/diff`], ['url', 'https://github.com/a/b/pull/7'], ['url', 'https://other.example.com/projects/A/repos/b/pull-requests/7']]],
        ...[null, [], ['https://github.com/a/b'], ['https://github.com/a/b', flavor.remote]].map((remotes) => [{ ...pulled(flavor), remotes }, [['number', 7], ['branch', 'work'], ['commit', SHA], ['checks', 7], ['log', 'pipeline-1', 100], ['create', INPUT], ['blocked']]]),
        [at(flavor, [flavor.list, page(flavor.pull(3), flavor.pull(7, flavor === CLOUD ? { updated_on: '2026-06-03T00:00:00+00:00' } : { updatedDate: 1_790_000_000_000 }), flavor.pull(5, { state: 'MERGED' }))]), [['branch', 'work', 'main'], ['branch', 'é/"x" \\y&z'], ['branch', 'work', 'release', { lookupCaller: 'refresh_poll' }]]],
        // One without a number and an address does not matter while another is better.
        [at(flavor, [flavor.list, page(flavor.pull(3, { state: 'MERGED', id: undefined, links: undefined }), flavor.pull())]), [['branch', 'work']]],
        [at(flavor, [flavor.list, page()]), [['branch', 'work']]], [at(flavor, [flavor.list, page(flavor.pull(5, { state: 'MERGED' }))]), [['branch', 'work']]],
        ...['{}', 'null', '<html>', page(null), flavor.refusal(404)].map((answer) => [at(flavor, [flavor.list, answer]), [['branch', 'work', null, { lookupCaller: 'person' }]]]),
      ]),
      // Where the commits are.
      ...[cloudEnd('work', 'them/web', SHA), cloudEnd('work', 'TEAM/Web', SHA), { ...cloudEnd('work', undefined, SHA), repository: null }, cloudEnd('', '', SHA), null].flatMap((source) => [[pulled(CLOUD, { source }), [['number', 7]]], [at(CLOUD, [CLOUD.list, page(cloudPull(7, { source }))]), [['branch', 'work']]]]),
      [pulled(CLOUD, { source: cloudEnd('work', 'them/web', SHA), destination: null }), [['number', 7]]], [pulled(CLOUD, { updated_on: undefined, source: cloudEnd('work') }), [['number', 7]]],
      ...[serverEnd('work', '~them'), serverEnd('work', 'team', 'Web'), { ...serverEnd('work'), repository: null }, serverEnd('work', '~them', ''), { id: 'refs/heads/a/b', latestCommit: SHA, displayId: '' }, null].flatMap((fromRef) => [[pulled(DATA_CENTER, { fromRef }), [['number', 7]]], [at(DATA_CENTER, [DATA_CENTER.list, page(serverPull(7, { fromRef }))]), [['branch', 'work']]]]),
      ...[{ toRef: null }, { updatedDate: undefined }, { updatedDate: 0 }, { updatedDate: 9e15 }, { links: { self: [] } }].map((more) => [pulled(DATA_CENTER, more), [['number', 7]]]),
      // Every page, and never on another server.
      [at(CLOUD, ['&page=2', page(cloudPull())], [CLOUD.list, json({ values: [cloudPull(3, { state: 'MERGED' })], next: 'https://api.bitbucket.org/2.0/repositories/team/web/pullrequests?q=x&page=2' })]), [['branch', 'work']]],
      [at(CLOUD, [CLOUD.list, json({ values: [cloudPull(3, { state: 'MERGED' })], next: 'https://evil.example.com/pullrequests?page=2' })]), [['branch', 'work']]],
      [at(DATA_CENTER, ['start=100', page(serverPull())], [DATA_CENTER.list, json({ values: [serverPull(3, { state: 'MERGED' })], isLastPage: false, nextPageStart: 100 })]), [['branch', 'work']]],
    ] as Array<[Outside, Step[]]>,
  },
  'bitbucket-commit': {
    call: drive,
    files: FILES,
    platform: 'linux',
    inputs: both((flavor) => ([
      [[flavor.commit, page(flavor.pull())], ['commit', SHA]], [[flavor.commit, page()], ['commit', SHA]], [[flavor.commit, page(flavor.pull(3), flavor.pull(5, { state: 'MERGED' }))], ['commit', SHA, 'work'], ['commit', SHA, 'other']],
      [[flavor.commit, page(flavor.pull(3, { source: cloudEnd('other'), fromRef: serverEnd('other'), id: undefined, links: undefined }), flavor.pull())], ['commit', SHA, 'work']],
      ...[SHA, SHA.slice(0, 12).toUpperCase(), SHA.slice(0, 6), 'b'.repeat(40)].map((merged) => [[flavor.commit, page(flavor.pull(7, { state: 'MERGED', merge_commit: { hash: merged }, properties: { mergeCommit: { id: merged } } }))], ['commit', SHA, 'work'], ['commit', SHA], ['commit', 'c'.repeat(40)]]),
      [[flavor.commit, page(flavor.pull(7, { state: 'MERGED', destination: null, toRef: null }))], ['commit', 'c'.repeat(40)]],
      ...['{}', 'null', page(null), flavor.refusal(404), flavor.refusal(500), flavor.refusal(401), { status: 202, body: '{}' }].map((answer) => [[flavor.commit, answer], ['commit', SHA, null, { lookupCaller: 'link_pass' }]]),
    ] as Array<[Script, ...Step[]]>).flatMap(([answers, ...steps]) => ['0', '1', { stderr: 'gone' }].map((count) => [{ ...at(flavor, ['rev-list', count], answers), onHost: true }, steps]))),
  },
  'bitbucket-refusals': {
    call: drive,
    files: FILES,
    platform: 'linux',
    inputs: both((flavor) => [
      ...refusals(flavor).flatMap((answer) => [
        [{ ...at(flavor), answers: [[flavor.repository, answer], [flavor.one, json(flavor.pull())], ...flavor.ready] }, [['number', 7], ['sign-in missing', flavor.link], ['blocked'], ['number', 7]]],
        [one(flavor, answer), [['number', 7, { lookupCaller: 'agent' }], ['sign-in missing', flavor.link]]],
        [at(flavor, ['POST', answer]), [['create', INPUT]]],
      ]),
      [at(flavor, ['POST', flavor.refusal(404)]), [['create', INPUT]]], [at(flavor, ['POST', flavor.refusal(409, 'Only one pull request may be open')]), [['create', INPUT]]], [at(flavor, ['POST', flavor.refusal(422)]), [['create', INPUT]]],
      [{ ...at(flavor), answers: [] }, [['number', 7], ['number', 7]]],
      [one(flavor, flavor.refusal(401), flavor.refusal(500), flavor.refusal(500), flavor.refusal(500), flavor.refusal(401), json(flavor.pull())), [['number', 7], ['blocked'], ['sign-in missing', flavor.link], ['number', 7], ['blocked'], ['number', 7], ['save', { ...flavor.signIn, secret: 'again', savedAt: '2026-02-01T00:00:00.000Z' }], ['blocked'], ['sign-in missing', flavor.link], ['number', 7]]],
      [one(flavor, flavor.refusal(401), flavor.refusal(404)), [['number', 7], ['blocked'], ['number', 7], ['blocked']]],
    ]),
  },
  'bitbucket-sign-in': {
    call: drive,
    files: FILES,
    platform: 'linux',
    inputs: [
      ...both((flavor) => [
        [{ ...pulled(flavor), signIns: [] }, [['number', 7], ['url', flavor.link], ['blocked'], ['sign-in missing', flavor.link], ['create', INPUT], ['save', flavor.signIn], ['number', 7], ['blocked'], ['sign-in missing', flavor.link]]],
        [pulled(flavor), [['together', ['number', 7], ['number', 7], ['number', 7], ['number', 7]], ['number', 7], ['wait', 299_999], ['number', 7], ['wait', 1], ['number', 7]]],
        [{ ...at(flavor), answers: [[flavor.repository, flavor.refusal(404), '{}'], [flavor.one, json(flavor.pull())], ...flavor.ready] }, [['together', ['number', 7], ['number', 7]], ['number', 7]]],
      ]),
      ...['https://git.example.com:7990/code/scm/team/web.git', 'ssh://git@git.example.com:7999/team/web.git', 'git@git.example.com:team/web.git', 'https://git.example.com/scm/~dev/web.git', 'https://bitbucket.example.com/scm/a/b.git', 'https://git.example.com:99999/code/scm/team/web.git'].flatMap((remote) =>
        [[SERVER], ['https://git.example.com'], ['https://git.example.com', SERVER], ['https://bitbucket.org']].map((sites) => [elsewhere(remote, ...sites), [['number', 7], ['blocked']]])),
      [elsewhere(DATA_CENTER.remote, SERVER), [SERVER_LINK, 'https://git.example.com/projects/A/repos/b/pull-requests/7', 'https://other.example.com/projects/A/repos/b/pull-requests/7', CLOUD_LINK, 'nothing', ''].map((url) => ['sign-in missing', url])],
      ...[json({ access_token: 'renewed', refresh_token: 'next', expires_in: 7200, scopes: 'pullrequest:write' }), cloudError(400, 'invalid_grant'), cloudError(401), cloudError(500), { offline: 'ENOTFOUND' }, '{}'].map((token) => [{ ...at(CLOUD, ['access_token', token], [CLOUD.one, json(cloudPull())]), signIns: [oauth()] }, [['number', 7], ['blocked'], ['number', 7]]]),
      [{ ...pulled(CLOUD), signIns: [oauth({ expiresAt: '2026-01-02T00:00:00.000Z' })] }, [['number', 7]]],
    ] as Array<[Outside, Step[]]>,
  },
  'bitbucket-checks': {
    call: drive,
    files: FILES,
    platform: 'linux',
    inputs: [
      ...[page(...STATUSES), page(), page(null), '{}', cloudError(404), cloudError(500)].map((statuses) => [at(CLOUD, ['/statuses', statuses], [CLOUD.one, json(cloudPull())]), [['checks', 7]]]),
      ...[page(...STATUSES), page(), page(null), '{}', 'null', serverError(404), serverError(500)].map((builds) => [at(DATA_CENTER, [`/commits/${SHA}?`, builds], [DATA_CENTER.one, json(serverPull())]), [['checks', 7]]]),
      [pulled(DATA_CENTER, { fromRef: null }), [['checks', 7]]], ...[CLOUD, DATA_CENTER].map((flavor) => [one(flavor, flavor.refusal(404)), [['checks', 7]]]),
      [at(CLOUD, ['&page=2', page(build('FAILED', 'two'))], ['/statuses', json({ values: [build('SUCCESSFUL')], next: 'https://api.bitbucket.org/2.0/x/statuses?a=1&page=2' })], [CLOUD.one, json(cloudPull())]), [['checks', 7]]],
      ...[[step('{a}', 'SUCCESSFUL'), step('{b}', 'FAILED'), step('{c}')], [step('{a}', 'ERROR'), step('{b}', 'stopped'), step('{c}', 'SUCCESSFUL')], [step('{a}', 'SUCCESSFUL'), { uuid: '{b}', state: null }], [], [step(undefined, 'FAILED')], [step('')], [null]].map((steps) => [pipeline(page(...steps)), [['log', 'pipeline-41', 1_000], ['log', 'pipeline-41', 12]]]),
      ...['', cloudError(404), cloudError(403), cloudError(500)].map((log) => [pipeline(page(step('{a}')), log), [['log', 'pipeline-41', 1_000]]]), ...['{}', 'null', cloudError(404), cloudError(500)].map((found) => [pipeline(page(step('{a}')), LOG, found), [['log', 'pipeline-41', 1_000]]]),
      [pipeline(page()), ['pipeline-0', 'pipeline-abc', 'pipeline-', 'pipeline-1.5', 'pipeline-9007199254740993', 'status-ci'].map((id) => ['log', id, 1_000])], [at(DATA_CENTER), [['log', 'pipeline-41', 1_000]]],
    ] as Array<[Outside, Step[]]>,
  },
  'bitbucket-create-pull-request': {
    call: drive,
    files: FILES,
    platform: 'linux',
    inputs: both((flavor) => [
      [at(flavor, ['POST', json(flavor.pull())]), [['create', INPUT], ['create', { ...INPUT, draft: true, body: '' }]]], [{ ...at(flavor, ['POST', json(flavor.pull())]), remotes: ['https://github.com/a/b', flavor.remote] }, [['create', INPUT]]],
      ...[{ id: 7 }, { id: 7, links: { self: [], html: null } }, { id: '7' }, { links: {} }].map((created) => [at(flavor, ['POST', json(created)]), [['create', INPUT]]]),
    ]),
  },
  'bitbucket-text': {
    call: drive,
    files: FILES,
    platform: 'linux',
    inputs: [texts([
      '', CLOUD_LINK, SERVER_LINK, `${CLOUD_LINK}\n${SERVER_LINK.replace(/7$/, '12')} and`, `${ESC}[32m${CLOUD_LINK}${ESC}[0m`, `${CLOUD_LINK}${'x'.repeat(4_096)}`, `${CLOUD_LINK}${' '.repeat(4_096 - CLOUD_LINK.length)}`, 'https://bitbucket.org/team/web/pull-requests/new?source=work', `${CLOUD_LINK}-x`, `${CLOUD_LINK}/diff`,
      'https://git.example.com/users/dev/repos/web/pull-requests/3/overview', 'curl https://api.bitbucket.org/2.0/repositories/team/web/pullrequests', 'curl https://x/rest/api/1.0/projects/A/repos/b/pull-requests', 'curl https://x/rest/api/latest/users/a/repos/b/pull-requests', 'curl https://x/rest/api/2/projects/A/pull-requests',
      CLOUD.remote, DATA_CENTER.remote, 'https://dev@bitbucket.org/team/web.git', 'ssh://git@git.example.com:7999/~dev/web.git', 'git@altssh.bitbucket.org:team/web.git', 'https://github.com/a/b.git', 'https://bitbucket.example.com/scm/a/b.git',
    ], ['them/web', 'web', 'a/b/c', '~dev/web'], [CLOUD_SIGN_IN, SERVER_SIGN_IN])],
  },
};
