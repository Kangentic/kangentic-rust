// The GitLab connector over the real client and sign-ins, with a scripted network.
import { clearAskedGitLabScopes } from '../../../../src/main/boards/adapters/gitlab/credential-scopes';
import { forgetCachedGitLabCredentials, saveGitLabCredential, store, warmGitLabCredentialCache } from '../../../../src/main/boards/adapters/gitlab/credential-store';
import { clearGitLabRenewals } from '../../../../src/main/boards/adapters/gitlab/fresh-credential';
import { clearGitLabProjectsSeen, clearGitLabSourceProjects, gitLabMRConnector, resetRefusedGitLabSignIns, stripGitLabLogLine } from '../../../../src/main/pr/adapters/gitlab/gitlab-connector';
import type { PRCreateInput } from '../../../../src/main/pr/shared/pr-connector';
import { driver, FILES, texts, type Answer, type Outside, type Step } from './outside';

const drive = driver(gitLabMRConnector, () => {
  clearAskedGitLabScopes();
  clearGitLabRenewals();
  clearGitLabProjectsSeen();
  clearGitLabSourceProjects();
  resetRefusedGitLabSignIns();
}, { store, save: saveGitLabCredential, forget: forgetCachedGitLabCredentials, warm: warmGitLabCredentialCache } as never);
/** Forgets every sign-in and all it learned. */
export const resetGitLab = () => drive({ remotes: null, answers: [] }, []);

const json = JSON.stringify;
const ESC = '\u001b';
const SHA = 'a'.repeat(40);
const REMOTE = 'git@gitlab.com:group/web.git';
const LINK = 'https://gitlab.com/group/web/-/merge_requests/7';
const INPUT: PRCreateInput = { head: 'work', base: 'main', title: 'Add é', body: 'Why\n\n- "one"', draft: false };
const SIGN_IN = { site: 'https://gitlab.com', method: 'token', secret: 'first', account: 'dev', savedAt: '2026-01-01T00:00:00.000Z', scopes: ['api'] };
const signedIn = (more: object = {}) => ({ ...SIGN_IN, ...more });

const REQUEST = {
  iid: 7, state: 'opened', draft: false, source_branch: 'work', target_branch: 'main', source_project_id: 1, target_project_id: 1, web_url: LINK, updated_at: '2026-06-01T10:00:00.000Z', sha: SHA,
  detailed_merge_status: 'mergeable', has_conflicts: false, head_pipeline: { id: 55, status: 'success', web_url: 'https://gitlab.com/group/web/-/pipelines/55' },
};
const request = (more: object = {}) => json({ ...REQUEST, ...more });
const numbered = (iid: number, more: object = {}) => ({ ...REQUEST, iid, web_url: LINK.replace('7', String(iid)), ...more });
const PROJECT: [string, ...Answer[]] = ['group%2Fweb as', '{"id":1}'];
const at = (...answers: Array<[string, ...Answer[]]>): Outside => ({ remotes: [REMOTE], signIns: [SIGN_IN], answers: [PROJECT, ...answers] });
const one = (...answers: Answer[]) => at(['/merge_requests/7 as', ...answers]);
const refusal = (status: number, message?: unknown): Answer => ({ status, body: json(message === undefined ? {} : { message }) });

const STATUSES = [
  'mergeable', 'conflict', 'ci_still_running', 'ci_must_pass', 'not_approved', 'requested_changes', 'discussions_not_resolved', 'need_rebase', 'blocked_status', 'external_status_checks', 'jira_association_missing',
  'merge_request_blocked', 'merge_time', 'security_policy_violations', 'security_policy_pipeline_check', 'locked_paths', 'locked_lfs_files', 'title_regex', 'commits_status', 'draft_status', 'not_open',
  'checking', 'unchecked', 'preparing', 'approvals_syncing', 'newer_than_this_list', null,
];
const PIPELINES = ['success', 'failed', 'canceled', 'running', 'created', 'waiting_for_resource', 'preparing', 'pending', 'scheduled', 'waiting_for_callback', 'skipped', 'manual', null];
const folded = (more: object): [Outside, Step[]] => [one(request(more)), [['readiness', 7]]];

