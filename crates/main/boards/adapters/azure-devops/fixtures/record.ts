// Records how the app talks to az: src/main/boards/adapters/azure-devops/*.
import { AzureDevOpsAdapter } from '../../../../../../src/main/boards/adapters/azure-devops/adapter';
import { AzureDevOpsImporter, type AzurePolicyEvaluation, type AzurePrItem } from '../../../../../../src/main/boards/adapters/azure-devops/client';
import { buildAzureDevOpsLabel, isAzureDevOpsAuthedDownloadUrl, parseAzureDevOpsUrl } from '../../../../../../src/main/boards/adapters/azure-devops/url-parser';
import { setOffMainExecutor } from '../../../../../../src/main/utility-process/off-main-exec';
import { UserConfigurationError } from '../../../../../../src/shared/error-reporting/user-configuration-error';
import { inOrder } from '../../../shared/fixtures/fake-fetch';

interface Failure { message: string; stderr?: string; code?: string; exitCode?: number; killed?: boolean }
type Answer = string | Failure;
type Step = [method: string, ...given: unknown[]];
type Case = [Step[], Answer[] | null];

const NOW = '2026-11-17T12:00:00.000Z';

// The fields in the order the port writes them. They only go from one part of the app to another.
function pullRequest(item: AzurePrItem | null): unknown {
  if (!item) return null;
  const all = {
    number: item.number, state: item.state, isDraft: item.isDraft, headRefName: item.headRefName, baseRefName: item.baseRefName, updatedAt: item.updatedAt,
    isCrossRepository: item.isCrossRepository, mergeStatus: item.mergeStatus, projectId: item.projectId, headSha: item.headSha, forkRepository: item.forkRepository,
  };
  return Object.fromEntries(Object.entries(all).filter(([, value]) => value !== undefined));
}

async function outcomeOf(step: () => unknown): Promise<unknown> {
  try {
    return { answer: (await step()) ?? null };
  } catch (error) {
    const { name, message, output, azServerCode } = error as Error & { output?: string; azServerCode?: string };
    // The engine's own texts are no part of the behavior.
    const isEngineText = ['TypeError', 'SyntaxError', 'RangeError'].includes(name);
    // The port has one class for what the user can put right.
    const failure = { name: error instanceof UserConfigurationError ? 'RefusalError' : name, message: isEngineText ? '' : message };
    return { failure: { ...failure, ...(output === undefined ? {} : { output }), ...(azServerCode === undefined ? {} : { serverCode: azServerCode }) } };
  }
}

function run(azure: AzureDevOpsImporter, [method, ...given]: Step): unknown {
  const adapter = new AzureDevOpsAdapter(azure);
  const [first, second, third, fourth] = given as [string, string, string, string];
  switch (method) {
    case 'byBranch': return azure.resolvePRByBranch(first, second, third, fourth).then((items) => items.map(pullRequest));
    case 'byNumber': return azure.resolvePRByNumber(first, Number(second)).then(pullRequest);
    case 'byCommit': return azure.resolvePRByCommit(first, second, third, fourth).then((items) => items.map(pullRequest));
    case 'prTitle': return azure.viewPullRequestTitle(first, second);
    case 'workItemTitle': return azure.viewWorkItemTitle(first, second);
    case 'create': return azure.createPullRequest(first, second, third, fourth);
    case 'policies': return azure.resolvePolicyEvaluations(first, second, Number(third)) as Promise<AzurePolicyEvaluation[] | null>;
    case 'steps': return azure.resolveFailedBuildSteps(first, second, Number(third));
    case 'log': return azure.fetchBuildLog(first, second, Number(third), Number(fourth));
    case 'token': return azure.getAccessToken();
    case 'fetch': return adapter.fetch(given[0] as never, () => new Set(given[1] as string[])).then(inOrder);
    case 'ids': return adapter.listExternalIds({ source: 'azure_devops', repository: first });
    case 'hydrate': return adapter.hydrateForImport(first, given[1] as never);
    case 'check': return adapter.checkCli();
    case 'issue': return adapter.getIssue(given[0] as never);
    default: throw new Error(method);
  }
}

