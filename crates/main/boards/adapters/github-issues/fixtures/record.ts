// Records how the app talks to gh: src/main/boards/adapters/github-*.
import { GitHubImporter } from '../../../../../../src/main/boards/adapters/github-common/gh-client';
import { GitHubIssuesAdapter } from '../../../../../../src/main/boards/adapters/github-issues/adapter';
import { buildGitHubLabel, parseGitHubIssuesUrl } from '../../../../../../src/main/boards/adapters/github-issues/url-parser';
import { GitHubProjectsAdapter } from '../../../../../../src/main/boards/adapters/github-projects/adapter';
import { buildGitHubProjectsLabel, parseGitHubProjectsUrl } from '../../../../../../src/main/boards/adapters/github-projects/url-parser';
import { setOffMainExecutor } from '../../../../../../src/main/utility-process/off-main-exec';
import type { GhPrListItem } from '../../../../../../src/main/boards/adapters/github-common/gh-client';

interface Failure { message: string; stderr?: string; code?: string; exitCode?: number; killed?: boolean }
type Answer = string | Failure;
type Parameters = Record<string, unknown>;

const ENVIRONMENT = { GH_FORCE_TTY: '1', CLICOLOR_FORCE: '1', GH_REPO: 'elsewhere/repo', KEPT: 'yes' };
const DEFAULT_MAX_BUFFER = 1024 * 1024;

const text = (value: unknown): string => (typeof value === 'string' ? value : '');

// The pull request with the names of its repository and owner alone, in the port's order.
function pullRequest(item: GhPrListItem | null): unknown {
  if (!item) return null;
  return {
    number: item.number, url: item.url, state: item.state, isDraft: item.isDraft,
    headRefName: item.headRefName, baseRefName: item.baseRefName, updatedAt: item.updatedAt,
    isCrossRepository: item.isCrossRepository, mergeCommitOid: item.mergeCommitOid, mergeable: item.mergeable,
    mergeStateStatus: item.mergeStateStatus, reviewDecision: item.reviewDecision, statusCheckRollup: item.statusCheckRollup,
    headRefOid: item.headRefOid, headRepository: item.headRepository?.name, headRepositoryOwner: item.headRepositoryOwner?.login,
    maintainerCanModify: item.maintainerCanModify,
  };
}

function ask(importer: GitHubImporter, method: string, given: Parameters): Promise<unknown> {
  const cwd = text(given.cwd);
  const named = given.named as { repository: string; hostname: string } | undefined;
  const number = given.number as number;
  const issues = new GitHubIssuesAdapter(importer);
  const projects = new GitHubProjectsAdapter(importer);
  const imported = (_source: string, _ids: string[]): Set<string> => new Set(given.imported as string[] | undefined ?? []);
  switch (method) {
    case 'byBranch': return importer.resolvePRByBranch(cwd, text(given.branch), named).then((items) => items.map(pullRequest));
    case 'byNumber': return importer.resolvePRByNumber(cwd, number, named).then(pullRequest);
    case 'byCommit': return importer.resolvePRByCommit(cwd, text(given.commit), named).then((items) => items.map(pullRequest));
    case 'checks': return importer.viewPullRequestChecks(cwd, number, named);
    case 'log': return importer.viewJobFailedLog(cwd, text(given.job), named);
    case 'create': return importer.createPullRequest(given.pull as never);
    case 'bypass': return importer.resolveMergeBypass(cwd, number, named);
    case 'permission': return importer.resolveHeadRepositoryPermission(cwd, number, named);
    case 'requiredChecks': return importer.resolveRequiredStatusChecks(cwd, text(given.branch), named);
    case 'branchRules': return importer.resolveBranchRules(cwd, text(given.branch), named);
    case 'ruleset': return importer.resolveRulesetBypass(cwd, number, named);
    case 'issue': return importer.viewIssue(text(given.repository), text(given.issue));
    case 'fetchIssues': return issues.fetch(given.input as never, imported as never);
    case 'fetchProject': return projects.fetch(given.input as never, imported as never);
    case 'checkIssues': return issues.checkCli();
    case 'checkProjects': return projects.checkCli();
    default: throw new Error(method);
  }
}

