import * as github from '../../../../src/main/pr/adapters/github/github-remote';
import * as gitlab from '../../../../src/main/pr/adapters/gitlab/gitlab-remote';
import * as bitbucket from '../../../../src/main/pr/adapters/bitbucket/bitbucket-remote';
import * as azure from '../../../../src/main/pr/adapters/azure-devops/azure-remote';

const SHA = 'abc123';

function githubFacts(remote: github.GitHubRemote) {
  return { remote, key: github.githubRepositoryKey(remote), spec: github.githubRepositorySpec(remote), commit: github.buildGitHubCommitWebUrl(remote, SHA) };
}

function readGitHub(url: string) {
  const remote = github.parseGitHubRemote(url);
  const pull = github.parseGitHubPullRequestUrl(url);
  return { remote: remote && githubFacts(remote), pullRequest: pull && { of: githubFacts(pull.remote), number: pull.number } };
}

function readGitLab(url: string, hosts: string[], sites: string[]) {
  const facts = (remote: gitlab.GitLabRemote) => ({ remote, key: gitlab.gitLabRepositoryKey(remote, new Set(sites)), commit: gitlab.buildGitLabCommitWebUrl(remote, SHA) });
  const remote = gitlab.parseGitLabRemote(url, new Set(hosts));
  const merge = gitlab.parseGitLabMergeRequestUrl(url, new Set(hosts));
  return { remote: remote && facts(remote), mergeRequest: merge && { of: facts(merge.remote), iid: merge.iid } };
}

function bitbucketFacts(remote: bitbucket.BitbucketRemote) {
  return {
    remote,
    key: bitbucket.bitbucketRepositoryKey(remote),
    web: bitbucket.bitbucketRepositoryWebUrl(remote),
    commit: bitbucket.buildBitbucketCommitWebUrl(remote, SHA),
    route: bitbucket.bitbucketRepositoryRoute(remote),
  };
}

function readBitbucket(url: string, sites: Record<string, string>) {
  const connected = new Map(Object.entries(sites));
  const remote = bitbucket.parseBitbucketRemote(url, connected);
  const pull = bitbucket.parseBitbucketPullRequestUrl(url, connected);
  return { remote: remote && bitbucketFacts(remote), pullRequest: pull && { of: bitbucketFacts(pull.remote), number: pull.number } };
}

function azureFacts(remote: azure.AzureRemote) {
  return {
    remote,
    key: azure.azureRepositoryKey(remote),
    pull: azure.buildAzurePrWebUrl(remote, 42),
    commit: azure.buildAzureCommitWebUrl(remote, SHA),
    build: azure.buildAzureBuildResultsUrl(remote, 7),
  };
}

function readAzure(url: string) {
  const remote = azure.parseAzureRemote(url);
  const pull = azure.parseAzurePullRequestUrl(url);
  return { remote: remote && azureFacts(remote), pullRequest: pull && { of: azureFacts(pull.remote), id: pull.id } };
}

/** What every platform has to turn down, or take for its own. */
const EVERY_HOST = [
  '', '  ', 'not a url', 'C:\\Users\\dev\\repo', 'C:/repo', 'c:group/project', '/home/dev/repo', 'https://', 'https://host.example',
  'https://github.com/owner/repo.git', 'https://gitlab.com/group/project.git', 'git@bitbucket.org:owner/repo.git',
  'https://dev.azure.com/org/project/_git/repo', 'https://notgithub.example/a/b', 'https://code.example.com/team/app',
];

const GITHUB = [
  ...EVERY_HOST, 'https://github.com/owner/repo', ' https://github.com/owner/repo/ ', 'https://github.com/owner/repo//', 'https://user:token@github.com/owner/repo.git',
  'HTTPS://GitHub.com/Owner/Repo.GIT', 'git@github.com:owner/repo.git', 'github.com:owner/repo', 'git@github.com:/owner/repo.git', 'ssh://git@github.com/owner/repo.git',
  'ssh://git@SSH.github.com:443/owner/repo.git', 'https://github.mycorp.com/team/service.git', 'https://github.example.com:8443/org/repo.git',
  'ssh://git@github.example.com:2222/org/repo.git', 'https://github.com/owner', 'https://github.com/owner/repo/extra', 'https://github.com/owner/.git',
  'https://github.com/own%20er/r\u00e9po', 'https://gitlab.com/github/repo', 'https://github.com/owner/repo.git.git',
  'https://github.com/owner/repo/pull/12', 'https://github.com/Owner/Repo/pull/12/files?w=1#diff', 'https://github.example.com:8443/org/repo/pull/7',
  'https://github.com/owner/repo/pull/12x', 'https://github.com/owner/repo/pull/', 'https://github.com/owner/repo/issues/12', 'https://github.com/owner/repo/PULL/0012 ',
  'https://gitlab.com/owner/repo/pull/12', 'https://github.com/owner/repo/pull/12?', 'https://github.com/owner/repo/pull/12 13',
];