async function call(steps: Step[], answers: Answer[] | null): Promise<unknown> {
  const requests: unknown[] = [];
  const azure = new AzureDevOpsImporter();
  Object.assign(azure, answers ? { azDetected: true } : { performDetection: async () => false });
  const left = [...answers ?? []];
  setOffMainExecutor(async (request) => {
    if (request.kind !== 'execFile') throw new Error(request.kind);
    const { cwd, timeout, maxBuffer } = request.options;
    requests.push({ program: request.file, args: request.args, cwd: cwd ?? null, timeout, maxBuffer: maxBuffer ?? null });
    const answer = left.length > 1 ? left.shift() : left[0];
    if (typeof answer === 'string') return { ok: true, stdout: answer, stderr: '' };
    return { ok: false, error: { killed: false, signal: null, stdout: '', stderr: '', ...answer } } as never;
  });
  try {
    const outcomes: unknown[] = [];
    for (const step of steps) outcomes.push(await outcomeOf(() => run(azure, step)));
    return { requests, steps: outcomes };
  } finally {
    setOffMainExecutor(null);
  }
}

const json = (value: unknown): string => JSON.stringify(value);
const failure = (stderr: string, more: Partial<Failure> = {}): Failure => ({
  message: `Command failed: az boards query --wiql x CONTAINS 'network login'\n${stderr}`, stderr, exitCode: 1, ...more,
});
const quiet = (stderr: string, more: Partial<Failure> = {}): Failure => failure(stderr, { message: 'Command failed: az', ...more });

const GUID = '00000000-0000-4000-8000-000000000001';
const failures: Failure[] = [
  quiet("ERROR: Please run 'az login' to setup account."),
  quiet('ERROR: AADSTS700082: The refresh token has expired due to inactivity.'),
  quiet('ERROR: TF400813: The user is not authorized to access this resource.'),
  quiet('VS30063: You are not authorized to access https://dev.azure.com.'),
  quiet('HTTP 401'), quiet('no subscription found'),
  quiet("WARNING: You have 2 update(s) available.\r\nERROR: Please run 'az login' to setup account.\r\n"),
  quiet("'az' is not recognized as an internal or external command,\r\noperable program or batch file.\r\n"),
  quiet('sh: az: command not found'),
  quiet('The command requires the extension azure-devops. Do you want to install it now?'),
  quiet('The azure-devops thing\nneeds an extension'),
  quiet("ERROR: 'repos' is misspelled or not recognized by the system."),
  quiet('', { exitCode: undefined, killed: true }), quiet("Please run 'az login'", { killed: true }),
  { message: 'spawn az ETIMEDOUT', code: 'ETIMEDOUT' }, { message: 'spawn az ENOENT', code: 'ENOENT' },
  { message: 'stdout maxBuffer length exceeded', code: 'ERR_CHILD_PROCESS_STDIO_MAXBUFFER' },
  quiet('HTTP 403'), quiet('HTTP 429'), quiet('HTTP 503'), quiet('HTTP 404'), quiet('request timed out'), quiet('operation timeout'),
  quiet('requests.exceptions.ConnectionError: Max retries exceeded'), quiet('requestsxexceptionsxConnectionError'), quiet('getaddrinfo failed'),
  failure('ERROR: something else'), failure(''), quiet(''), quiet('one\ntwo'),
  quiet('ERROR: TF200016: The following project does not exist: Network Ops. Verify that the name is correct.'),
  quiet("ERROR: The project specified is not found in hierarchy. The error is caused by «'Network Ops'»."),
  quiet('ERROR: TF51005: The query references a field that does not exist. The error is caused by «[Acme.Code]».'),
  quiet('ERROR: VS402337: The number of work items returned exceeds the size limit. (https://dev.azure.com/network-login/_apis/wit/wiql)'),
  quiet("ERROR: You cannot supply a time with the date. The error is caused by «[System.Title] CONTAINS 'network az login TF51005'»."),
  quiet("ERROR: The WIQL text is not valid. The error is caused by «'The project specified is not found in hierarchy'».\nTemporary"),
  quiet('ERROR: TF400813: no. TF401019: The Git repository does not exist.'), quiet('XTF51005 TF1234 TF1234567 network'),
  quiet('ERROR: TF401232: Work item 7 does not exist, or you do not have permissions to read it.'),
  quiet('ERROR: TF401179: An active pull request for the source and target branch already exists.\r\n'),
  quiet('ERROR: TF401398: The pull request cannot be activated because the source branch no longer exists. network'),
  // Letters JavaScript does not take for a k or an s without the u flag.
  quiet('networ\u212a'), quiet('acce\u017f\u017f'),
];
const each = (step: Step): Case[] => failures.map((one) => [[step], [one]]);
const one = (step: Step, answer: Answer): Case => [[step], [answer]];

