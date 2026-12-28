import type { BoardAdapter, IssueLookupResult } from '../../../../../../src/main/boards/shared';
import { canonicalIssueLinks, ISSUE_LINK_REFUSAL_MESSAGES, ISSUE_LINK_TITLE_MAX_LENGTH, issueLinkRemovals, lookUpIssue, resolveIssueLink } from '../../../../../../src/main/issue-links/resolve-issue-link';
import { ISSUE_TITLE_REFRESH_LIMIT } from '../../../../../../src/main/issue-links/issue-link-refresh';
import { azureWorkItemFromRemote, githubIssueFromRemote } from '../../../../../../src/shared/issue-links/issue-reference';
import type { ExternalSource } from '../../../../../../src/shared/types';

const servers = { gitlab: ['https://git.example.test', 'https://example.test/gitlab'] };
const none = { gitlab: [] };
const issue = 'https://github.com/octo/app/issues/12';
const pull = 'https://github.com/octo/app/pull/7';
const merge = 'https://git.example.test/group/project/-/merge_requests/4';

const stored: [unknown[], typeof servers][] = [
  [[], none],
  [[{ url: issue, title: 'Fix login' }, { url: `${issue}?x=1#note`, title: null, tracker: 'jira', issue_id: 'made-up' }, { url: pull }], none],
  [[null, 7, 'text', [], {}, { url: 7 }, { url: 'https://example.org/x', title: 'No tracker' }], none],
  [[{ url: issue, title: '' }, { url: issue, title: ' \n' }, { url: issue, title: 5 }, { url: issue, title: ' kept ' }, { url: issue, title: 'x'.repeat(501) }, { url: issue, title: `${'x'.repeat(498)}🚀🚀` }], none],
  [[{ url: merge, title: 'MR' }, { url: 'https://git.example.test/group/project/-/issues/3', title: 'Issue' }], servers],
  [[{ url: merge, title: 'MR' }], none],
];

type Remote = { kind: 'github'; host: string; owner: string; repo: string } | { kind: 'azuredevops'; org: string; project: string } | null;
const github: Remote = { kind: 'github', host: 'github.com', owner: 'octo', repo: 'app' };
const azure: Remote = { kind: 'azuredevops', org: 'org', project: 'My Project' };
const found: IssueLookupResult = { status: 'found', title: 'Fix login' };
const gone: IssueLookupResult = { status: 'not-found' };
const silent: IssueLookupResult = { status: 'unavailable' };

const resolve = async (text: string, projectPath: string | null, ownPullRequestUrl: string | null, remote: Remote, lookup: IssueLookupResult) => {
  const asked: unknown[] = [];
  const result = await resolveIssueLink(text, projectPath, {
    servers,
    readRemoteLink: async (_projectPath, issueNumber) => {
      asked.push(['remote', issueNumber]);
      if (remote === null) return null;
      return remote.kind === 'github' ? githubIssueFromRemote(remote, issueNumber) : azureWorkItemFromRemote(remote, issueNumber);
    },
    lookUp: async (link) => {
      asked.push(['issue', link]);
      return lookup;
    },
  }, { ownPullRequestUrl });
  return { result, asked };
};
const references: [string, string | null, string | null, Remote, IssueLookupResult][] = [
  ...['', '  ', 'words', 'https://example.org/x', issue, ` ${issue} `, pull, merge, '#12', '12', 'https://linear.app/acme/issue/ENG-12/fix-login'].map((text): [string, string | null, string | null, Remote, IssueLookupResult] => [text, '/mock/project', null, github, found]),
  [issue, '/mock/project', null, github, silent],
  [issue, '/mock/project', null, github, gone],
  [issue, '/mock/project', null, github, { status: 'found', title: '' }],
  [pull, '/mock/project', pull, github, found],
  [pull, '/mock/project', `${pull}/files`, github, found],
  [pull, '/mock/project', 'https://github.com/octo/app/pull/8', github, found],
  [merge, '/mock/project', merge, github, found],
  [issue, '/mock/project', issue, github, found],
  ['#12', '/mock/project', null, azure, found],
  ['#12', '/mock/project', null, null, found],
  ['#12', '/mock/project', null, github, gone],
];

const lookups: [string, string][] = [['github', 'answers'], ['azuredevops', 'answers'], ['jira', 'answers'], ['linear', 'answers'], ['gitlab', 'answers'], ['trello', 'answers'], ['bitbucket', 'answers'], ['github', 'cannot'], ['github', 'missing']];

export default {
  'issue-link-refusals': { call: () => ISSUE_LINK_REFUSAL_MESSAGES, inputs: [[]] },
  'issue-link-limits': { call: () => [ISSUE_LINK_TITLE_MAX_LENGTH, ISSUE_TITLE_REFRESH_LIMIT], inputs: [[]] },
  'canonical-issue-links': { call: canonicalIssueLinks, inputs: stored },
  'issue-link-removals': { call: issueLinkRemovals, inputs: [[null], ['x'], [{}], [[]], [['a', 1, null, '', 'b']]] },
  'resolve-issue-link': { call: resolve, inputs: references },
  'look-up-issue': {
    call: async (tracker: 'github', board: string) => {
      const asked: ExternalSource[] = [];
      const adapter = board === 'answers' ? { getIssue: async () => found } : {};
      const link = { tracker, issueId: '1', displayId: '#1', repository: null, url: 'u' };
      const lookup = await lookUpIssue(link, (source) => {
        asked.push(source);
        return board === 'missing' ? undefined : adapter as unknown as BoardAdapter;
      });
      return { asked, lookup };
    },
    inputs: lookups,
  },
};