const GITLAB = [
  ...EVERY_HOST, 'https://gitlab.com/group/sub/deeper/project', 'https://oauth2:glpat-secret@gitlab.com/group/project.git/', 'git@gitlab.com:group/sub/project.git',
  'ssh://git@altssh.gitlab.com:443/group/project.git', 'https://gitlab.example.com:8443/team/app.git', 'ssh://git@gitlab.example.com:2222/team/app.git',
  'http://gitlab.internal/team/app.git', 'HTTP://GitLab.com/Group/Project.GIT', 'https://gitlab.com/project-only', 'https://gitlab.com/group/-/project',
  'https://gitlab.com/group//project', 'git@code.example.com:team/app.git', 'https://code.example.com/git/team/app.git', 'ssh://git@code.example.com/team/app',
  'https://gitlab.com/group/project/-/merge_requests/5', 'https://gitlab.com/group/sub/project/merge_requests/5/diffs#note_1', 'https://code.example.com/git/team/app/-/merge_requests/9',
  'https://gitlab.com/group/project/-/merge_requests/new', 'https://gitlab.com/project/-/merge_requests/5', 'https://github.com/a/b/-/merge_requests/5',
  'https://gitlab.com/a/b/-/merge_requests/1/x/-/merge_requests/2',
];

const BITBUCKET = [
  ...EVERY_HOST, 'https://dev@bitbucket.org/acme/web.git', 'https://x-token-auth:secret@bitbucket.org/acme/web', 'ssh://git@altssh.bitbucket.org:443/Acme/Web.git',
  'https://bitbucket.org/acme/web/', 'https://bitbucket.org/acme.git', 'https://bitbucket.org/acme/web/extra.git', 'git@bitbucket.org:../web.git', 'git@bitbucket.org:acme/..',
  'https://bitbucket.example.com:8443/stash/scm/proj/app.git', 'https://bitbucket.example.com/a//b/SCM/proj/app.git', 'git@bitbucket.example.com:PROJ/repo.git',
  'http://bitbucket.example.com/scm/proj/repo.GIT', 'http://bitbucket.example.com:80/scm/proj/repo', 'http://bitbucket.example.com:443/scm/proj/repo',
  'https://bitbucket.example.com:443/scm/proj/repo.git', 'https://bitbucket.example.com/scm/~Dev/notes.git', 'ssh://git@bitbucket.example.com:7999/~Dev/notes.git',
  'ssh://git@code.example.com:7999/proj/app.git', 'https://code.example.com/scm/proj/app.git', 'https://bitbucket.example.com/proj/app.git', 'https://bitbucket.example.com/app.git',
  'https://bitbucket.example.com/scm/../app.git', 'git@bitbucket.example.com:a/b/c.git', 'git@bitbucket.example.com:caf\u00e9/my%20app.git',
  'https://bitbucket.org/Acme/Web/pull-requests/7', 'https://www.bitbucket.org/acme/web/pull-requests/7/diff?w=1#comment-2',
  'https://bitbucket.example.com:8443/stash/projects/PROJ/repos/app/pull-requests/12/overview', 'https://bitbucket.example.com/users/Dev/repos/notes/pull-requests/1',
  'https://bitbucket.example.com/Projects/~Dev/Repos/Notes/pull-requests/1', 'https://code.example.com/projects/PROJ/repos/app/pull-requests/3',
  'http://bitbucket.example.com:80/projects/p/repos/r/pull-requests/3', 'https://bitbucket.org/acme/web/pull-requests/new?source=feature', 'https://bitbucket.org/acme/web/pull-requests/',
  'https://bitbucket.org/acme/web/extra/pull-requests/1', 'https://bitbucket.example.com/acme/web/pull-requests/1', 'https://github.com/projects/PROJ/repos/app/pull-requests/1',
  'https://bitbucket.example.com/groups/P/repos/app/pull-requests/1', 'https://bitbucket.example.com/projects/P/repo/app/pull-requests/1',
  'https://bitbucket.example.com/projects/../repos/app/pull-requests/1', 'https://user@bitbucket.org/acme/web/pull-requests/1',
];