const pull = {
  id: 1343, status: 'completed', draft: false, src: 'refs/heads/fix/one', tgt: 'refs/heads/main', created: '2026-09-04T16:54:23Z', closed: '2026-09-04T17:09:11Z',
  fork: null, merge: 'succeeded', projectId: GUID, head: 'abc', forkName: null, forkProject: null,
};
const pulls = [
  pull, { ...pull, status: 'active', draft: true, closed: null, merge: null, projectId: null, head: null }, { ...pull, fork: { name: 'x' }, forkName: 'web', forkProject: 'Their Project' },
  { ...pull, fork: {}, forkName: 'web' }, { ...pull, fork: {}, forkName: '', forkProject: 'P' }, { id: 5, status: 'odd' }, { id: 5 }, { id: '5', status: 'active' }, { status: 'active' }, { ...pull, id: 6, status: '' },
  { ...pull, src: 'refs/tags/v1', tgt: null, draft: 'yes' }, 7,
];
const branch: Step = ['byBranch', 'my org', 'My Project', 'my-repo', 'fix/one'];
const byCommit = (commit: string): Step => ['byCommit', 'my-org', 'My & Project', 'my repo', commit];
const create: Step = ['create', 'my-org', 'My Project', 'my-repo', '/tmp/pull/body 1.json'];
const policy = {
  status: 'approved', typeId: 'fa4e907d', isBlocking: true, isEnabled: true, isDeleted: false, evaluationId: 'e1', typeName: 'Build', displayName: 'CI', statusGenre: 'ci', statusName: 'lint', buildId: 12, buildDefinitionName: 'main build',
};
const link = (more: object = {}): Step => ['issue', { tracker: 'azuredevops', issueId: '7', displayId: '7', repository: 'my-org/My Project', url: 'https://dev.azure.com/x', pullRequest: false, ...more }];

