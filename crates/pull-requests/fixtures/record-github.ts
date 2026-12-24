// The GitHub connector over the real gh client, with a scripted gh.
import { actionsJobId, gitHubPRConnector, resetBaseRuleCachesForTests, stripActionsLogPrefix } from '../../../src/main/pr/adapters/github/github-connector';
import type { PRCheck, PRCreateInput, PRResolveOptions } from '../../../src/main/pr/shared/pr-connector';
import { FILES, play, type Answer, type Outside, type Step } from './outside';

const HERE = '/repo';
const BYPASS = { bypassCountsAsReady: true };

async function step([method, ...given]: Step): Promise<unknown> {
  const connector = gitHubPRConnector;
  const options = (index: number) => (given[index] ?? undefined) as PRResolveOptions | undefined;
  const text = (index: number) => (given[index] ?? undefined) as string | undefined;
  switch (method) {
    case 'branch': return connector.resolveForBranch!(HERE, text(0)!, text(1), options(2));
    case 'number': return connector.resolveByNumber!(HERE, given[0] as number, options(1));
    case 'readiness': return (await connector.resolveByNumber!(HERE, given[0] as number, options(1)))?.mergeReadiness;
    case 'commit': return connector.resolveByCommit!(HERE, text(0)!, text(1), options(2));
    case 'url': return connector.resolveByUrl!(text(0)!, HERE, options(1));
    case 'checks': return connector.listChecks!(HERE, given[0] as number);
    case 'log': return connector.fetchCheckLog!(HERE, 1, { url: given[0] } as PRCheck, given[1] as number);
    case 'create': return connector.createPullRequest!(HERE, given[0] as PRCreateInput);
    default: throw new Error(method);
  }
}

function drive(outside: Outside, steps: Step[]) {
  resetBaseRuleCachesForTests();
  return play(outside, steps, step);
}

const json = JSON.stringify;
const graph = (pullRequest: unknown) => json({ data: { repository: { pullRequest } } });
const run = (status: string, conclusion: string | null = null, name = 'CI') => ({ __typename: 'CheckRun', name, status, conclusion });
const context = (state: string, name = 'ci/legacy') => ({ __typename: 'StatusContext', context: name, state });
const GREEN = run('COMPLETED', 'SUCCESS');
const BUSY = run('IN_PROGRESS');

const pull = (more: object = {}) => ({
  number: 7, url: 'https://github.com/owner/repo/pull/7', state: 'OPEN', isDraft: false, headRefName: 'work', baseRefName: 'main', updatedAt: '2026-06-01T00:00:00Z',
  isCrossRepository: false, mergeable: 'MERGEABLE', mergeStateStatus: 'CLEAN', reviewDecision: '', headRefOid: 'a'.repeat(40),
  headRepository: { name: 'repo' }, headRepositoryOwner: { login: 'owner' }, maintainerCanModify: false, ...more,
});
const view = (more: object = {}): [string, Answer] => ['pr view 7', json(pull(more))];

const ROLLUPS: unknown[] = [
  undefined, [], [GREEN], [GREEN, BUSY], ...['QUEUED', 'PENDING', 'WAITING', 'REQUESTED', 'SOMETHING_NEW'].map((status) => [run(status)]),
  [run('QUEUED'), BUSY], [context('PENDING')], [context('EXPECTED')], [context('SUCCESS')], [context('SOMETHING_NEW')], [{ __typename: 'Newer' }],
  ...['FAILURE', 'TIMED_OUT', 'CANCELLED', 'ACTION_REQUIRED', 'STARTUP_FAILURE', 'SKIPPED', 'NEUTRAL', 'STALE', 'SOMETHING_NEW', ''].map((conclusion) => [run('COMPLETED', conclusion), BUSY]),
  [run('COMPLETED', 'STALE')], [run('COMPLETED', null)], [run('COMPLETED', 'SKIPPED'), run('COMPLETED', 'NEUTRAL')], [context('ERROR'), BUSY], [context('FAILURE'), GREEN],
];
const MERGE_STATES = ['CLEAN', 'HAS_HOOKS', 'UNSTABLE', 'BLOCKED', 'BEHIND', 'DRAFT', 'DIRTY', 'UNKNOWN', 'SOMETHING_NEW', undefined];
const REVIEWS = ['', 'APPROVED', 'REVIEW_REQUIRED', 'CHANGES_REQUESTED'];

