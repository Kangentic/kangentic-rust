// Which platform answers for a repository or an address, with the four real ones.
import {
  commitAnchorSelfVerifies, commitWebLinks, createPullRequest, createPullRequestAvailability, detectPR, fetchPRCheckLog, isConnectorPullRequestUrl, isForeignPullRequest,
  listPRChecks, matchesPRCommand, pullRequestBelongsToRepo, pullRequestHeadLocation, pullRequestIsForeignTo, pullRequestSignInsMissing, resolvePRByUrl,
} from '../../../../src/main/pr/pr-registry';
import { promotedPullRequestFields } from '../../../../src/main/pr/promoted-pull-request';
import type { PRCheck, PRCreateInput } from '../../../../src/main/pr/shared/pr-connector';
import { FILES, play, type Outside, type Step } from './outside';
import { resetBitbucket } from './record-bitbucket';
import { resetGitLab } from './record-gitlab';

const here = '/repo';
const step = async ([method, ...given]: Step): Promise<unknown> => {
  const text = given[0] as string;
  switch (method) {
    case 'text': return { command: matchesPRCommand(text), detected: detectPR(text), isPullRequest: isConnectorPullRequestUrl(text), promoted: promotedPullRequestFields(text) };
    case 'foreign': return [isForeignPullRequest(text, null), isForeignPullRequest(text, []), await pullRequestIsForeignTo(text, here)];
    case 'by url': return resolvePRByUrl(text, here);
    case 'verifies': return commitAnchorSelfVerifies(here);
    case 'commit page': return ((links) => links && [links.providerName, links.url('abc')])(await commitWebLinks(here));
    case 'head': return pullRequestHeadLocation(here, text);
    case 'belongs': return pullRequestBelongsToRepo(here, text);
    case 'checks': return listPRChecks(here, given[0] as number, given[1] as string | null);
    case 'log': return fetchPRCheckLog(here, 7, given[0] as PRCheck, 100, given[1] as string | null);
    case 'availability': return createPullRequestAvailability(here);
    case 'create': return createPullRequest(here, { head: 'work', base: 'main', title: 'T', body: 'B', draft: false } as PRCreateInput);
    // In no set order.
    case 'sign-ins': return Object.entries(await pullRequestSignInsMissing(given as string[])).sort();
    default: throw new Error(method);
  }
};
const run = async (outside: Outside, steps: Step[]) => {
  await resetGitLab();
  await resetBitbucket();
  return play(outside, steps, step);
};

const GITHUB = 'https://github.com/team/app.git';
const GITLAB = 'https://gitlab.com/team/sub/app.git';
const BITBUCKET = 'https://bitbucket.org/team/app.git';
const AZURE = 'https://dev.azure.com/org/project/_git/app';
const PULLS = [
  'https://github.com/team/app/pull/7', 'https://gitlab.com/team/sub/app/-/merge_requests/7', 'https://bitbucket.org/team/app/pull-requests/7', 'https://dev.azure.com/org/project/_git/app/pullrequest/7',
];
const COMMANDS = ['gh pr create', 'az repos pr create', 'glab mr create', 'ls', 'curl https://bitbucket.org/api', ''];
const remotes = (...urls: string[]): Outside => ({ remotes: urls, answers: [] });
const about = (url: string): Step[] => [
  ...PULLS.flatMap((pull): Step[] => [['foreign', pull], ['belongs', pull]]),
  ['verifies'], ['commit page'], ['head', 'fork/app'], ['head', 'team/app'], ['head', '(unnamed fork)'], ['belongs', url.replace(/\.git$/, '')],
];
const check = (hasLog: boolean) => ({ id: '1', name: 'build', group: null, url: '', status: 'failed', hasLog });

export default {
  'registry-text': {
    call: run, files: FILES, platform: 'linux' as const,
    inputs: [[remotes(), [...PULLS, ...COMMANDS, `${PULLS[1]} then ${PULLS[0]}`, '  https://github.com/team/app/pull/8/files ', 'https://github.com/team/app/issues/7', 'https://else.test/team/app/pull/7'].map((text): Step => ['text', text])]],
  },
  'registry-repository': {
    call: run, files: FILES, platform: 'linux' as const,
    inputs: [
      ...[GITHUB, GITLAB, BITBUCKET, AZURE, 'git@github.com:Team/App.git', 'https://else.test/team/app.git'].map((url): [Outside, Step[]] => [remotes(url), about(url)]),
      [remotes('https://else.test/team/app.git', GITHUB), about(GITHUB)],
      [remotes(GITHUB, 'https://github.com/fork/app.git', GITLAB), about(GITHUB)],
      [remotes(), about(GITHUB)],
      [{ remotes: null, answers: [] }, about(GITHUB)],
      [remotes(GITHUB), [['belongs', 'http://WWW.GitHub.com/Team/App/pull/7'], ['belongs', 'https://github.com/team/application/pull/7'], ['belongs', 'https://github.com/team%2Fapp/pull/7'], ['belongs', 'https://github.com/team/app/%zz'], ['belongs', '']]],
      [remotes(AZURE), [['belongs', 'https://dev.azure.com/org/project/_git/app/pullrequest/7'], ['belongs', 'https://dev.azure.com/org/my%20project/_git/app/pullrequest/7']]],
    ],
  },
  'registry-lookups': {
    call: run, files: FILES, platform: 'linux' as const,
    inputs: [
      [remotes(GITHUB), [['by url', 'https://else.test/1'], ['checks', 7, null], ['checks', 7, PULLS[0]], ['checks', 7, PULLS[1]], ['checks', 7, 'https://github.com/else/where/pull/7'], ['log', check(false), null], ['log', check(true), 'https://github.com/else/where/pull/7']]],
      [remotes('https://else.test/a/b.git', GITHUB), [['checks', 7, null], ['log', check(true), null], ['availability'], ['create']]],
      [remotes(), [['checks', 7, null], ['availability'], ['create']]],
      [{ remotes: null, answers: [] }, [['checks', 7, null], ['availability'], ['create']]],
      ...[GITHUB, AZURE, GITLAB, BITBUCKET].map((url): [Outside, Step[]] => [remotes(url), [['availability'], ['create']]]),
      [{ remotes: [GITHUB], missing: true, answers: [] }, [['availability'], ['create'], ['by url', PULLS[0]]]],
      [remotes(GITHUB), [['sign-ins', ...PULLS, PULLS[1], 'https://else.test/1'], ['sign-ins']]],
    ],
  },
};