const AZURE = [
  ...EVERY_HOST, 'git@ssh.dev.azure.com:v3/my-org/My%20Project/my-repo', 'ssh://git@ssh.dev.azure.com:22/v3/my-org/My%20Project/my-repo', 'dev.azure.com:v3/o/p/r',
  'https://dev.azure.com/my-org/My%20Project/_git/my-repo', 'https://user@dev.azure.com/my-org/My%20Project/_git/my-repo/', 'https://my-org.visualstudio.com/My%20Project/_git/my-repo',
  'https://my-org.visualstudio.com/DefaultCollection/proj/_git/repo.GIT', 'my-org@vs-ssh.visualstudio.com:v3/my-org/proj/repo', 'https://dev.azure.com/o/p/_git/r.git',
  'https://dev.azure.com/o/bad%2/_git/r', 'https://dev.azure.com/o/%E0%A4%A/_git/r', 'https://dev.azure.com/o/caf%C3%A9/_git/a%2Fb', 'https://dev.azure.com/o/p/_git/.git', 'https://dev.azure.com/o/p',
  'https://dev.azure.com/o/p/_git/r/extra', 'https://a.b.visualstudio.com/p/_git/r', 'https://dev.azure.com/o/p/_git/r/pullrequest/42', 'https://o.visualstudio.com/p/_git/r/pullrequest/42?_a=files',
  'https://dev.azure.com/o/p/_git/r/pullRequest/0042/', 'https://dev.azure.com/o/p/_git/r/pullrequest/new', 'https://dev.azure.com/o/p/_git/r/pullrequest/1/pullrequest/2', 'git@ssh.dev.azure.com:v3/o/p/r/pullrequest/3',
];

const SITES = ['https://code.example.com', 'https://CODE.example.com/git//', 'https://code.example.com/gi'];
const FIRSTS = [[], ['https://host.example/a/b'], ['https://github.com/a/b', 'https://gitlab.com/c/d', 'git@bitbucket.org:e/f', 'https://dev.azure.com/g/h/_git/i'], ['nothing', 'git@github.com:x/y.git', 'https://github.com/a/b']];

export default {
  'github-remote': { call: readGitHub, inputs: GITHUB.map((url) => [url]) },
  'first-github-remote': { call: (urls: string[]) => { const first = github.firstGitHubRemote(urls); return first && github.githubRepositorySpec(first); }, inputs: FIRSTS.map((urls) => [urls]) },
  'gitlab-remote': {
    call: readGitLab,
    inputs: [
      ...GITLAB.map((url) => [url, [], []]),
      ...GITLAB.filter((url) => url.includes('code.example.com')).flatMap((url) => [[url, ['code.example.com'], []], [url, ['code.example.com'], SITES]]),
    ],
  },
  'first-gitlab-remote': { call: (urls: string[]) => { const first = gitlab.firstGitLabRemote(urls, new Set()); return first && gitlab.gitLabProjectWebUrl(first); }, inputs: FIRSTS.map((urls) => [urls]) },
  'bitbucket-remote': {
    call: readBitbucket,
    inputs: [
      ...BITBUCKET.map((url) => [url, {}]),
      ...BITBUCKET.filter((url) => url.includes('.example.com')).map((url) => [url, { 'code.example.com': 'https://code.example.com/bitbucket', 'bitbucket.example.com': 'https://bitbucket.example.com:8443' }]),
    ],
  },
  'first-bitbucket-remote': { call: (urls: string[]) => { const first = bitbucket.firstBitbucketRemote(urls, new Map()); return first && bitbucket.bitbucketRepositoryWebUrl(first); }, inputs: FIRSTS.map((urls) => [urls]) },
  'azure-remote': { call: readAzure, inputs: AZURE.map((url) => [url]) },
  'first-azure-remote': { call: (urls: string[]) => { const first = azure.firstAzureRemote(urls); return first && azure.azureRepositoryKey(first); }, inputs: FIRSTS.map((urls) => [urls]) },
};