const classicRule = (viewerCanMergeAsAdmin: boolean, requiredStatusCheckContexts: unknown) => graph({ viewerCanMergeAsAdmin, baseRef: { branchProtectionRule: { requiredStatusCheckContexts } } });
const NO_CLASSIC_RULE = graph({ viewerCanMergeAsAdmin: false, baseRef: { branchProtectionRule: null } });
const required = (...contexts: string[]) => json({ data: { repository: { ref: { branchProtectionRule: { requiredStatusCheckContexts: contexts } } } } });
const rule = (type: string, ruleset_id: number, contexts: string[] = []) => ({ type, ruleset_id, parameters: { required_status_checks: contexts.map((name) => ({ context: name })) } });
const can = (mode: string) => json({ current_user_can_bypass: mode });
const GONE: Answer = { stderr: 'HTTP 404: Not Found' };

/** A numbered pull request for each combination, so that one script answers them all. */
function table(mergeStateStatus: string | undefined, bypass: Answer): [Outside, Step[]] {
  const answers: Outside['answers'] = [['viewerCanMergeAsAdmin', bypass], ['rules/branches', GONE], ['branchProtectionRule', required()]];
  const steps: Step[] = [];
  REVIEWS.forEach((reviewDecision, review) => ROLLUPS.forEach((statusCheckRollup, rollup) => {
    const number = 1_000 + review * 100 + rollup;
    answers.push([`pr view ${number}`, json(pull({ number, mergeStateStatus, reviewDecision, statusCheckRollup }))]);
    steps.push(['readiness', number, BYPASS]);
  }));
  return [{ remotes: ['https://github.com/owner/repo.git'], answers }, steps];
}

const at = (...answers: Outside['answers']): Outside => ({ remotes: ['https://github.com/owner/repo.git'], answers });
const onHost = (...answers: Outside['answers']): Outside => ({ ...at(...answers), onHost: true });
const blocked = (more: object = {}) => view({ mergeStateStatus: 'BLOCKED', reviewDecision: 'REVIEW_REQUIRED', statusCheckRollup: [GREEN], ...more });
const REQUIRED: [string, Answer] = ['ref(qualifiedName', required('CI')];
const probes = (rules: unknown[], ...modes: Array<[string, ...Answer[]]>): Outside => at(
  blocked(), ['viewerCanMergeAsAdmin', NO_CLASSIC_RULE], REQUIRED, ['rules/branches', json(rules)], ...modes,
);
const MINUTE = 60_000;

const fork = (more: object = {}) => view({ isCrossRepository: true, headRepositoryOwner: { login: 'contributor' }, ...more });
const permission = (viewerPermission: unknown): [string, Answer] => ['viewerPermission', graph({ headRepository: { viewerPermission } })];

const SHA = 'c'.repeat(40);
const commitPull = (number: number, more: object = {}) => ({
  number, html_url: `https://github.com/owner/repo/pull/${number}`, state: 'open', draft: false, merged_at: null, merge_commit_sha: null, updated_at: `2026-06-0${number}T00:00:00Z`,
  head: { ref: `work-${number}`, sha: SHA, repo: { full_name: 'owner/repo' } }, base: { ref: 'main', repo: { full_name: 'owner/repo' } }, ...more,
});
const commits = (...pulls: unknown[]): [string, Answer] => ['/pulls', json(pulls)];
const base = (ref: string) => ({ base: { ref, repo: { full_name: 'owner/repo' } } });

const JOB = 'https://github.com/owner/repo/actions/runs/11/job/22';
const CHECKS = [
  { ...run('COMPLETED', 'FAILURE', 'build'), detailsUrl: JOB, workflowName: 'CI', startedAt: '2026-06-01T00:00:00Z' },
  { ...run('COMPLETED', 'SUCCESS', 'build'), detailsUrl: JOB.replace('22', '23'), workflowName: 'CI', startedAt: '2026-06-01T01:00:00Z' },
  { ...run('IN_PROGRESS', null, 'build'), detailsUrl: 'https://ci.example.com:8443/1', workflowName: 'CI', startedAt: '2026-06-01T00:00:00Z' },
  { ...run('COMPLETED', 'SKIPPED', 'docs'), detailsUrl: 'not a url', workflowName: '' }, { ...run('COMPLETED', 'STALE', 'docs'), startedAt: '' },
  run('COMPLETED', null, 'odd'), run('COMPLETED', 'SOMETHING_NEW', 'new'), run('QUEUED', null, 'later'), { __typename: 'Newer' },
  { ...context('SUCCESS', 'deploy'), targetUrl: 'https://deploy.example.com/1', startedAt: '2026-06-01T00:00:00Z' }, { ...context('FAILURE', 'deploy'), startedAt: '2026-06-01T00:00:00Z' },
  context('ERROR', 'lint'), context('EXPECTED', 'wait'), context('PENDING', 'wait 2'),
];
const LOG = ['build\tRun\t2026-06-01T00:00:00.0000000Z start', 'build\tRun\t2026-06-01T00:00:01.0000000Z ##[error]it broke', 'build\tEnd\t2026-06-01T00:00:02.0000000Z cleaning'].join('\n');
const INPUT: PRCreateInput = { head: 'work', base: 'main', title: 'A "title"', body: 'Why\n\u00e9 \u{1F600}\n', draft: false };