async function drive(method: string, given: Parameters, answers: Answer[] | null): Promise<unknown> {
  const requests: unknown[] = [];
  const importer = new GitHubImporter();
  Object.assign(importer, answers ? { ghPath: '/usr/bin/gh' } : { detect: async () => null });
  Object.assign(process.env, ENVIRONMENT);
  const left = [...answers ?? []];
  setOffMainExecutor(async (request) => {
    if (request.kind !== 'execFile') throw new Error(request.kind);
    const { cwd, env, timeout, maxBuffer } = request.options;
    const seen = Object.fromEntries(Object.entries(env ?? {}).filter(([name]) => name in ENVIRONMENT));
    requests.push({ args: request.args, cwd: cwd ?? null, timeout, maxBuffer: maxBuffer ?? DEFAULT_MAX_BUFFER, env: seen });
    const answer = left.length > 1 ? left.shift() : left[0];
    if (typeof answer === 'string') return { ok: true, stdout: answer, stderr: '' };
    return { ok: false, error: { killed: false, signal: null, stdout: '', stderr: '', ...answer } } as never;
  });
  try {
    return { requests, result: await ask(importer, method, given) };
  } catch (error) {
    const { name, message, output } = error as Error & { output?: string };
    // The engine's own texts are no part of the behavior.
    return { requests, error: { name, message: name === 'SyntaxError' || name === 'TypeError' ? '' : message, output } };
  } finally {
    setOffMainExecutor(null);
  }
}

const failure = (stderr: string, more: Partial<Failure> = {}): Failure => ({
  message: `Command failed: gh pr list --head oauth-login\n${stderr}`, stderr, exitCode: 1, ...more,
});
const json = (value: unknown): string => JSON.stringify(value);
const here = { cwd: '/repo' };
const named = { cwd: '/empty', named: { repository: 'git.example.com/acme/web', hostname: 'git.example.com' } };

const pull = {
  number: 31, url: 'https://github.com/acme/web/pull/31', state: 'OPEN', isDraft: false, headRefName: 'fix', baseRefName: 'main',
  updatedAt: '2026-12-01T00:00:00Z', isCrossRepository: true, mergeable: 'MERGEABLE', mergeStateStatus: 'BLOCKED', reviewDecision: '',
  statusCheckRollup: [
    { __typename: 'CheckRun', name: 'build', status: 'COMPLETED', conclusion: 'SUCCESS', detailsUrl: 'https://ci.example/1', workflowName: 'CI', startedAt: '2026-12-01T00:00:00Z' },
    { __typename: 'CheckRun', name: 'test', status: 'IN_PROGRESS', conclusion: null },
    { __typename: 'StatusContext', context: 'deploy', state: 'PENDING', targetUrl: 'https://ci.example/2', startedAt: '2026-12-01T00:00:00Z' },
    { __typename: 'StatusContext', context: 'lint', state: 'SUCCESS' },
  ],
  headRefOid: 'abc', headRepository: { id: 'R', name: 'web' }, headRepositoryOwner: { id: 'U', login: 'contributor' }, maintainerCanModify: false,
};
const failures: Failure[] = [
  failure('none of the git remotes configured for this repository point to a known GitHub host. To tell gh about a new GitHub host, please use `gh auth login`'),
  failure('no git remotes found'),
  failure('fatal: not a git repository (or any of the parent directories): .git'),
  failure('unknown flag: --json\n\nUsage:  gh pr list [flags]'),
  failure('HTTP 401: Bad credentials (https://api.github.com/graphql)\nTry authenticating with:  gh auth login'),
  failure('HTTP 403: API rate limit exceeded', { message: 'Command failed: gh pr view 1' }),
  failure('HTTP 429', { message: 'Command failed: gh pr view 1' }),
  failure('HTTP 502: Bad Gateway', { message: 'Command failed: gh pr view 1' }),
  failure('HTTP 422: Validation Failed', { message: 'Command failed: gh pr view 1' }),
  failure('HTTP 422: Validation Failed', { message: 'Command failed: gh pr list --head network' }),
  failure('Post "https://api.github.com/graphql": read tcp: i/o timeout', { message: 'Command failed: gh pr view 1' }),
  failure('request timed out', { message: 'Command failed: gh pr view 1' }),
  failure('no pull requests found for branch "x"', { message: 'Command failed: gh pr view 1' }),
  failure('', { message: 'Command failed: gh pr view 1', exitCode: undefined, killed: true }),
  { message: 'spawn gh ETIMEDOUT', code: 'ETIMEDOUT' },
  { message: 'spawn gh ENOENT', code: 'ENOENT' },
  { message: 'stdout maxBuffer length exceeded', code: 'ERR_CHILD_PROCESS_STDIO_MAXBUFFER' },
  failure('error: your authentication token is missing required scopes [read:project]\nTo request it, run:  gh auth refresh -s read:project'),
  failure('note first\r\n  Error: the reason\r\nerror: a later one'),
  failure('errors in one word\n  second'),
  failure("GraphQL: Could not resolve to a User with the login of 'no-such-owner'. (user)", { message: 'Command failed: gh project item-list 3' }),
  failure('HTTP 422: Validation Failed (https://api.github.com/repos/owner/oauth-lib/issues?q=login)', { message: 'Command failed: gh api' }),
  failure('error connecting to api.github.com\ncheck your internet connection'),
  failure('dial tcp: lookup api.github.com: no such host\nCould not resolve host'),
  failure('pull request create failed: GraphQL: No commits between main and fix (createPullRequest)'),
  failure('a pull request for branch "fix" already exists:\nhttps://github.com/acme/web/pull/503'),
  // Letters JavaScript does not take for a k or an s without the u flag.
  failure('networ\u212a', { message: 'x' }),
];
const each = (method: string, given: Parameters): Array<[string, Parameters, Answer[]]> => failures.map((one) => [method, given, [one]]);

