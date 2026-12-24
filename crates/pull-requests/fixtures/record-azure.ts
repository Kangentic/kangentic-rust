// The Azure DevOps connector over the real az client, with a scripted az.
import { azureDevOpsPRConnector } from '../../../src/main/pr/adapters/azure-devops/azure-devops-connector';
import type { PRCreateInput } from '../../../src/main/pr/shared/pr-connector';
import { driver, FILES, type Answer, type Outside, type Step } from './outside';

const drive = driver(azureDevOpsPRConnector);
const json = JSON.stringify;
const PROJECT = '00000000-0000-4000-8000-000000000001';
const REMOTE = 'git@ssh.dev.azure.com:v3/my-org/My%20Project/my-repo';
const GONE: Answer = { stderr: 'TF401180: The requested pull request was not found.' };
const at = (...answers: Outside['answers']): Outside => ({ remotes: [REMOTE], answers });

const row = (more: object = {}) => ({
  id: 7, status: 'active', draft: false, src: 'refs/heads/feature/x', tgt: 'refs/heads/develop', created: '2026-10-22T16:00:00Z', closed: null, fork: null,
  merge: 'succeeded', projectId: PROJECT, head: 'a'.repeat(40), forkName: null, forkProject: null, ...more,
});
const show = (more: object = {}): [string, ...Answer[]] => ['repos pr show', json(row(more))];

const BUILD = '0609b952-1397-4640-95ec-e00a01b2c241';
const STATUS = 'cbdc66da-9728-4af8-aada-9a5a32e4a226';
const REVIEWERS = 'fa4e907d-c16b-4a4c-9dfa-4906e5d171dd';
const REQUIRED_REVIEWERS = 'fd2167ab-b0be-447a-8ec8-39368250530e';
const OTHER = '11111111-0000-4000-8000-000000000000';
const policy = (typeId: string, status: string, more: object = {}) => ({ status, typeId, isBlocking: true, isEnabled: true, isDeleted: false, ...more });
const evaluations = (...policies: unknown[]): [string, ...Answer[]] => ['policy/evaluations', json(policies)];
const POLICY_STATUSES = ['approved', 'rejected', 'broken', 'queued', 'running', 'notApplicable', 'somethingNew'];
const judged = (...policies: unknown[]): [Outside, Step[]] => [at(show(), evaluations(...policies)), [['readiness', 7]]];

const NAMED = [
  policy(BUILD, 'approved', { evaluationId: 'e1', displayName: 'Shown', buildDefinitionName: 'CI', typeName: 'Build', buildId: 711 }), policy(BUILD, 'rejected', { evaluationId: 'e2', buildDefinitionName: 'CI', buildId: 712 }),
  policy(STATUS, 'broken', { statusGenre: 'ci', statusName: 'lint' }), policy(STATUS, 'notApplicable', { statusGenre: '', statusName: 'lint' }), policy(STATUS, 'queued', { statusGenre: 'ci', statusName: '', typeName: 'Status' }),
  policy(STATUS, 'running', { displayName: '' }), policy(BUILD, 'somethingNew', { isBlocking: false }), policy(BUILD, 'approved', { isEnabled: false }), policy(BUILD, 'approved', { isDeleted: true }), policy(REVIEWERS, 'approved'),
];
const RESULTS = 'https://dev.azure.com/my-org/My%20Project/_build/results?buildId=711';
const LOG = ['2026-10-22T16:00:00.0000000Z start', '2026-10-22T16:00:01.0000000Z ##[error]it broke', '2026-10-22T16:00:02.0000000Z cleaning'].join('\n');
const STEPS = json([{ name: 'Restore', logId: 8 }, { name: 'Build', logId: 9 }]);
const INPUT: PRCreateInput = { head: 'feature/x', base: 'develop', title: 'A "title"\t', body: 'Why\n\u00e9 \u{1F600} \u0001\u007f\u2028\n', draft: false };

const ESC = '\u001b';
const LINK = 'https://dev.azure.com/my-org/My%20Project/_git/my-repo/pullrequest/7';
const SHA = 'c'.repeat(40);