const ESC = '\u001b';
const LINK = 'https://github.com/owner/repo/pull/7';

export default {
  'github-readiness': {
    call: drive,
    files: FILES,
    platform: 'linux',
    inputs: [
      ...MERGE_STATES.map((state) => table(state, classicRule(true, ['CI']))), table('BLOCKED', classicRule(true, ['other'])), table('BEHIND', classicRule(true, null)), table('BLOCKED', classicRule(false, [])),
      [at(view({ mergeStateStatus: undefined, mergeable: undefined })), [['readiness', 7]]], [at(view({ mergeStateStatus: undefined, mergeable: 'CONFLICTING' })), [['readiness', 7]]],
      [at(blocked()), [['readiness', 7], ['readiness', 7, { bypassCountsAsReady: false }]]], [at(blocked({ isDraft: true })), [['readiness', 7, BYPASS]]], [at(blocked({ state: 'MERGED' })), [['readiness', 7, BYPASS]]],
      [at(blocked(), REQUIRED, ['viewerCanMergeAsAdmin', GONE]), [['readiness', 7, BYPASS]]],
      ...[['CI'], ['CI', 'other'], ['ci/legacy']].map((names) => [at(view({ mergeStateStatus: 'BLOCKED', statusCheckRollup: [GREEN, context('SUCCESS')] }), ['ref(qualifiedName', required(...names)]), [['readiness', 7]]]),
    ] as Array<[Outside, Step[]]>,
  },
  'github-ruleset-bypass': {
    call: drive,
    files: FILES,
    platform: 'linux',
    inputs: [
      ...['always', 'pull_requests_only', 'exempt', 'never', 'sometimes'].map((mode) => [probes([rule('pull_request', 1)], ['rulesets/1', can(mode)]), [['readiness', 7, BYPASS]]]),
      [probes([rule('pull_request', 1), rule('update', 2)], ['rulesets/1', can('always')], ['rulesets/2', can('never')]), [['readiness', 7, BYPASS], ['wait', 9 * MINUTE], ['readiness', 7, BYPASS], ['wait', MINUTE], ['readiness', 7, BYPASS]]],
      [probes([rule('pull_request', 1), rule('update', 2)], ['rulesets/1', can('always')], ['rulesets/2', GONE, can('always')]), [['readiness', 7, BYPASS], ['wait', 2 * MINUTE - 1], ['readiness', 7, BYPASS], ['wait', 1], ['readiness', 7, BYPASS]]],
      [probes([rule('update', 2)]), [['readiness', 7, BYPASS]]], [probes([]), [['readiness', 7, BYPASS]]],
      [probes([rule('pull_request', 1), rule('required_status_checks', 1, ['CI', 'other'])], ['rulesets/1', can('always')]), [['readiness', 7, BYPASS]]],
      [at(blocked(), ['viewerCanMergeAsAdmin', NO_CLASSIC_RULE], ['ref(qualifiedName', GONE, required('CI')], ['rules/branches', GONE]), [['readiness', 7, BYPASS], ['readiness', 7, BYPASS], ['readiness', 7, BYPASS], ['wait', 10 * MINUTE], ['readiness', 7, BYPASS]]],
      [at(blocked({ baseRefName: '' }), ['viewerCanMergeAsAdmin', NO_CLASSIC_RULE]), [['readiness', 7, BYPASS]]],
      [at(blocked({ url: '' }), ['viewerCanMergeAsAdmin', NO_CLASSIC_RULE], REQUIRED, ['rules/branches', '[]']), [['readiness', 7, BYPASS], ['readiness', 7, BYPASS]]],
      // The oldest of 33 base branches is forgotten.
      [
        at(...Array.from({ length: 33 }, (_one, index): [string, Answer] => [`pr view ${100 + index}`, json(pull({ mergeStateStatus: 'BLOCKED', baseRefName: `base-${index}` }))]), REQUIRED),
        [...Array.from({ length: 33 }, (_one, index): Step => ['readiness', 100 + index]), ['readiness', 101], ['readiness', 100], ['readiness', 101]],
      ],
    ] as Array<[Outside, Step[]]>,
  },
  'github-pull-request': {
    call: drive,
    files: FILES,
    platform: 'linux',
    inputs: [
      [at(view()), [['number', 7], ['number', 7, { lookupCaller: 'refresh_poll' }]]], [onHost(view()), [['number', 7]]], [{ ...onHost(view()), remotes: ['git@bitbucket.org:a/b'] }, [['number', 7], ['branch', 'work'], ['commit', SHA], ['checks', 7], ['log', JOB, 100]]],
      [{ ...onHost(view()), remotes: null }, [['number', 7]]], [{ ...onHost(view()), remotes: ['/srv/repo', 'https://github.com/owner/repo'] }, [['number', 7]]],
      ...[{ state: 'MERGED' }, { state: 'CLOSED', isDraft: true }, { isDraft: true }, { headRefOid: '' }, { headRefName: '' }].map((more) => [at(view(more)), [['number', 7]]]),
      ...['ADMIN', 'MAINTAIN', 'WRITE', 'TRIAGE', 'READ', 'SUPERUSER', null].map((right) => [at(fork(), permission(right)), [['number', 7]]]),
      [at(fork({ maintainerCanModify: true })), [['number', 7]]], [at(fork({ maintainerCanModify: undefined })), [['number', 7]]], [at(fork({ headRepository: null, headRepositoryOwner: null })), [['number', 7]]],
      [at(fork({ headRepository: { name: '' } })), [['number', 7]]], [at(fork(), ['viewerPermission', GONE]), [['number', 7]]], [onHost(fork(), permission('WRITE')), [['number', 7]]],
      [at(['pr view 7', GONE]), [['number', 7], ['checks', 7]]], [at(['pr view 7', { stderr: 'HTTP 401: Bad credentials' }]), [['number', 7], ['url', LINK]]], [at(['pr view 7', { stderr: 'HTTP 502: Bad Gateway' }]), [['number', 7], ['checks', 7]]],
      [at(view()), [['url', 'https://GitHub.com/Other/Repo/pull/7/files'], ['url', LINK, BYPASS], ['url', 'https://gitlab.com/a/b/pull/7']]],
      [at(['pr list', json([pull(), pull({ number: 8, updatedAt: '2026-07-01T00:00:00Z' })])]), [['branch', 'work'], ['branch', 'work', 'main', BYPASS]]],
      [at(['pr list', json([pull({ state: 'MERGED', updatedAt: '2026-08-01T00:00:00Z' }), pull({ number: 8 }), pull({ number: 9, baseRefName: 'release' })])]), [['branch', 'work', 'release'], ['branch', 'work', 'gone'], ['branch', 'other']]],
      [at(['pr list', json([pull({ isCrossRepository: true })])]), [['branch', 'work']]], [at(['pr list', '[]']), [['branch', 'work']]],
      [at(['pr list', json([pull({ mergeStateStatus: 'BEHIND', reviewDecision: 'REVIEW_REQUIRED', statusCheckRollup: [GREEN] })])], ['viewerCanMergeAsAdmin', classicRule(true, ['CI'])], REQUIRED), [['branch', 'work', null, BYPASS]]],
    ] as Array<[Outside, Step[]]>,
  },
  'github-commit': {
    call: drive,
    files: FILES,
    platform: 'linux',
    inputs: [
      [onHost(commits(commitPull(1)), ['rev-list', '1\n']), [['commit', SHA], ['commit', SHA, 'other']]], [onHost(commits(commitPull(1)), ['rev-list', '0']), [['commit', SHA]]], [onHost(commits(commitPull(1)), ['rev-list', GONE]), [['commit', SHA]]],
      [onHost(commits(commitPull(1), commitPull(2)), ['rev-list', '3']), [['commit', SHA], ['commit', SHA, 'work-1'], ['commit', SHA, 'other']]],
      [onHost(commits(commitPull(1, base('kept')), commitPull(2)), ['origin/kept', '2'], ['origin/main', '0']), [['commit', SHA]]],
      [onHost(commits(commitPull(1, { merged_at: '2026-06-02T00:00:00Z', state: 'closed' })), ['rev-list', '0']), [['commit', SHA]]], [onHost(commits(commitPull(1, { state: 'closed' })), ['rev-list', '0']), [['commit', SHA]]],
      [onHost(commits(commitPull(1, { merge_commit_sha: SHA }), commitPull(2)), ['rev-list', '1']), [['commit', SHA]]], [onHost(commits(commitPull(1, base(''))), ['rev-list', '0']), [['commit', SHA]]],
      [onHost(commits(), ['rev-list', '1']), [['commit', SHA]]], [onHost(['/pulls', { stderr: 'HTTP 503' }]), [['commit', SHA]]],
    ] as Array<[Outside, Step[]]>,
  },
  'github-checks': {
    call: drive,
    files: FILES,
    platform: 'linux',
    inputs: [
      [at(['pr view 7', json({ url: LINK, statusCheckRollup: CHECKS })]), [['checks', 7]]], [onHost(['pr view 7', json({ url: LINK })]), [['checks', 7]]],
      [at(['run view', LOG]), [['log', JOB, 1_000], ['log', JOB, 40], ['log', 'https://ci.example.com/1', 1_000]]], [onHost(['run view', LOG]), [['log', JOB, 1_000]]],
      [at(['run view', GONE]), [['log', JOB, 1_000]]], [at(['run view', { stderr: 'HTTP 500' }]), [['log', JOB, 1_000]]], [at(['run view', '']), [['log', JOB, 1_000]]],
    ] as Array<[Outside, Step[]]>,
  },
  'github-create-pull-request': {
    call: drive,
    files: FILES,
    platform: 'linux',
    inputs: [
      [at(['pr create', `Creating\n${LINK}\n`]), [['create', INPUT], ['create', { ...INPUT, draft: true, body: '' }]]], [{ ...at(['pr create', LINK]), remotes: ['ssh://git@github.example.com:22/a/b.git'] }, [['create', INPUT]]],
      ...[null, [], ['https://gitlab.com/a/b', 'https://github.com/a/b']].map((remotes) => [{ ...at(['pr create', LINK]), remotes }, [['create', INPUT]]]),
      ...['', 'done', { stderr: 'a pull request for branch "work" already exists' }, { stderr: 'HTTP 401: Bad credentials' }, { stderr: 'HTTP 502' }].map((answer) => [at(['pr create', answer]), [['create', INPUT]]]),
    ] as Array<[Outside, Step[]]>,
  },
  'actions-job-id': { call: actionsJobId, inputs: [JOB, `${JOB}/`, `${JOB}?pr=1`, `${JOB}#step:2`, `${JOB}x`, 'https://github.com/owner/repo/actions/runs/11', ''].map((url) => [url]) },
  'strip-actions-log-prefix': {
    call: stripActionsLogPrefix,
    inputs: ['a\tb\t2026-06-01T00:00:00.0000000Z text', 'a\tb\tc\td', 'a\tb', '2026-06-01T00:00:00Z only', '', '\t\t'].map((line) => [line]),
  },
  'github-text': {
    call: (text: string) => ({
      remote: gitHubPRConnector.matchesRemote([text]), command: gitHubPRConnector.matchesCommand(text), extract: gitHubPRConnector.extract(text),
      commit: gitHubPRConnector.commitWebUrl!([text], 'abc'), pullRequest: gitHubPRConnector.pullRequestRepository!(text), repository: gitHubPRConnector.remoteRepository!(text),
      head: gitHubPRConnector.headRepositoryUrl!(text, 'fork/web'),
    }),
    inputs: [
      '', LINK, `${LINK}\n`, `Creating\n${LINK}\nhttps://github.com/owner/repo/pull/8 and`, 'https://github.com/owner/repo/pull/new/work', 'owner/repo#7', `${ESC}[32m${LINK}${ESC}[0m`, `title:\tx\nurl:\t${LINK}`, `{"url":"${LINK}"}`,
      `${ESC}]8;;${LINK}\u0007${LINK}${ESC}]8;;\u0007`, `${ESC}]8;;x${ESC}\\${LINK}${ESC}]8;;${ESC}\\`, `https://github.com/ow${ESC}[1mner/repo/pull/7`, `${LINK}${'x'.repeat(4_096)}`, `${LINK}${' '.repeat(4_096 - LINK.length)}`, 'https://github.com/my-org.x/re.po/pull/99',
      'gh pr create --fill', 'gh  pr view', 'gh pr merge 7', 'gh pr list', ' gh pr create', 'git push', 'git@github.com:owner/repo.git', 'https://github.example.com/a/b.git', 'https://gitlab.com/github/b', 'https://user@my-github:80/a/b',
      'ssh://git@github.com/owner/repo.git', 'github.com:a/b', 'https://gitlab.com/a/b.git',
    ].map((text) => [text]),
  },
};