const commit = {
  number: 5, html_url: 'https://github.com/acme/web/pull/5', state: 'closed', draft: true, merged_at: '2026-12-01T00:00:00Z', merge_commit_sha: 'def',
  maintainer_can_modify: true, head: { ref: 'fix', sha: 'abc', repo: { full_name: 'fork/web' } }, base: { ref: 'main', repo: { full_name: 'acme/web' } }, updated_at: '2026-12-02T00:00:00Z',
};
const commits = [
  commit, { ...commit, merged_at: null }, { ...commit, merged_at: null, state: 'open', draft: undefined, merge_commit_sha: null, maintainer_can_modify: undefined },
  { ...commit, head: { ref: 'fix', sha: '', repo: null } }, { ...commit, head: { ...commit.head, repo: { full_name: 'acme/web' } } },
  { ...commit, head: { ...commit.head, repo: { full_name: 'nameless' } } }, { ...commit, base: { ref: 'main', repo: null } },
  { number: 1, html_url: 'u', state: 'open' },
];

const graph = (pullRequest: unknown): string => json({ data: { repository: { pullRequest } } });
const rule = (type: string, more: object = {}): object => ({ type, ruleset_source: 'x', ruleset_id: 7, ...more });
const checks = (...contexts: unknown[]): object => rule('required_status_checks', { parameters: { required_status_checks: contexts.map((context) => ({ context })) } });

const issue = {
  number: 12, title: 'Crash on save', body: 'See ![shot](https://example.com/a.png)', html_url: 'https://github.com/acme/web/issues/12', state: 'open',
  labels: [{ name: 'bug' }, { name: 'caf\u00e9' }], assignee: { login: 'dana' }, milestone: null, reactions: {}, created_at: '2026-01-01T00:00:00Z', updated_at: '2026-01-02T00:00:00Z',
};
const issues = json([
  issue, { ...issue, number: 13, body: null, assignee: null, labels: [], state: 'closed' }, { ...issue, number: 14, pull_request: { url: 'x' } },
]);
const input = (more: object = {}): object => ({ source: 'github_issues', repository: 'acme/web', page: 1, perPage: 3, ...more });
const items = json({
  items: [
    { id: 'I1', title: 'One', status: 'In Progress', labels: ['a'], assignees: ['dana', 'sam'], repository: 'x', content: { body: 'b ![i](https://example.com/i.png)', number: 1, type: 'Issue', url: 'https://github.com/acme/web/issues/1', createdAt: '2026-01-01T00:00:00Z', updatedAt: '2026-01-02T00:00:00Z' } },
    { id: 'I2', title: 'Two', content: { type: 'DraftIssue', body: '' }, assignees: [] },
    { id: 'I3', title: 'Three', content: { type: 'PullRequest' } },
    { id: 'I4', title: 'Four' },
  ],
  totalCount: 4,
});
const project = (repository: string): object => ({ source: 'github_projects', repository, page: 1, perPage: 50 });