export default {
  'azure-readiness': {
    call: drive,
    files: FILES,
    platform: 'linux',
    inputs: [
      ...['succeeded', 'conflicts', 'rejectedByPolicy', 'failure', 'queued', 'notSet', 'somethingNew', null, undefined].map((merge) => [at(show({ merge }), evaluations()), [['readiness', 7]]]),
      ...[{ draft: true }, { status: 'completed' }, { projectId: null }, { projectId: '' }, { projectId: undefined }, { projectId: 'no-guid' }].map((more) => [at(show(more), evaluations()), [['readiness', 7]]]),
      [at(show(), ['policy/evaluations', GONE]), [['readiness', 7]]], [at(show(), ['policy/evaluations', 'null']), [['readiness', 7]]],
      ...[BUILD, STATUS, REVIEWERS, REQUIRED_REVIEWERS, OTHER].flatMap((typeId) => POLICY_STATUSES.map((status) => judged(policy(typeId, status)))),
      judged(policy(REVIEWERS, 'rejected'), policy(BUILD, 'rejected')), judged(policy(REVIEWERS, 'rejected'), policy(BUILD, 'running')), judged(policy(BUILD, 'queued'), policy(STATUS, 'running'), policy(REVIEWERS, 'queued')),
      judged(policy(REVIEWERS, 'running'), policy(BUILD, 'queued')), judged(policy(BUILD, 'approved'), policy(REVIEWERS, 'notApplicable')),
      ...[{ isBlocking: false }, { isEnabled: false }, { isDeleted: true }].map((more) => judged(policy(BUILD, 'rejected', more))),
    ] as Array<[Outside, Step[]]>,
  },
  'azure-pull-request': {
    call: drive,
    files: FILES,
    platform: 'linux',
    inputs: [
      [at(show(), evaluations()), [['number', 7], ['number', 7, { lookupCaller: 'refresh_poll', bypassCountsAsReady: true }]]],
      ...[
        { status: 'completed', closed: '2026-11-01T00:00:00Z' }, { status: 'abandoned', draft: true }, { draft: true }, { status: 'somethingNew' }, { head: null }, { head: '' }, { head: undefined }, { src: 'refs/heads/' }, { src: 'refs/tags/v1' },
        { fork: {}, forkName: 'web', forkProject: 'Their Project' }, { fork: {}, forkName: 'web' }, { fork: undefined }, { merge: undefined },
      ].map((more) => [at(show(more), evaluations()), [['number', 7]]]),
      ...[GONE, 'null', '', { stderr: 'Please run az login' }, { stderr: 'TF401019: no such repository' }, { stderr: 'HTTP 503 Service Unavailable' }].map((answer) => [at(['repos pr show', answer]), [['number', 7], ['url', LINK]]]),
      ...[null, [], ['https://github.com/a/b']].map((remotes) => [{ remotes, answers: [] }, [['number', 7], ['branch', 'work'], ['commit', SHA], ['checks', 7], ['log', RESULTS, 100], ['create', INPUT]]]),
      [{ remotes: ['https://github.com/a/b', REMOTE], answers: [show(), evaluations()] }, [['number', 7], ['create', INPUT]]], [{ ...at(), missing: true }, [['number', 7], ['branch', 'work'], ['create', INPUT]]],
      [at(show(), evaluations()), [['url', 'https://other-org.visualstudio.com/Web/_git/site/pullrequest/7?_a=files'], ['url', 'https://github.com/a/b/pull/7']]],
      [at(['repos pr list', json([row(), row({ id: 8, status: 'completed', closed: '2027-01-01T00:00:00Z' }), row({ id: 9, tgt: 'refs/heads/release', created: '2026-01-01T00:00:00Z' })])], evaluations(policy(BUILD, 'queued'))), [['branch', 'feature/x'], ['branch', 'feature/x', 'release'], ['branch', 'other']]],
      [at(['repos pr list', json([row({ fork: {} })])], evaluations()), [['branch', 'feature/x'], ['branch', '-x']]], [at(['repos pr list', '[]']), [['branch', 'feature/x']]], [at(['repos pr list', { stderr: 'HTTP 503' }]), [['branch', 'feature/x']]],
      [at(['pullrequestquery', json([{ id: 7, status: 'completed', draft: false, src: 'refs/heads/feature/x', tgt: 'refs/heads/develop', created: '2026-10-22T16:00:00Z', closed: '2026-10-23T16:00:00Z' }])]), [['commit', SHA], ['commit', SHA, 'other'], ['commit', 'no-sha']]],
      [at(['pullrequestquery', json([row({ fork: undefined }), row({ id: 8, src: 'refs/heads/other', fork: undefined })])]), [['commit', SHA, 'other'], ['commit', SHA, 'third'], ['commit', SHA]]], [at(['pullrequestquery', '[]']), [['commit', SHA]]],
    ] as Array<[Outside, Step[]]>,
  },
  // Each pull request has a number of its own, because the original remembers the project of one for good.
  'azure-checks': {
    call: drive,
    files: FILES,
    platform: 'linux',
    inputs: [
      [at(show(), evaluations(...NAMED)), [['checks', 101], ['checks', 101]]], [at(show(), evaluations()), [['checks', 102]]], [at(show(), ['policy/evaluations', GONE, '[]']), [['checks', 103], ['checks', 103]]],
      [at(['repos pr show', GONE, json(row())], evaluations()), [['checks', 104], ['checks', 104]]], [at(show({ projectId: null })), [['checks', 105], ['log', RESULTS, 100, 105]]], [at(['repos pr show', { stderr: 'HTTP 503' }]), [['checks', 106], ['log', RESULTS, 100, 106]]],
      [at(show(), ['/timeline', STEPS], ['/logs/9', LOG]), [['log', RESULTS, 1_000, 111], ['log', `${RESULTS}&view=logs`, 40, 111], ['log', `${RESULTS}x`, 100, 111], ['log', LINK, 100, 111]]],
      ...['[]', 'null', 'no json', GONE].map((answer, index) => [at(show(), ['/timeline', answer]), [['log', RESULTS, 100, 120 + index]]]),
      [at(show(), ['/timeline', STEPS], ['/logs/9', GONE, '']), [['log', RESULTS, 100, 130], ['log', RESULTS, 100, 130]]],
    ] as Array<[Outside, Step[]]>,
  },
  'azure-create-pull-request': {
    call: drive,
    files: FILES,
    platform: 'linux',
    inputs: [
      [at(['/pullrequests', '42\n']), [['create', INPUT], ['create', { ...INPUT, draft: true, body: '' }]]],
      ...['', 'null', '0', '4.5', { stderr: 'TF401179: An active pull request already exists.' }, { stderr: 'Please run az login' }, { stderr: 'HTTP 503' }].map((answer) => [at(['/pullrequests', answer]), [['create', INPUT]]]),
    ] as Array<[Outside, Step[]]>,
  },
  'azure-text': {
    call: (text: string) => ({
      remote: azureDevOpsPRConnector.matchesRemote([text]), command: azureDevOpsPRConnector.matchesCommand(text), extract: azureDevOpsPRConnector.extract(text), commit: azureDevOpsPRConnector.commitWebUrl!([text], 'abc'),
      pullRequest: azureDevOpsPRConnector.pullRequestRepository!(text), repository: azureDevOpsPRConnector.remoteRepository!(text), head: ['Their Project/web', 'web', '/web', 'a/', 'a/b/c'].map((fork) => azureDevOpsPRConnector.headRepositoryUrl!(text, fork)),
    }),
    inputs: [
      '', LINK, `${LINK}\n${LINK.replace('7', '8')} and`, `${ESC}[32m${LINK}${ESC}[0m`, `${ESC}]8;;${LINK}\u0007${LINK}${ESC}]8;;\u0007`, `${ESC}]8;;x${ESC}\\${LINK}${ESC}]8;;${ESC}\\`, `${LINK}${'x'.repeat(4_096)}`, `${LINK}${' '.repeat(4_096 - LINK.length)}`,
      'https://my-org.visualstudio.com/Web/_git/site/pullrequest/12', 'https://my-org.visualstudio.com/DefaultCollection/Web/_git/site/pullrequest/12', 'https://dev.azure.com/my-org/Web/_git/site', 'https://github.com/a/b/pull/7',
      'az repos pr create --title x', 'az  repos pr show', 'az repos pr update', 'az repos pr list', ' az repos pr create', 'gh pr create', REMOTE, 'https://me@dev.azure.com/my-org/My%20Project/_git/my-repo', 'my-org@vs-ssh.visualstudio.com:v3/my-org/Web/site',
    ].map((text) => [text]),
  },
};