const input = (more: object = {}): object => ({ source: 'azure_devops', repository: 'my-org/My Project', page: 1, perPage: 50, ...more });
const fetch = (more: object = {}): Step => ['fetch', input(more), ['12']];
const item = (id: unknown, fields: object | undefined = {}): object => ({ id, url: 'https://dev.azure.com/x', fields });
const title = 'System.Title';
const workItems = [
  item(11, {
    [title]: 'Crash \u{1f680}', 'System.Description': '<p>It <b>fails</b></p><img src="https://dev.azure.com/my-org/_apis/wit/attachments/a?fileName=a.png">', 'System.State': 'New', 'System.Tags': ' ui; ;caf\u00e9 ;', 'System.AssignedTo': 'Dana', 'System.CreatedDate': '2026-01-01T00:00:00Z', 'System.ChangedDate': '2026-01-02T00:00:00Z', 'System.WorkItemType': 'User Story',
  }),
  item(12, { [title]: '', 'Microsoft.VSTS.TCM.ReproSteps': '<ol><li>one</li></ol>', 'Microsoft.VSTS.TCM.SystemInfo': 'Windows', 'System.State': 'Done', 'System.AssignedTo': { displayName: 'Sam', uniqueName: 's' }, 'System.WorkItemType': 'Bug' }),
  item(13, { 'System.Description': '', 'Microsoft.VSTS.Common.AcceptanceCriteria': 'only', 'System.State': 'closed', 'System.AssignedTo': '', 'System.Tags': '' }),
  item(14), { id: 15 }, item(16, { 'System.State': 'Resolved', 'System.AssignedTo': { displayName: null }, 'System.Description': 'a', 'Microsoft.VSTS.TCM.ReproSteps': 'b', 'Microsoft.VSTS.Common.AcceptanceCriteria': 'c', 'Microsoft.VSTS.TCM.SystemInfo': 'd' }),
];
const relations = json({
  value: [
    { id: 11, relations: [
      { rel: 'AttachedFile', url: 'https://dev.azure.com/a/1', attributes: { name: 'spec.pdf', resourceSize: 12 } }, { rel: 'AttachedFile', url: 'https://dev.azure.com/a/2?x=1', attributes: {} },
      { rel: 'System.LinkTypes.Hierarchy-Forward', url: 'https://dev.azure.com/a/3', attributes: { name: 'n' } }, { rel: 'AttachedFile', url: 'u', attributes: { name: '' } },
    ] },
    { id: 12, relations: [] }, { id: 13, relations: null }, { id: 14 },
  ],
});
const page = (first: number, count: number, more: object = {}): string => json(Array.from({ length: count }, (_, index) => ({ id: first + index, ...more })));
const none = json({ value: [] });
const comments = (list: unknown): string => json({ comments: list });
const comment = (text: string, more: object = {}): object => ({ id: 1, text, createdBy: { displayName: 'Dana' }, createdDate: '2026-02-03T04:05:06Z', ...more });
const picked = (externalId: string, body = ''): object => ({ externalId, externalUrl: 'u', title: 't', body, labels: [], assignee: null });