export default {
  'github-pull-requests': {
    call: drive,
    inputs: [
      ['byBranch', { ...here, branch: 'fix' }, [json([pull])]], ['byBranch', { ...named, branch: '-fix' }, [json([pull, { ...pull, number: 32, state: 'MERGED' }])]],
      ['byBranch', { cwd: '', branch: 'fix' }, ['[]']], ['byBranch', { ...here, branch: 'fix' }, ['{"message":"no"}']], ['byBranch', { ...here, branch: 'fix' }, ['null']],
      ['byBranch', { ...here, branch: 'fix' }, ['not json']], ['byBranch', { ...here, branch: 'fix' }, ['']], ['byBranch', { ...here, branch: 'fix' }, null],
      ...each('byBranch', { ...here, branch: 'oauth-login' }),
      ['byNumber', { ...here, number: 31 }, [json(pull)]], ['byNumber', { ...named, number: 31 }, [json({ ...pull, headRepository: null, headRepositoryOwner: null })]],
      ['byNumber', { ...here, number: 31 }, ['null']], ['byNumber', { ...here, number: 31 }, ['{"number":']], ['byNumber', { ...here, number: 31 }, null],
      ['byNumber', { ...here, number: 31 }, [failures[12]]], ['byNumber', { ...here, number: 31 }, [failures[4]]],
      ['byCommit', { ...here, commit: 'abc' }, [json(commits)]], ['byCommit', { ...named, commit: 'abc' }, ['[]']], ['byCommit', { ...here, commit: 'abc' }, ['{}']],
      ['byCommit', { ...here, commit: 'abc' }, ['[null]']], ['byCommit', { ...here, commit: 'abc' }, null], ['byCommit', { ...here, commit: 'abc' }, [failures[8]]],
      ['checks', { ...here, number: 784 }, [json({ statusCheckRollup: pull.statusCheckRollup, url: 'https://x.example/784' })].map((answer) => json({ url: 'https://x.example/784', statusCheckRollup: (JSON.parse(answer) as { statusCheckRollup: unknown }).statusCheckRollup }))],
      ['checks', { ...named, number: 784 }, ['{"url":"u"}']], ['checks', { ...here, number: 784 }, ['null']], ['checks', { ...here, number: 784 }, ['<html>']],
      ['checks', { ...here, number: 784 }, null], ['checks', { ...here, number: 784 }, [failures[12]]],
      ['log', { ...here, job: '12' }, ['build\tstep\tline\r\n caf\u00e9 ']], ['log', { ...named, job: '12' }, ['']], ['log', { ...here, job: '12' }, null],
      ['log', { ...here, job: '12' }, [failures[7]]], ['log', { ...here, job: '12' }, [failures[12]]],
    ] as Array<[string, Parameters, Answer[] | null]>,
  },
  'github-create': {
    call: drive,
    inputs: [
      ...[true, false].map((draft) => ['create', { pull: { repository: 'acme/web', head: 'me:fix', base: 'main', title: '-x "y"', bodyFile: 'C:\\t\\b.md', draft } }, ['\n https://github.com/acme/web/pull/9\n']]),
      ['create', { pull: { repository: 'a/b', head: 'h', base: 'b', title: 't', bodyFile: 'f', draft: false } }, null],
      ...each('create', { pull: { repository: 'a/b', head: 'h', base: 'b', title: 't', bodyFile: 'f', draft: false } }),
    ] as Array<[string, Parameters, Answer[] | null]>,
  },
  'github-merge-rules': {
    call: drive,
    inputs: [
      ...[
        graph({ viewerCanMergeAsAdmin: true, baseRef: { branchProtectionRule: { requiredStatusCheckContexts: ['build', 'test'] } } }),
        graph({ viewerCanMergeAsAdmin: false, baseRef: { branchProtectionRule: null } }), graph({ viewerCanMergeAsAdmin: false, baseRef: null }),
        graph({ viewerCanMergeAsAdmin: false, baseRef: {} }), graph({ viewerCanMergeAsAdmin: true, baseRef: { branchProtectionRule: { requiredStatusCheckContexts: ['a', 1] } } }),
        graph({ viewerCanMergeAsAdmin: 'yes' }), graph(null), '{"data":null}', 'null', 'x', failures[4], failures[16],
        '[]', '"x"', '5', '{"data":[]}', '{"data":{"repository":"x"}}', '{"data":{"repository":[]}}',
      ].map((answer) => ['bypass', { ...here, number: 31 }, [answer]]),
      ['bypass', { ...named, number: 31 }, [graph(null)]], ['bypass', { ...here, number: 0 }, ['{}']], ['bypass', { ...here, number: 31 }, null],
      ...[graph({ headRepository: { viewerPermission: 'READ' } }), graph({ headRepository: null }), graph(null), graph({ headRepository: { viewerPermission: 3 } }), 'null', '<html>', failures[4], '[]', '{"data":"x"}']
        .map((answer) => ['permission', { ...here, number: 31 }, [answer]]),
      ['permission', { ...here, number: 0 }, ['{}']], ['permission', { ...here, number: 31 }, null],
      ...[
        json({ data: { repository: { ref: { branchProtectionRule: { requiredStatusCheckContexts: ['build'] } } } } }), json({ data: { repository: { ref: null } } }),
        json({ data: { repository: { ref: { branchProtectionRule: null } } } }), json({ data: { repository: null } }), 'null', '', failures[4], '[]', '{"data":"x"}',
      ].map((answer) => ['requiredChecks', { ...here, branch: 'release/1' }, [answer]]),
      ['requiredChecks', { ...named, branch: 'main' }, ['{}']], ['requiredChecks', { ...here, branch: '' }, ['{}']], ['requiredChecks', { ...here, branch: '-x' }, ['{}']],
      ['requiredChecks', { ...here, branch: 'main' }, null],
      ...[
        [], [rule('pull_request'), rule('deletion', { ruleset_id: null }), checks('build', 'test', 'build'), rule('merge_queue', { ruleset_id: 9 }), rule('pull_request')],
        [rule('newer', { ruleset_id: 'x' })], [rule('newer', { ruleset_id: 1.5 })], [null], [checks(1)], [rule('required_status_checks')], [rule('creation'), rule('non_fast_forward'), rule('copilot_code_review')],
        Array.from({ length: 99 }, () => rule('update')), Array.from({ length: 100 }, () => rule('creation')), { message: 'no' }, null,
      ].map((answer) => ['branchRules', { ...here, branch: 'release/caf\u00e9 (1)' }, [json(answer)]]),
      ...['7.0', '1e3', '-0.0'].map((id) => ['branchRules', { ...here, branch: 'main' }, [`[{"type":"pull_request","ruleset_id":${id}}]`]]),
      ['branchRules', { ...named, branch: 'main' }, ['x']], ['branchRules', { ...here, branch: '' }, ['[]']], ['branchRules', { ...here, branch: '-x' }, ['[]']],
      ['branchRules', { ...here, branch: 'main' }, [failures[7]]], ['branchRules', { ...here, branch: 'main' }, null],
      ...['always', 'pull_requests_only', 'exempt', 'never', 'sometimes', 5].map((mode) => ['ruleset', { ...here, number: 7 }, [json({ current_user_can_bypass: mode })]]),
      ['ruleset', { ...here, number: 7 }, ['null']], ['ruleset', { ...here, number: 7 }, ['x']], ['ruleset', { ...named, number: 7 }, [failures[7]]],
      ['ruleset', { ...here, number: 0 }, ['{}']], ['ruleset', { ...here, number: -3 }, ['{}']], ['ruleset', { ...here, number: 7 }, null],
    ] as Array<[string, Parameters, Answer[] | null]>,
  },
  'github-issue': {
    call: drive,
    inputs: [
      ...['{"title":"Crash on save"}', '{"title":5}', '{}', 'null', 'x', '[]'].map((answer) => ['issue', { repository: 'acme/web', issue: '12' }, [answer]]),
      ...['12a', '', '1234567890', '123456789', '-1', '\u0661'].map((number) => ['issue', { repository: 'acme/web', issue: number }, ['{"title":"t"}']]),
      ['issue', { repository: '--hostname=evil/x', issue: '12' }, ['{}']], ['issue', { repository: 'acme/web', issue: '12' }, null],
      ...each('issue', { repository: 'acme/oauth-app', issue: '7' }),
    ] as Array<[string, Parameters, Answer[] | null]>,
  },
  'github-import': {
    call: drive,
    now: '2026-06-01T00:00:00.000Z',
    inputs: [
      ['fetchIssues', { input: input(), imported: ['13'] }, [issues]], ['fetchIssues', { input: input({ page: 2, perPage: 4, state: 'closed', since: '2026-03-01T00:00:00.000Z' }) }, [issues]],
      ['fetchIssues', { input: input({ state: 'all', since: 'not-a-timestamp', searchQuery: '' }) }, ['[]']], ['fetchIssues', { input: input({ since: '' }) }, ['[]']],
      ['fetchIssues', { input: input({ searchQuery: 'a b&c "d" caf\u00e9 *~', since: '2026-03-01T00:00:00.000Z' }) }, [issues]], ['fetchIssues', { input: input({ perPage: 2, searchQuery: ' x ', state: 'all' }) }, [issues]],
      ['fetchIssues', { input: input({ searchQuery: 'x', state: 'closed' }) }, ['[]']],
      ...['{}', 'null', '[null]', '', '[{"number":1}]'].map((answer) => ['fetchIssues', { input: input() }, [answer]]),
      ['fetchIssues', { input: input() }, null], ...each('fetchIssues', { input: input({ searchQuery: 'login' }) }),
      ['fetchProject', { input: project('acme/3'), imported: ['I2'] }, [items]], ['fetchProject', { input: project('acme/3x/4') }, ['{"items":[]}']],
      ...['acme', '/3', 'acme/x', ''].map((repository) => ['fetchProject', { input: project(repository) }, [items]]),
      ...['{}', 'null', '{"items":[null]}', 'x'].map((answer) => ['fetchProject', { input: project('acme/3') }, [answer]]),
      ['fetchProject', { input: project('acme/3') }, null], ['fetchProject', { input: project('acme/3') }, [failures[17]]], ['fetchProject', { input: project('acme/3') }, [failures[20]]],
      ['checkIssues', {}, null], ['checkIssues', {}, ['']], ['checkIssues', {}, [failures[4]]],
      ['checkProjects', {}, null], ['checkProjects', {}, ['']], ['checkProjects', {}, [failures[4]]],
      ...['missing required scopes', 'no permission', 'HTTP 401', 'HTTP 500'].map((message) => ['checkProjects', {}, ['', { message }]]),
    ] as Array<[string, Parameters, Answer[] | null]>,
  },
  'github-issues-url': {
    call: (url: string) => buildGitHubLabel(parseGitHubIssuesUrl(url).repository),
    inputs: [
      'https://github.com/acme/web', 'http://github.com/acme/web/issues', 'https://github.com/acme/web/pulls?q=is%3Aopen', 'https://github.com/acme/web/wiki', 'https://github.com/acme/web/actions',
      'https://github.com/acme/web/', 'https://github.com/acme/web?tab=readme', 'https://github.com/acme/web/issues/12', 'https://github.com/orgs/acme/projects/1', 'https://github.com/users/dana/projects/1',
      'https://github.com/orgs/acme', 'https://github.com/organic/acme', 'https://github.com/acme', 'https://gitlab.com/acme/web', 'see https://github.com/acme/web', 'https://github.com/acme/web x', 'https://github.com/acme/we b',
      'https://github.com/caf\u00e9/web', 'https://github.com/acme/web?a\nb', 'https://GitHub.com/acme/web', '',
    ].map((url) => [url]),
  },
  'github-projects-url': {
    call: (url: string) => buildGitHubProjectsLabel(parseGitHubProjectsUrl(url).repository),
    inputs: [
      'https://github.com/orgs/acme/projects/1', 'https://github.com/users/dana/projects/12/views/3', 'http://github.com/orgs/acme/projects/7abc', 'https://github.com/acme/web/projects/1',
      'https://github.com/orgs/acme/projects/', 'https://github.com/orgs/a b/projects/1', 'https://github.com/orgs/acme/projects/\u0661', '',
    ].map((url) => [url]),
  },
};