const fork = (project: Answer, more: object = {}) => at(['/projects/2 as', project], ['/merge_requests/7 as', request({ source_project_id: 2, ...more })]);
const member = (project: number | null, group: number | null) => json({ path_with_namespace: 'them/web', permissions: { project_access: project && { access_level: project }, group_access: group && { access_level: group } } });
const commits = (...items: unknown[]): [string, ...Answer[]] => ['/repository/commits/', json(items)];
const REFUSALS: Answer[] = [
  refusal(401), refusal(403, 'insufficient_scope'), refusal(403), refusal(400, { base: ['is not there'] }), refusal(408), refusal(429, 'Slow down'), refusal(500), refusal(502), { status: 503, body: 'busy', headers: { 'retry-after': '2' } },
  { offline: 'ECONNREFUSED' }, { offline: 'timeout' }, '<html>', 'null', '[]', '{}',
];
const JOBS = [
  { id: 1, name: 'build', stage: 'build', status: 'success', web_url: 'https://gitlab.com/group/web/-/jobs/1' }, { id: 2, name: 'lint', stage: 'test', status: 'failed', allow_failure: true }, { id: 3, name: 'unit', stage: null, status: 'failed', web_url: null },
  ...['canceled', 'skipped', 'manual', 'running', 'pending', 'created', 'other'].map((status, index) => ({ id: index + 4, name: status, status })),
];
const checks = (jobs: Answer[], bridges: Answer[], more: object = {}) => at(['/merge_requests/7 as', request(more)], ['/jobs?', ...jobs], ['/bridges?', ...bridges]);
const LOG = [
  'section_start:1767225600:prepare\r\u001b[0KPreparing', '2026-01-01T00:00:00.000000Z 00O Running tests', '2026-01-01T00:00:01.000000Z 01E+more of it', '2026-01-01T00:00:01Z plain time', '10%\r50%\r100%', 'windows\r', 'twice\r\r',
  `${ESC}[31mFAIL${ESC}[0m é`, 'section_end:1767225600:prepare', '',
].join('\n');
const trace = (...answers: Answer[]) => at(['/trace', ...answers]);
const own = { site: 'https://git.example.com:8443', secret: 'second' };
const prefixed = { site: 'https://git.example.com/gitlab', secret: 'third' };
const elsewhere = (remote: string, ...signIns: object[]): Outside => ({ remotes: [remote], signIns: signIns.map(signedIn) as never, answers: [['/merge_requests/7 as', request()], ['/projects/', '{"id":1}']] });
const oauth = (more: object = {}) => signedIn({ method: 'oauth', refreshToken: 'again', expiresAt: '2025-12-31T00:00:00.000Z', ...more });
const TOKENS = json({ access_token: 'renewed', refresh_token: 'next', expires_in: 7200, scope: 'api' });
const renewing = (token: Answer, answer: Answer = request()): Outside => ({ ...at(['/oauth/token', token], ['/merge_requests/7 as', answer]), signIns: [oauth()] });
const scoped = (scopes: string[] | undefined, more: object = {}, ...answers: Array<[string, ...Answer[]]>): Outside => ({ remotes: [REMOTE], signIns: [signedIn({ scopes, ...more })], answers });