export default {
  'azure-pull-requests': {
    call,
    now: NOW,
    platform: 'linux',
    inputs: [
      one(branch, json(pulls)), ...['[]', 'null', '{"id":1,"status":"active"}', '[null]', 'not json', ''].map((answer) => one(branch, answer)),
      [[branch], null], [[['byBranch', 'o', 'p', 'r', ''], ['byBranch', 'o', 'p', 'r', '-x']], ['[]']], ...each(branch), one(['byBranch', 'o', 'p', 'r', 'x'], failure('HTTP 404')),
      ...pulls.map((row) => one(['byNumber', 'my org', '1343'], json(row))), ...['null', '0', '""', '', '[]'].map((answer) => one(['byNumber', 'o', '1'], answer)), [[['byNumber', 'o', '1']], null],
      one(['byNumber', 'o', '1'], failures[0]), one(['byNumber', 'o', '1'], failures[20]),
      one(byCommit('abcdef1'), json([{ id: 9, status: 'completed', draft: false, src: 'refs/heads/a', tgt: 'refs/heads/b', created: 'c', closed: 'd' }])), one(byCommit('A'.repeat(40)), '[]'),
      [[byCommit('abcdef'), byCommit('a'.repeat(41)), byCommit('abcdefg'), byCommit('abcdef1\n')], ['[]']], [[byCommit('abcdef1')], null], one(byCommit('abcdef1'), failures[17]), one(byCommit('abcdef1'), 'x'),
      one(create, ' 77\r\n'), ...['', '  ', '0', '-3', '1.5', 'null', 'x y', '0x1f', '1e3'].map((answer) => one(create, answer)), [[create], null], ...each(create),
    ] as Case[],
  },
  'azure-checks': {
    call,
    now: NOW,
    platform: 'linux',
    inputs: [
      one(['policies', 'my org', GUID, '31'], json([
        policy, { status: 'queued' }, { status: 'odd', typeId: 3, isBlocking: 'true', isEnabled: 1, isDeleted: true, evaluationId: '', typeName: null, buildId: 1.5 }, { typeId: 'x' }, { status: null }, { ...policy, buildId: '12', displayName: 5 },
      ])),
      ...['[]', 'null', '{}', '[null]', 'x', ''].map((answer) => one(['policies', 'o', GUID, '31'], answer)), one(['policies', 'o', GUID, '31'], failures[0]),
      [[['policies', 'o', 'My Project', '31'], ['policies', 'o', GUID, '0'], ['policies', 'o', GUID.toUpperCase(), '1'], ['policies', 'o', `${GUID}0`, '1']], ['[]']],
      one(['steps', 'my org', GUID, '8'], json([{ name: 'build', logId: 3 }, { name: 'x', logId: null }, { name: null, logId: 4 }, { logId: 5 }, { name: 'last', logId: 6 }])),
      ...['[]', 'null', '{}', '[null]', 'x', '[5]'].map((answer) => one(['steps', 'o', GUID, '8'], answer)), [[['steps', 'o', 'x', '8'], ['steps', 'o', GUID, '0'], ['steps', 'o', GUID, '-1']], ['[]']],
      ...each(['steps', 'o', GUID, '8']),
      one(['log', 'my org', GUID, '8', '3'], 'line one\r\n caf\u00e9 '), one(['log', 'o', GUID, '8', '3'], ''), one(['log', 'o', 'x', '8', '3'], ''), one(['log', 'o', GUID, '8', '3'], failures[19]), one(['log', 'o', GUID, '8', '3'], failures[20]),
      [[['steps', 'o', GUID, '8'], ['log', 'o', GUID, '8', '3'], ['policies', 'o', GUID, '8']], ['[]']],
    ] as Case[],
  },
  'azure-titles': {
    call,
    now: NOW,
    platform: 'linux',
    inputs: [
      ...['"Fix \u{1f680}"', '""', '5', 'null', 'x', ''].map((answer) => one(['prTitle', 'my org', '31'], answer)),
      ...['12a', '', '1234567890', '123456789', '-1', '\u0661', '1\n'].map((id): Case => [[['prTitle', 'o', id], ['workItemTitle', 'o', id]], ['"t"', json({ fields: { [title]: 'w' } })]]),
      ...[{ fields: { [title]: 'Crash' } }, { fields: { [title]: 5 } }, { fields: {} }, { fields: null }, {}, null, 5].map((answer) => one(['workItemTitle', 'my org', '7'], json(answer))), one(['workItemTitle', 'o', '7'], 'x'),
      [[['prTitle', 'o', '1'], ['workItemTitle', 'o', '1']], null],
      ...each(['prTitle', 'network', '31']), ...each(['workItemTitle', 'network', '7']),
      // Only what az said counts, not the command line, which holds "network login" here.
      one(['workItemTitle', 'o', '7'], failure('ERROR: TF401232: gone')), one(['prTitle', 'o', '7'], failure('gone')),
      one(link(), json({ fields: { [title]: 'Crash' } })), one(link({ pullRequest: true }), '"Fix"'), one(link(), failures[38]), one(link(), failures[0]), one(link(), failures[21]), one(link(), failures[20]), one(link({ pullRequest: true }), failures[20]),
      [[link({ repository: undefined }), link({ repository: '' }), link({ repository: '/x' }), link({ tracker: 'github' })], ['""']], [[link()], null], one(link({ repository: 'only' }), '{}'),
    ] as Case[],
  },
  'azure-import': {
    call,
    now: NOW,
    platform: 'linux',
    inputs: [
      [[fetch()], [json(workItems), relations]],
      [[fetch({ state: 'open', searchQuery: " it's ", since: '2026-03-01T00:30:00.000Z', repository: "my-org/Cust'om::Cust'om\\Sprint 1" })], [json([item(1)]), none]],
      [[fetch({ state: 'closed', searchQuery: '  ', since: 'not-a-date', repository: 'my-org/P::' }), fetch({ state: 'all', since: '  ', repository: 'my-org/P/x::A::B' })], [json([item(1)]), none, '', none]],
      // One answer is kept for a minute, by everything that was asked.
      [[fetch(), fetch(), fetch({ page: 2 }), fetch({ state: 'open' }), fetch()], [json([item(1)]), none, none, none, json([item(2)]), none, none]],
      [[fetch()], ['']], [[fetch()], ['null']], [[fetch()], [' \n']], [[fetch()], ['{}']], [[fetch()], ['x']], [[fetch()], ['[{"id":1}]']], [[fetch()], ['[null]']], [[fetch()], ['[{"id":1,"fields":{}},null]']],
      [[fetch()], [json([item('a1'), item(undefined), item(1.5)]), none]],
      ...['', '{}', 'null', '{"value":null}', '{"value":[null]}', '{"value":{}}'].map((answer): Case => [[fetch()], [json([item(1)]), answer]]), [[fetch()], [json([item(1)]), failures[2]]],
      [[fetch()], [page(1, 1000, { fields: {} }), page(1001, 2, { fields: {} }), none]],
      ...['', 'my-org', '/P', 'my-org/', '::x'].map((repository): Case => [[fetch({ repository }), ['ids', repository], ['hydrate', repository, [picked('1')]]], ['[]']]),
      [[fetch(), ['ids', 'o/p']], null], ...each(fetch({ searchQuery: 'network login' })),
      [[['ids', 'my-org/My Project::My Project\\Sprint 1']], [json([{ id: 201 }, { id: '202' }, {}, null, { id: 204 }, { id: 1.5 }])]],
      [[['ids', 'o/p']], [page(1, 1000), page(1001, 1000), page(2001, 5)]], [[['ids', 'o/p']], [page(1, 999)]], [[['ids', 'o/p']], [json(Array.from({ length: 1000 }, () => ({ id: 7 })))]],
      [[['ids', 'o/p']], [json(Array.from({ length: 1000 }, () => ({ url: 'x' })))]], [[['ids', 'o/p']], ['']], one(['ids', 'o/p'], failures[2]), one(['ids', 'o/p'], failures[32]),
      [[['ids', 'o/p']], Array.from({ length: 25 }, (_, index) => page(index * 1000 + 1, 1000))],
      [[['hydrate', 'my-org/My Project::x', ['1', '2', '3', '4', '5', '6', 'abc', '', ' 7 ', '1'].map((id) => picked(id, id === '2' ? 'body' : ''))]], [
        comments([comment('<p>One</p>'), comment('Two', { createdBy: null }), comment('', { createdDate: 'x' })]), comments([comment('<b>b</b>')]), comments([]), comments(null), failures[0], '{}', 'x', comments([comment('last')]), 'null',
      ]],
      [[['hydrate', 'o/p', [picked('abc')]], ['hydrate', 'o/p', []]], ['x']],
      ...[json({ accessToken: 'one', expiresOn: '2026-11-17 12:05:01.000000' }), json({ accessToken: 'one', expiresOn: '2026-11-17 12:05:00.000000' }), json({ accessToken: 'one', expiresOn: 'never' }), json({ accessToken: 'one' })]
        .map((answer): Case => [[['token'], ['token']], [answer, json({ accessToken: 'two', expiresOn: '2026-11-18 00:00:00.000000' })]]),
      [[['token']], ['null']], [[['token']], ['x']], [[['token']], [failures[0]]],
      [[['check']], null], [[['check']], ['']], [[['check']], [failures[0]]], [[['check']], ['', failures[11]]],
    ] as Case[],
  },
  'azure-windows': {
    call,
    now: NOW,
    platform: 'win32',
    inputs: [[[branch], ['[]']], [[['check']], ['']], [[fetch()], ['']]] as Case[],
  },
  'azure-token-new-york': {
    call,
    now: NOW,
    platform: 'linux',
    timeZone: 'America/New_York',
    inputs: [
      [[['token'], ['token']], [json({ accessToken: 'one', expiresOn: '2026-11-17 08:00:00.000000' }), json({ accessToken: 'two', expiresOn: 'x' })]],
      [[['token'], ['token']], [json({ accessToken: 'one', expiresOn: '2026-11-17 07:04:00.000000' }), json({ accessToken: 'two', expiresOn: 'x' })]],
      [[['hydrate', 'o/p', [picked('1')]]], [comments([comment('late', { createdDate: '2026-02-03T01:00:00Z' })])]],
    ] as Case[],
  },
  'azure-url': {
    call: (url: string) => { const { repository } = parseAzureDevOpsUrl(url); return [repository, buildAzureDevOpsLabel(repository)]; },
    inputs: [
      'https://dev.azure.com/MyOrg/MyProject', 'https://dev.azure.com/MyOrg/MyProject/_boards/board/t/MyTeam/Stories', 'https://dev.azure.com/MyOrg/MyProject/', 'https://dev.azure.com/My%20Org/My%20Project', 'http://dev.azure.com/a/b?x=1',
      'https://dev.azure.com/ContosoDev/ACME/_sprints/taskboard/ACME%20PORTAL/ACME/ACME-PORTAL/2026-06', 'https://dev.azure.com/o/p/_sprints/backlog/T/p/Sprint%201', 'https://dev.azure.com/o/p/_sprints/capacity/T/q//Sprint1/', 'https://dev.azure.com/o/p/_sprints/taskboard/T/p', 'https://dev.azure.com/o/p/_sprints/taskboard/T/pq/r',
      'https://dev.azure.com/o/p/_sprints/taskboard/T', 'https://dev.azure.com/o/p/_sprints/taskboard/T/', 'https://dev.azure.com/o/p/_sprints/taskboard/T//', 'https://dev.azure.com/o/p/_sprints/directory/T/p/S', 'https://dev.azure.com/o/p/_sprints/taskboard/T/p/S?a=b',
      'https://myorg.visualstudio.com/MyProject', 'https://myorg.visualstudio.com/MyProject/_boards', 'https://myorg.visualstudio.com/P/_sprints/backlog/T/P/S', 'https://a/b.visualstudio.com/P', 'https://a.b.visualstudio.com/P', 'see https://dev.azure.com/o/p now',
      'https://github.com/owner/repo', 'https://dev.azure.com/MyOrg', 'https://DEV.azure.com/o/p', 'https://dev.azure.com/o/p\u00a0q', 'https://dev.azure.com/o/p\u0085q', 'https://dev.azure.com/%zz/p', 'https://dev.azure.com/o/p/_sprints/backlog/T/%zz', 'https://dev.azure.com/o/p/_sprints/backlog/T/a\u2028b', '',
    ].map((url) => [url]),
  },
  'azure-label': { call: buildAzureDevOpsLabel, inputs: ['o/p', 'o/p::', 'p::a\\b', 'o/p::p', 'o/p::p\\', 'o/p::x::y', '::x', ''].map((repository) => [repository]) },
  'azure-download-url': {
    call: isAzureDevOpsAuthedDownloadUrl,
    inputs: [
      'https://dev.azure.com/o/a.png', 'https://dev.azure.com:8443/x.png', 'https://my-org.visualstudio.com/x.png', 'https://MY.VisualStudio.com/x', 'https://attacker.example/x.png?ref=dev.azure.com', 'https://attacker.example/dev.azure.com/y.png',
      'https://dev.azure.com.attacker.example/z.png', 'https://evilvisualstudio.com/x.png', 'https://.visualstudio.com/x.png', 'https://a.dev.azure.com/x', 'https://dev.azure.com@attacker.example/x', '/relative/x.png', 'not a url', 'file:///x', 'mailto:a@dev.azure.com', '',
    ].map((url) => [url]),
  },
};