export default {
  'gitlab-readiness': {
    call: drive,
    files: FILES,
    platform: 'linux',
    inputs: [
      ...STATUSES.flatMap((status) => PIPELINES.map((pipeline) => folded({ detailed_merge_status: status, head_pipeline: pipeline && { id: 1, status: pipeline } }))),
      folded({ has_conflicts: true }), folded({ detailed_merge_status: undefined }), folded({ head_pipeline: undefined }), folded({ detailed_merge_status: undefined, head_pipeline: undefined, has_conflicts: true }), folded({ head_pipeline: { id: 1 } }),
    ] as Array<[Outside, Step[]]>,
  },
  'gitlab-merge-request': {
    call: drive,
    files: FILES,
    platform: 'linux',
    inputs: [
      ...[{}, { state: 'merged' }, { state: 'closed' }, { state: 'locked' }, { draft: true }, { work_in_progress: true, draft: undefined }, { state: 'merged', draft: true }, { sha: null }, { sha: '' }, { source_branch: '' }, { updated_at: undefined }, { source_project_id: undefined }]
        .map((more) => [one(request(more)), [['number', 7]]]),
      [one(refusal(404)), [['number', 7], ['url', LINK]]],
      [at(['/merge_requests/9 as', request({ iid: 9 })], ['them%2Fdeep%2Fsite as', '{}']), [['url', 'https://gitlab.com/them/deep/site/-/merge_requests/9#note_1'], ['url', 'https://github.com/a/b/pull/7'], ['url', 'https://git.example.com/a/b/-/merge_requests/7']]],
      ...[null, [], ['https://github.com/a/b'], ['https://github.com/a/b', REMOTE]].map((remotes) => [{ ...one(request()), remotes }, [['number', 7], ['branch', 'work'], ['commit', SHA], ['checks', 7], ['log', 'job-1', 100], ['create', INPUT], ['blocked']]]),
      // The branch's list, and then the whole of the best.
      [at(['/merge_requests?', json([numbered(3, { source_project_id: 2 }), numbered(7), numbered(5, { state: 'merged' })])], ['/merge_requests/7 as', request({ detailed_merge_status: 'not_approved' })]), [['branch', 'work', 'main'], ['branch', 'é/"x" y&z'], ['branch', 'work', 'release', { lookupCaller: 'refresh_poll' }]]],
      // One without a number and an address does not matter while another is better.
      [at(['/merge_requests?', json([numbered(3, { state: 'merged', iid: undefined, web_url: undefined }), numbered(7)])], ['/merge_requests/7 as', request()]), [['branch', 'work']]],
      [at(['/merge_requests?', json([numbered(7)])]), [['branch', 'work']]], [at(['/merge_requests?', '[]']), [['branch', 'work']]], [at(['/merge_requests?', json([numbered(3, { source_project_id: 2 })])]), [['branch', 'work']]],
      [at(['/merge_requests?', json([numbered(5, { state: 'merged' }), numbered(6, { state: 'closed', updated_at: '2026-06-03T00:00:00.000Z' })])], ['/merge_requests/', refusal(500)]), [['branch', 'work']]],
      ...['{}', 'null', '[null]', '<html>', refusal(404)].map((answer) => [at(['/merge_requests?', answer], commits()), [['branch', 'work', null, { lookupCaller: 'person' }]]]),
    ] as Array<[Outside, Step[]]>,
  },
  'gitlab-fork': {
    call: drive,
    files: FILES,
    platform: 'linux',
    inputs: [
      ...[undefined, true, false].flatMap((allowed) => [[null, null], [20, null], [30, null], [null, 40], [20, 30], [20, 10]].map(([project, group]) => [fork(member(project, group), { allow_collaboration: allowed }), [['number', 7]]])),
      ...[json({ path_with_namespace: 'them/web' }), json({ path_with_namespace: 'them/web', permissions: null }), json({ path_with_namespace: '' }), '{}', 'null'].map((project) => [fork(project, { allow_collaboration: false }), [['number', 7]]]),
      [fork(member(30, null)), [['number', 7], ['number', 7], ['wait', 299_999], ['number', 7], ['wait', 1], ['number', 7]]],
      ...[refusal(404), refusal(403), refusal(500)].map((project) => [fork(project), [['number', 7], ['number', 7], ['wait', 300_000], ['number', 7]]]),
      // The fork is gone, and its id with it.
      [fork(member(30, null), { source_project_id: null }), [['number', 7]]], [fork(member(30, null), { target_project_id: null }), [['number', 7]]],
    ] as Array<[Outside, Step[]]>,
  },
  'gitlab-commit': {
    call: drive,
    files: FILES,
    platform: 'linux',
    inputs: ([
      [commits(numbered(7)), ['commit', SHA]], [commits(), ['commit', SHA]], [commits(numbered(3, { source_project_id: 2 }), numbered(7), numbered(8, { source_branch: 'other' })), ['commit', SHA, 'other'], ['commit', SHA, 'none']],
      [commits(numbered(3, { source_branch: 'other', iid: undefined, web_url: undefined }), numbered(7)), ['commit', SHA, 'work']],
      ...['merge_commit_sha', 'squash_commit_sha', 'merged_commit_sha'].map((key) => [commits(numbered(7, { [key]: SHA, state: 'merged', sha: 'b' })), ['commit', SHA, 'work']]),
      [commits(numbered(7, { state: 'merged' })), ['commit', SHA, 'work'], ['commit', SHA, 'other'], ['commit', SHA]], [commits(numbered(7, { state: 'merged', sha: 'b' })), ['commit', SHA]],
      ...['{}', 'null', '[null]', refusal(404), refusal(500), refusal(401)].map((answer) => [['/repository/commits/', answer], ['commit', SHA, null, { lookupCaller: 'link_pass' }]]),
    ] as Array<[[string, ...Answer[]], ...Step[]]>).flatMap(([answers, ...steps]) => ['0', '1', { stderr: 'gone' }].map((count) => [{ ...at(answers, ['rev-list', count]), onHost: true }, steps])) as Array<[Outside, Step[]]>,
  },
  'gitlab-refusals': {
    call: drive,
    files: FILES,
    platform: 'linux',
    inputs: [
      ...REFUSALS.flatMap((answer) => [
        [{ ...one(request()), answers: [['group%2Fweb as', answer], ['/merge_requests/7 as', request()]] }, [['number', 7], ['sign-in missing', LINK], ['blocked'], ['number', 7]]],
        // A merge request without a number and an address is left out. The original answers with neither, and the port says it is a bad shape.
        ...(answer === '[]' || answer === '{}' ? [] : [[one(answer), [['number', 7, { lookupCaller: 'agent' }], ['sign-in missing', LINK]]]]),
        [at(['POST', answer]), [['create', INPUT]]],
      ]),
      [at(['POST', refusal(404)]), [['create', INPUT]]], [at(['POST', refusal(409, ['Another open merge request already exists: !7'])]), [['create', INPUT]]], [at(['POST', refusal(422)]), [['create', INPUT]]],
      [{ ...at(), answers: [] }, [['number', 7], ['number', 7]]],
      // A refused sign-in stays refused until it is saved again, or GitLab takes it.
      [one(refusal(401), refusal(500), refusal(401), request()), [['number', 7], ['blocked'], ['sign-in missing', LINK], ['number', 7], ['blocked'], ['number', 7], ['save', signedIn({ secret: 'second', savedAt: '2026-02-01T00:00:00.000Z' })], ['blocked'], ['sign-in missing', LINK], ['number', 7]]],
      [one(refusal(401), refusal(404)), [['number', 7], ['blocked'], ['number', 7], ['blocked']]],
      [one(refusal(401), refusal(403)), [['number', 7], ['blocked'], ['number', 7], ['blocked']]],
    ] as Array<[Outside, Step[]]>,
  },
  'gitlab-sign-in': {
    call: drive,
    files: FILES,
    platform: 'linux',
    inputs: [
      [{ ...one(request()), signIns: [] }, [['number', 7], ['url', LINK], ['blocked'], ['sign-in missing', LINK], ['create', INPUT], ['save', SIGN_IN], ['number', 7], ['blocked'], ['sign-in missing', LINK]]],
      ...['https://git.example.com:8443/group/web.git', 'ssh://git@git.example.com:2222/group/web.git', 'git@git.example.com:group/web.git', 'https://git.example.com/gitlab/group/web.git', 'http://git.example.com/group/web', 'https://gitlab.example.com:9443/a/b.git', 'https://git.example.com:99999/group/web.git'].flatMap((remote) =>
        [[own], [prefixed], [own, prefixed], [{}]].map((signIns) => [elsewhere(remote, ...signIns), [['number', 7], ['blocked']]])),
      [elsewhere(REMOTE, own, prefixed), ['https://git.example.com:8443/a/b/-/merge_requests/7', 'https://git.example.com/gitlab/a/b/-/merge_requests/7', 'https://git.example.com/a/b/-/merge_requests/7', 'https://GIT.example.com/a', 'https://other.example.com/a/b/-/merge_requests/7', LINK, 'nothing', ''].map((url) => ['sign-in missing', url])],
      // One read of the project serves all who ask, and one that failed is not kept.
      [one(request()), [['together', ['number', 7], ['number', 7], ['number', 7], ['number', 7]], ['number', 7], ['wait', 299_999], ['number', 7], ['wait', 1], ['number', 7]]],
      [{ ...at(), answers: [['group%2Fweb as', refusal(404), '{}'], ['/merge_requests/7 as', request()]] }, [['together', ['number', 7], ['number', 7]], ['number', 7]]],
      // A sign-in through the browser is renewed before it runs out.
      [renewing(TOKENS), [['number', 7], ['number', 7], ['blocked']]], [renewing(TOKENS, refusal(401)), [['number', 7], ['blocked']]], [{ ...renewing(TOKENS), signIns: [oauth({ expiresAt: '2026-01-02T00:00:00.000Z' })] }, [['number', 7]]],
      ...[refusal(400, 'invalid_grant'), refusal(401), refusal(500), { offline: 'ENOTFOUND' }, '{}'].map((token) => [renewing(token), [['number', 7], ['blocked'], ['sign-in missing', LINK]]]),
      // What a sign-in may do.
      [scoped(['api', 'read_user']), [['blocked']]], [scoped(['read_api']), [['blocked']]], [scoped([]), [['blocked']]],
      ...[json({ scopes: ['read_api'] }), json({ scopes: ['api'] }), '{}', 'null', refusal(403), refusal(404), refusal(401), refusal(500), '<html>', { offline: 'ECONNRESET' }].map((answer) => [scoped(undefined, {}, ['/personal_access_tokens/self', answer]), [['blocked'], ['blocked'], ['wait', 300_000], ['blocked']]]),
      ...[json({ scope: ['read_api'] }), 'null', refusal(401)].map((answer) => [scoped(undefined, { method: 'oauth' }, ['/oauth/token/info', answer]), [['blocked'], ['blocked']]]),
    ] as Array<[Outside, Step[]]>,
  },
  'gitlab-checks': {
    call: drive,
    files: FILES,
    platform: 'linux',
    inputs: [
      [checks([json(JOBS)], [json([{ id: 90, name: 'deploy', stage: 'deploy', status: 'running', web_url: 'https://gitlab.com/x' }, { id: 91, name: 'other', status: 'success' }])]), [['checks', 7]]],
      [checks([{ status: 200, body: json(JOBS.slice(0, 1)), headers: { 'x-next-page': '2' } }, { status: 200, body: json(JOBS.slice(1, 2)), headers: { 'x-next-page': '' } }], ['[]'], { head_pipeline: { id: 55, status: 'failed' } }), [['checks', 7]]],
      [checks(['[]'], ['[]'], { head_pipeline: null }), [['checks', 7]]], [checks(['[]'], ['[]'], { head_pipeline: undefined }), [['checks', 7]]], [one(refusal(404)), [['checks', 7]]],
      ...['{}', '[null]', refusal(403), refusal(500)].flatMap((answer) => [[checks([answer], ['[]']), [['checks', 7]]], [checks(['[]'], [answer]), [['checks', 7]]]]),
      [trace(LOG), [['log', 'job-3', 1_000], ['log', 'job-3', 20], ['log', 'bridge-3', 1_000], ['log', 'job-9007199254740991', 1_000]]],
      [trace(LOG), ['job-0', 'job--3', 'job-abc', 'job-', 'job-1.5', 'job-9007199254740993', 'job-1e3x', '3'].map((id) => ['log', id, 1_000])],
      ...['', refusal(404), refusal(403), refusal(500), { offline: 'EPIPE' }].map((answer) => [trace(answer), [['log', 'job-3', 1_000]]]),
    ] as Array<[Outside, Step[]]>,
  },
  'gitlab-create-merge-request': {
    call: drive,
    files: FILES,
    platform: 'linux',
    inputs: [
      [at(['POST', request()]), [['create', INPUT], ['create', { ...INPUT, draft: true, body: '' }]]], [{ ...at(['POST', request()]), remotes: ['https://github.com/a/b', REMOTE] }, [['create', INPUT]]],
      ...[{ iid: 7 }, { web_url: LINK }, { iid: '7', web_url: LINK }].map((created) => [at(['POST', json(created)]), [['create', INPUT]]]),
    ] as Array<[Outside, Step[]]>,
  },
  'gitlab-text': {
    call: drive,
    files: FILES,
    platform: 'linux',
    inputs: [texts([
      '', LINK, `${LINK}\nhttps://gitlab.com/a/b/c/d/-/merge_requests/12 and`, `${ESC}[32m${LINK}${ESC}[0m`, `${LINK}${'x'.repeat(4_096)}`, `${LINK}${' '.repeat(4_096 - LINK.length)}`, 'https://gitlab.com/group/web/-/merge_requests/new?x=1', 'https://git.example.com:8443/a/b/-/merge_requests/3/diffs',
      'glab mr create --fill', 'glab  mr view', 'glab mr merge 7', 'glab mr update 7', 'glab mr list', ' glab mr create', 'curl https://gitlab.com/api/v4/projects/1/merge_requests', 'curl https://gitlab.com/api/v4/projects/merge_requests',
      REMOTE, 'https://gitlab.com/group/sub/web.git', 'https://git.example.com:8443/group/web.git', 'ssh://git@git.example.com:2222/group/web.git', 'https://git.example.com/gitlab/group/web', 'https://github.com/a/b.git', 'https://user@gitlab.internal/a/b',
    ], ['them/web', 'web', 'a/b/c'], [SIGN_IN, signedIn(own), signedIn(prefixed)])],
  },
  'strip-gitlab-log-line': { call: stripGitLabLogLine, inputs: [...LOG.split('\n'), '\r', 'a\rb\r', 'x section_start:1:a[collapsed=true]\r', '2026-01-01T00:00:00.000Z 0gO x', 'xsection_end:12:nameé y', 'section_start:1:a section_end:2:b\rc'].map((line) => [line]) },
};
