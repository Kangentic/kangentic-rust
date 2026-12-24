// Every walk of these screens. Here are the ways through the dialogs that connect a tracker, among them those of
// `tests/ui/{asana-auth,bitbucket-connect,gitlab-import,jira-import,trello-import}.spec.ts` that happen in the
// dialog, and through the menu and the dialog for an import. The files beside it have the others.
import { backlogList } from './backlog-walks';
import { dialogWalks } from './dialog-walks';
import { issueWalks } from './issue-walks';
import { labelsAndPriorities } from './label-walks';
import { answer, blur, click, clickText, enter, escape, press, refuse, remove, scroll, type, walk } from './steps';
import type { Step, Walk } from './walk';


const asana = walk('asana');
const PAT = 'boards:asana:setPat';
const pat = (text: string) => type('asana-setup-pat-input', text);
const asanaWalks = [
  asana('a token is saved', [pat(' 1/abc '), click('asana-setup-toggle-token-btn'), click('asana-setup-save-btn'), answer(PAT, { ok: true, email: 'you@example.com' })]),
  asana('an empty token', [enter('asana-setup-pat-input'), pat('   '), enter('asana-setup-pat-input'), pat('x')]),
  asana('a refused token', [pat('short'), enter('asana-setup-pat-input'), enter('asana-setup-pat-input'), answer(PAT, { ok: false, error: 'That token looks too short.' }), answer(PAT, { ok: false }), pat('longer')]),
  asana('a token main fails on', [pat('abc'), click('asana-setup-save-btn'), refuse(PAT, 'The keychain is locked')]),
  asana('closed while it saves', [pat('abc'), click('asana-setup-save-btn'), remove, answer(PAT, { ok: true })]),
  asana('closed before it fails', [pat('abc'), click('asana-setup-save-btn'), remove, refuse(PAT, 'boom')]),
  asana('reopened with a reason', [click('asana-setup-open-console-btn'), refuse('shell:openExternal', 'no browser')], { initialError: 'The saved token was revoked.' }),
];

const jira = walk('jira');
const STATUS = 'boards:jira:authStatus';
const DETECT = 'boards:jira:detectSite';
const CONNECT = 'boards:jira:connect';
const SIGN_IN = 'boards:jira:signIn';
const cloud = { site: 'https://acme.atlassian.net', deployment: 'cloud' };
const dataCenter = { site: 'https://jira.example.com/base', deployment: 'datacenter' };
const signIn = (signInAvailable: boolean) => answer(STATUS, { connected: false, signInAvailable });
const at = (site: string, more: object = {}) => ({ prefill: { site, ...more } });
const onAcme = at('https://acme.atlassian.net/');
const site = (text: string) => type('jira-connect-site-input', text);
const email = (text: string) => type('jira-connect-email-input', text);
const secret = (text: string) => type('jira-connect-secret-input', text);
const failure = (code: string, more: object = {}) => answer(CONNECT, { ok: false, code, ...more });
const jiraWalks = [
  jira('no site yet, then a cloud site', [
    enter('jira-connect-secret-input'), site(' acme.atlassian.net '), blur('jira-connect-site-input'), blur('jira-connect-site-input'), signIn(true), answer(DETECT, cloud),
    email('you@example.com'), secret(' token '), click('jira-connect-secret-input-toggle'), enter('jira-connect-secret-input'), click('jira-connect-connect-btn'), answer(CONNECT, { ok: true, site: cloud.site, account: 'You' }),
  ]),
  jira('no site yet, then a data center', [
    site('jira.example.com'), email('you@example.com'), blur('jira-connect-site-input'), answer(DETECT, dataCenter), signIn(true), click('jira-connect-open-profile-btn'), answer('shell:openExternal', null),
    secret('token'), click('jira-connect-connect-btn'), failure('rejected'), secret('other'), click('jira-connect-back-btn'), click('jira-connect-choice-password'),
    type('jira-connect-username-input', 'you'), secret('hunter2'), enter('jira-connect-secret-input'), failure('captcha'), enter('jira-connect-secret-input'), failure('password-off'),
    enter('jira-connect-secret-input'), failure('rejected'), site('jira.other.example.com'), blur('jira-connect-site-input'), answer(DETECT, { ...dataCenter, site: 'https://jira.other.example.com' }),
  ]),
  jira('a cloud site offers both ways', [
    signIn(true), answer(DETECT, cloud), click('jira-connect-choice-sign-in'), click('jira-connect-reopen-btn'), answer('boards:jira:reopenSignIn', null), click('jira-connect-back-btn'),
    click('jira-connect-choice-sign-in'), answer(SIGN_IN, { ok: false, cancelled: true }), answer(SIGN_IN, { ok: false, cancelled: false, error: 'This account cannot open the site.' }), click('jira-connect-choice-api-token'),
    secret('token'), click('jira-connect-back-btn'), click('jira-connect-choice-sign-in'), answer(SIGN_IN, { ok: true, site: cloud.site, account: 'You' }),
  ], onAcme),
  jira('a cancelled sign-in and one that fails', [
    signIn(true), answer(DETECT, cloud), click('jira-connect-choice-sign-in'), answer(SIGN_IN, { ok: false, cancelled: true }), click('jira-connect-choice-sign-in'), refuse(SIGN_IN, 'boom'),
    click('jira-connect-choice-sign-in'), click('jira-connect-cancel-btn'), remove,
  ], { ...onAcme, initialError: 'Atlassian signed you out.' }),
  jira('a cloud site with no sign-in', [answer(DETECT, cloud), signIn(false), click('jira-connect-open-tokens-btn'), refuse('shell:openExternal', 'no browser'), secret('token'), email('you@example.com'), enter('jira-connect-secret-input'), failure('rejected')], onAcme),
  jira('the email is known', [refuse(STATUS, 'boom'), answer(DETECT, cloud), secret('token'), enter('jira-connect-secret-input'), failure('unreachable', { site: 'acme.atlassian.net', detail: 'ENOTFOUND' })], { ...at('acme.atlassian.net', { method: 'api-token', email: 'you@example.com' }), initialError: 'Jira refused the saved token.' }),
  jira('an api token with sign-in offered', [signIn(true), answer(DETECT, cloud), click('jira-connect-back-btn')], at('acme.atlassian.net', { method: 'api-token', email: 'you@example.com' })),
  jira('a remembered sign-in starts again', [signIn(true), answer(DETECT, cloud), click('jira-connect-back-btn')], at('acme.atlassian.net', { method: 'oauth' })),
  jira('a remembered sign-in with none offered', [signIn(false), answer(DETECT, cloud)], at('acme.atlassian.net', { method: 'oauth' })),
  jira('closed before a remembered sign-in starts', [signIn(true), remove, answer(DETECT, cloud)], at('acme.atlassian.net', { method: 'oauth' })),
  jira('a data center offers both ways', [signIn(true), answer(DETECT, dataCenter), click('jira-connect-choice-pat'), secret('token'), enter('jira-connect-secret-input'), refuse(CONNECT, 'boom'), click('jira-connect-back-btn'), click('jira-connect-choice-password')], { ...at('jira.example.com/base/'), initialError: 'The token ran out.' }),
  jira('a remembered data center token', [signIn(true), answer(DETECT, dataCenter), secret('token'), enter('jira-connect-secret-input'), failure('invalid')], { ...at('jira.example.com', { method: 'pat' }), initialError: 'The token ran out.' }),
  jira('a remembered password', [signIn(true), answer(DETECT, dataCenter), click('jira-connect-cancel-btn')], at('jira.example.com', { method: 'password', username: 'you' })),
  jira('a site that cannot be read', [refuse(DETECT, 'boom'), signIn(true), blur('jira-connect-site-input'), answer(DETECT, cloud)], onAcme),
  jira('an answer for a site since edited', [
    site('one.atlassian.net'), blur('jira-connect-site-input'), site('two.example.com'), blur('jira-connect-site-input'), signIn(true), refuse(DETECT, 'late'), answer(DETECT, dataCenter),
  ]),
  jira('closed while it connects', [site('a.atlassian.net'), email('you@example.com'), secret('token'), click('jira-connect-connect-btn'), click('jira-connect-cancel-btn'), remove, answer(CONNECT, { ok: true, site: cloud.site, account: 'You' })]),
];

const trello = walk('trello');
const TRELLO_STATUS = 'boards:trello:authStatus';
const TRELLO_SIGN_IN = 'boards:trello:signIn';
const TRELLO_CONNECT = 'boards:trello:connect';
const offered = answer(TRELLO_STATUS, { connected: false, signInAvailable: true });
const notOffered = answer(TRELLO_STATUS, { connected: false, signInAvailable: false });
const key = (text: string) => type('trello-setup-key-input', text);
const token = (text: string) => type('trello-setup-token-input', text);
const trelloWalks = [
  trello('only an own key', [
    notOffered, click('trello-setup-open-app-admin-btn'), refuse('shell:openExternal', 'no browser'), key(' key '), click('trello-setup-open-approval-btn'), refuse('boards:trello:openApproval', 'That is not a key.'),
    token(' token '), click('trello-setup-toggle-token-btn'), enter('trello-setup-token-input'), answer(TRELLO_CONNECT, { ok: false, field: 'apiKey', error: 'invalid key' }), key('other'), enter('trello-setup-token-input'),
    answer(TRELLO_CONNECT, { ok: false }), click('trello-setup-save-btn'), refuse(TRELLO_CONNECT, 'boom'), token('new'), click('trello-setup-save-btn'), answer(TRELLO_CONNECT, { ok: true }),
  ]),
  trello('both ways in', [
    offered, click('trello-setup-own-key-btn'), key('key'), click('trello-setup-back-btn'), click('trello-setup-sign-in-btn'), click('trello-setup-reopen-btn'), refuse('boards:trello:reopenSignIn', 'boom'),
    click('trello-setup-back-btn'), click('trello-setup-sign-in-btn'), answer(TRELLO_SIGN_IN, { ok: false, cancelled: true }), answer(TRELLO_SIGN_IN, { ok: false, cancelled: false, error: 'You said no in the browser.' }),
    click('trello-setup-own-key-btn'), click('trello-setup-back-btn'), click('trello-setup-sign-in-btn'), answer(TRELLO_SIGN_IN, { ok: true }),
  ], { initialError: 'invalid token' }),
  trello('cancelled while the browser waits', [offered, click('trello-setup-sign-in-btn'), click('trello-setup-cancel-btn'), remove, answer(TRELLO_SIGN_IN, { ok: true })]),
  trello('a sign-in main fails on', [offered, click('trello-setup-sign-in-btn'), refuse(TRELLO_SIGN_IN, 'boom')]),
  trello('a status that fails', [refuse(TRELLO_STATUS, 'boom'), click('trello-setup-cancel-btn')], { initialError: 'invalid token' }),
  trello('closed before the status', [remove, offered]),
  trello('closed while it connects', [notOffered, key('key'), token('token'), click('trello-setup-save-btn'), remove, answer(TRELLO_CONNECT, { ok: true })]),
  trello('closed before the approval page fails', [notOffered, key('key'), click('trello-setup-open-approval-btn'), remove, refuse('boards:trello:openApproval', 'boom')]),
];

const boards = walk('trello-boards');
const LIST = 'boards:trello:listBoards';
const board = (number: number, name: string, workspaceName: string | null) => ({ id: `b${number}`, shortLink: `short${number}`, name, url: `https://trello.com/b/short${number}/${number}`, workspaceName });
const listed = { boards: [board(1, 'Sprint', 'Acme'), board(2, 'Ideas', null), board(3, 'Backlog', 'Acme'), board(4, 'Home & garden', 'Mine')] };
const existingSources = [
  { id: 's1', source: 'trello', label: 'Backlog', repository: 'short3', url: 'https://trello.com/b/short3/3', createdAt: '2026-01-01T00:00:00.000Z' },
  { id: 's2', source: 'jira', label: 'Sprint', repository: 'short1', url: 'https://example.com', createdAt: '2026-01-01T00:00:00.000Z' },
];
const boardWalks = [
  boards('pick one', [answer(LIST, listed), click('trello-board-short3'), click('trello-board-short1'), click('import-submenu-back-btn')], { existingSources }),
  boards('none', [answer(LIST, { boards: [] })]),
  boards('a refused token', [answer(LIST, { boards: [], error: 'invalid token' })]),
  boards('a list that fails', [refuse(LIST, 'The network is down')]),
  boards('busy with an error', [answer(LIST, listed), click('trello-board-short1')], { existingSources, busy: true, error: 'This board is closed.' }),
  boards('closed before the list', [remove, answer(LIST, { boards: [], error: 'invalid token' })]),
];

const gitlab = walk('gitlab');
const serverChannels = (area: string) => ({ detect: `boards:${area}:detectServer`, connect: `boards:${area}:connectToken`, signIn: `boards:${area}:signIn`, reopen: `boards:${area}:reopenSignIn`, cancel: `boards:${area}:cancelSignIn` });
const lab = serverChannels('gitlab');
const isLab = (signInAvailable: boolean) => answer(lab.detect, { ok: true, site: 'https://gitlab.com', isGitLabCom: true, signInAvailable });
const ownLab = answer(lab.detect, { ok: true, site: 'https://git.example.com/lab', isGitLabCom: false, signInAvailable: false });
const labServer = (text: string) => type('gitlab-connect-server-input', text);
const labToken = (text: string) => type('gitlab-connect-token-input', text);
const gitlabWalks = [
  gitlab('gitlab.com with no sign-in', [
    isLab(false), click('gitlab-connect-open-tokens-btn'), answer('shell:openExternal', null), enter('gitlab-connect-token-input'), labToken('token'), enter('gitlab-connect-token-input'), click('gitlab-connect-connect-btn'),
    answer(lab.connect, { ok: false, code: 'rejected', message: 'GitLab said: 401 Unauthorized' }), labToken('other'), click('gitlab-connect-connect-btn'), answer(lab.connect, { ok: false, code: 'rejected' }),
    click('gitlab-connect-connect-btn'), refuse(lab.connect, 'boom'), click('gitlab-connect-connect-btn'), answer(lab.connect, { ok: true, site: 'https://gitlab.com', account: 'you' }),
  ]),
  gitlab('gitlab.com offers both ways', [
    isLab(true), click('gitlab-connect-choice-sign-in'), click('gitlab-connect-reopen-btn'), refuse(lab.reopen, 'boom'), click('gitlab-connect-back-btn'), answer(lab.cancel, null), answer(lab.signIn, { ok: false, code: 'cancelled' }),
    click('gitlab-connect-choice-sign-in'), answer(lab.signIn, { ok: false, code: 'sign-in-failed' }), click('gitlab-connect-choice-sign-in'), answer(lab.signIn, { ok: false, code: 'sign-in-failed', message: 'You said no.' }),
    click('gitlab-connect-choice-sign-in'), refuse(lab.signIn, 'boom'), click('gitlab-connect-choice-token'), labToken('token'), click('gitlab-connect-back-btn'), click('gitlab-connect-choice-sign-in'),
    answer(lab.signIn, { ok: true, site: 'https://gitlab.com', account: 'you' }),
  ], { notice: 'This sign-in can only read.' }),
  gitlab('a server of their own', [ownLab, labToken('token'), click('gitlab-connect-connect-btn'), answer(lab.connect, { ok: false, code: 'unreachable', site: 'git.example.com', detail: 'ECONNREFUSED' }), labServer('gitlab.com'), blur('gitlab-connect-server-input'), isLab(true)], { ...at('HTTPS://git.example.com/lab//'), initialError: 'The token ran out.', notice: 'This sign-in can only read.' }),
  gitlab('not a GitLab server', [answer(lab.detect, { ok: false, code: 'not-gitlab', site: 'git.example.com' }), labServer('nowhere.example.com'), blur('gitlab-connect-server-input'), answer(lab.detect, { ok: false, code: 'unreachable' }), labServer('x y'), blur('gitlab-connect-server-input'), answer(lab.detect, { ok: false, code: 'invalid' })], at('git.example.com')),
  gitlab('a check that fails', [refuse(lab.detect, 'boom'), blur('gitlab-connect-server-input'), ownLab], at('git.example.com')),
  gitlab('an answer for a server since edited', [ownLab, labServer('one.example.com'), blur('gitlab-connect-server-input'), labServer('two.example.com'), blur('gitlab-connect-server-input'), refuse(lab.detect, 'late'), ownLab], at('git.example.com')),
  gitlab('cancelled while the browser waits', [isLab(true), click('gitlab-connect-choice-sign-in'), click('gitlab-connect-cancel-btn'), refuse(lab.cancel, 'boom'), remove, answer(lab.signIn, { ok: true, site: 'https://gitlab.com', account: 'you' })]),
  gitlab('a sign-in that ends after the way back', [isLab(true), click('gitlab-connect-choice-sign-in'), click('gitlab-connect-back-btn'), answer(lab.signIn, { ok: true, site: 'https://gitlab.com', account: 'you' })]),
  gitlab('a sign-in that fails after the way back', [isLab(true), click('gitlab-connect-choice-sign-in'), click('gitlab-connect-back-btn'), click('gitlab-connect-choice-token'), labToken('token'), answer(lab.signIn, { ok: false, code: 'sign-in-failed' })]),
  gitlab('taken away while the browser waits', [isLab(true), click('gitlab-connect-choice-sign-in'), remove]),
];

const bitbucket = walk('bitbucket');
const bucket = serverChannels('bitbucket');
const isCloud = (signInAvailable: boolean) => answer(bucket.detect, { ok: true, site: 'https://bitbucket.org', deployment: 'cloud', signInAvailable });
const ownBucket = answer(bucket.detect, { ok: true, site: 'https://bitbucket.example.com', deployment: 'datacenter', signInAvailable: false });
const bucketServer = (text: string) => type('bitbucket-connect-server-input', text);
const bucketToken = (text: string) => type('bitbucket-connect-token-input', text);
const bitbucketWalks = [
  bitbucket('cloud, then a data center', [
    isCloud(false), click('bitbucket-connect-open-tokens-btn'), answer('shell:openExternal', null), bucketToken('token'), click('bitbucket-connect-connect-btn'), type('bitbucket-connect-email-input', 'you@example.com'), click('bitbucket-connect-connect-btn'),
    answer(bucket.connect, { ok: false, code: 'rejected' }), bucketServer('bitbucket.example.com'), blur('bitbucket-connect-server-input'), ownBucket, enter('bitbucket-connect-token-input'), answer(bucket.connect, { ok: false, code: 'rejected', message: 'The token has no write access.' }),
    click('bitbucket-connect-open-tokens-btn'), bucketServer('Bitbucket.org'), bucketServer('bitbucket.example.com'), enter('bitbucket-connect-token-input'), answer(bucket.connect, { ok: true, site: 'https://bitbucket.example.com', account: 'you' }),
  ]),
  bitbucket('cloud offers both ways', [
    isCloud(true), click('bitbucket-connect-choice-token'), click('bitbucket-connect-back-btn'), click('bitbucket-connect-choice-sign-in'), click('bitbucket-connect-reopen-btn'), answer(bucket.reopen, null),
    answer(bucket.signIn, { ok: false, code: 'cancelled' }), click('bitbucket-connect-back-btn'), refuse(bucket.cancel, 'boom'), click('bitbucket-connect-choice-sign-in'), answer(bucket.signIn, { ok: false, code: 'sign-in-failed' }),
    click('bitbucket-connect-choice-sign-in'), answer(bucket.signIn, { ok: true, site: 'https://bitbucket.org', account: 'you' }),
  ], { initialError: 'Bitbucket signed you out.' }),
  bitbucket('the email is known', [isCloud(false), bucketToken('token'), enter('bitbucket-connect-token-input'), answer(bucket.connect, { ok: false, code: 'invalid' }), refuse(bucket.connect, 'nobody asked')], { prefill: { site: 'bitbucket.org', email: 'you@example.com' }, notice: 'This sign-in can only read.' }),
  bitbucket('no email and a bad address', [answer(bucket.detect, { ok: false, code: 'invalid' }), type('bitbucket-connect-email-input', ' '), bucketServer('a b')]),
  bitbucket('not a Bitbucket server', [answer(bucket.detect, { ok: false, code: 'not-bitbucket' }), bucketServer('down.example.com'), blur('bitbucket-connect-server-input'), answer(bucket.detect, { ok: false, code: 'unreachable', site: 'down.example.com', detail: '' })], at('git.example.com')),
  bitbucket('a sign-in that ends after the way back', [isCloud(true), click('bitbucket-connect-choice-sign-in'), click('bitbucket-connect-back-btn'), answer(bucket.signIn, { ok: true, site: 'https://bitbucket.org', account: 'you' })]),
  bitbucket('a sign-in that fails after the way back', [isCloud(true), click('bitbucket-connect-choice-sign-in'), click('bitbucket-connect-back-btn'), click('bitbucket-connect-choice-token'), bucketToken('token'), answer(bucket.signIn, { ok: false, code: 'sign-in-failed' })]),
  bitbucket('closed while it connects', [ownBucket, bucketToken('token'), click('bitbucket-connect-connect-btn'), remove, refuse(bucket.connect, 'boom')], at('bitbucket.example.com')),
];

const menu = walk('import-popover');
/** One that listens to the document. */
const menuInBrowser = (name: string, steps: Step[], props?: Record<string, unknown>): Walk => ({ ...menu(name, steps, props), inBrowser: true });
const SOURCES = 'backlog:importSourcesList';
const CHECK = 'backlog:importCheckCli';
const ADD = 'backlog:importSourcesAdd';
const UPDATE = 'backlog:importSourcesUpdate';
const REMOVE = 'backlog:importSourcesRemove';
const FOLDER = 'dialog:selectFolder';
const MISSING = 'git:prSignInsMissing';
const RESOLVE = 'task:resolvePr';
const LAB_STATUS = 'boards:gitlab:authStatus';
const source = (id: string, kind: string, label: string, more: object = {}) => ({ id, source: kind, label, repository: `acme/${id}`, url: `https://example.com/${id}`, createdAt: '2026-01-01T00:00:00.000Z', ...more });
const saved = [
  source('hub', 'github_issues', 'acme/web', { taskLabel: 'web' }),
  source('lab', 'gitlab', 'acme/platform', { scopeKind: 'group', host: 'git.example.com' }),
  source('notes', 'obsidian_notes', 'Notes & plans', { url: '/mock/vault/Notes & plans' }),
  source('script', 'script', 'Changes', { url: 'node a.js\nnode b.js', taskLabel: 'ours' }),
  source('gone', 'mystery', 'A very long name that has to be cut because no menu is ever as wide as this one is'),
];
const openMenu = click('import-sources-btn');
const opened = [openMenu, answer(SOURCES, saved)];
const addTo = (provider: string) => [openMenu, answer(SOURCES, []), click('add-import-source-btn'), click(`import-provider-${provider}`)];
const back = click('import-submenu-back-btn');
const url = (text: string) => type('import-source-url-input', text);
const label = (text: string) => type('import-source-label-input', text);
const sourceName = (text: string) => type('import-source-name-input', text);
const connect = click('import-source-connect-btn');
const ready = answer(CHECK, { available: true, authenticated: true });
const connected = (channel: string, more: object = {}) => answer(channel, { connected: true, signInAvailable: false, ...more });
const missing = (channel: string, more: object = {}) => answer(channel, { connected: false, signInAvailable: false, ...more });
const sourceMenu = (id: string) => click(`import-source-menu-btn-${id}`);
const refusedSignIn = (channel: string, text: string) => refuse(channel, `Error invoking remote method '${channel}': SignInRefusedError: ${text}`);
const pullRequest = (id: string, pr_url: string | null) => ({
  id, display_id: 1, title: id, description: '', issue_links: [], artifacts: [], swimlane_id: 's', position: 0, agent: null, session_id: null, worktree_path: null, worktree_folder: null, worktree_skip_reason: null,
  branch_name: null, pr_number: null, pr_url, pr_state: null, pr_merge_readiness: null, pr_head_sha: null, pr_head_branch: null, pr_head_repository: null, pr_maintainer_can_push: null, pr_head_local_sha: null,
  head_sha: null, pushed_branch: null, external_id: null, external_source: null, external_url: null, base_branch: null, resolved_base_branch: null, use_worktree: null, labels: [], priority: 0, model_override: null,
  effort_override: null, agent_override: null, permission_mode: null, auto_command: null, profile_id: null, run_mode: 'auto', automations_disabled: false, workflow_id: null, workflow_project_id: null,
  route_start_swimlane_id: null, route_last_swimlane_id: null, skipped_swimlane_ids: [], wait_swimlane_ids: [], canvas_x: null, canvas_y: null, plan_approval: null, attachment_count: 0, auto_command_state: null,
  auto_command_text: null, auto_command_error: null, auto_command_at: null, detail_view_state: null, archived_at: null, created_at: '2026-01-01T00:00:00.000Z', updated_at: '2026-01-01T00:00:00.000Z',
});
const LAB_PR = 'https://gitlab.com/acme/web/-/merge_requests/1';
const HUB_PR = 'https://github.com/acme/web/pull/2';
const waitingPullRequests = {
  tasks: [pullRequest('t1', LAB_PR), pullRequest('t2', HUB_PR), pullRequest('t3', null), pullRequest('t4', LAB_PR)],
  missingSignIns: { [LAB_PR]: 'GitLab', [HUB_PR]: null },
};
const menuWalks = [
  menu('opened with nothing in it', [openMenu, answer(SOURCES, []), openMenu, openMenu]),
  menu('in the toolbar', [openMenu, refuse(SOURCES, 'boom')], { inToolbar: true, labelHidden: true }),
  menu('a saved source', [...opened, click('import-source-notes'), openMenu, click('import-source-hub'), openMenu, answer(SOURCES, [])]),
  menu('a type, its form and the way back', [
    ...addTo('github'), click('import-source-type-github_projects'), back, back, click('import-provider-github'), click('import-source-type-github_issues'), connect, enter('import-source-url-input'), url('  '), connect,
    url(' https://github.com/acme/web.git '), url('https://github.com/acme/site'), label('mine'), url('https://github.com/acme/web'), connect, connect, answer(CHECK, { available: false, authenticated: false }), enter('import-source-url-input'),
    answer(CHECK, { available: true, authenticated: false, error: 'Run gh auth login.' }), label('  '), enter('import-source-label-input'), ready, answer(ADD, source('new', 'github_issues', 'acme/web')), openMenu,
  ]),
  menu('a label goes with it', [...addTo('azure'), url('https://dev.azure.com/acme/web'), connect, ready, refuse(ADD, ''), connect, ready, refuse(ADD, `Error invoking remote method '${ADD}': Error: There is no such project.`), back]),
  menu('a source that is known already', [...opened, click('add-import-source-btn'), click('import-provider-azure'), url('x'), connect, ready, answer(ADD, saved[0]), openMenu]),
  menu('left while it connects', [...addTo('azure'), url('https://dev.azure.com/acme/web'), connect, back, click('import-provider-obsidian'), click('import-source-type-obsidian_notes'), ready, answer(ADD, source('new', 'azure_devops', 'web')), openMenu]),
  menu('taken away while it connects', [...addTo('azure'), url('https://dev.azure.com/acme/web'), connect, ready, remove, answer(ADD, source('new', 'azure_devops', 'web'))]),
  menu('taken away before the list', [openMenu, remove, answer(SOURCES, saved)]),
  menu('a provider with a sign-in', [...addTo('asana'), connected('boards:asana:authStatus'), url('https://app.asana.com/0/1/list'), back, click('import-provider-asana'), click('import-provider-jira'), connected('boards:asana:authStatus'), connected(STATUS)]),
  menu('a provider with no sign-in', [
    ...addTo('trello'), missing(TRELLO_STATUS), notOffered, click('trello-setup-cancel-btn'), click('import-provider-asana'), refuse('boards:asana:authStatus', 'boom'), pat('1/abc'), click('asana-setup-save-btn'), answer(PAT, { ok: true, email: 'you@example.com' }),
  ]),
  // Asana's dialog still saves when it is gone, and the menu goes on with what it was drawn with.
  menu('a sign-in that is saved after it was cancelled', [
    ...addTo('asana'), missing('boards:asana:authStatus'), pat('1/abc'), click('asana-setup-save-btn'), clickText('Cancel'), answer(PAT, { ok: true, email: 'you@example.com' }), openMenu, openMenu, answer(SOURCES, []), click('add-import-source-btn'), click('import-provider-asana'), missing('boards:asana:authStatus'),
    pat('1/abc'), click('asana-setup-save-btn'), clickText('Cancel'), click('import-provider-github'), answer(PAT, { ok: true, email: 'you@example.com' }), url('https://app.asana.com/0/1/list'), back,
  ]),
  menu('an answer for a provider somebody left', [...addTo('gitlab'), back, missing(LAB_STATUS), click('add-import-source-btn'), click('import-provider-gitlab'), click('import-provider-github'), connected(LAB_STATUS)]),
  menu('a link with no sign-in for its site', [
    ...addTo('jira'), connected(STATUS), url(' assignee = me '), connect, missing(STATUS, { reason: 'ambiguous-site' }), url('https://jira.example.com/browse/ENG-1'), connect,
    missing(STATUS, { prefill: { site: 'https://jira.example.com' } }), click('jira-connect-cancel-btn'), connect, missing(STATUS, { prefill: { site: 'https://jira.example.com', method: 'pat' } }), signIn(false), signIn(false), answer(DETECT, dataCenter), answer(DETECT, dataCenter),
    secret('token'), click('jira-connect-connect-btn'), answer(CONNECT, { ok: true, site: dataCenter.site, account: 'You' }), connected(STATUS), ready, answer(ADD, source('new', 'jira', 'ENG')),
  ]),
  menu('a sign-in main refuses', [
    ...addTo('jira'), connected(STATUS), url('https://acme.atlassian.net/browse/ENG-1'), connect, connected(STATUS, { prefill: { site: 'https://acme.atlassian.net', method: 'api-token', email: 'you@example.com' } }), ready, refusedSignIn(ADD, 'Jira refused the saved token.'),
    signIn(true), answer(DETECT, cloud), click('jira-connect-cancel-btn'), connect, refuse(STATUS, 'The network is down'),
  ]),
  menu('a sign-in that can only read', [
    ...addTo('gitlab'), connected(LAB_STATUS), url('https://gitlab.com/acme/web'), connect, connected(LAB_STATUS, { readOnly: true, prefill: { site: 'https://gitlab.com', method: 'token' } }), isLab(true), click('gitlab-connect-cancel-btn'),
    connected(LAB_STATUS, { readOnly: true }), ready, answer(ADD, source('new', 'gitlab', 'acme/web')),
  ]),
  menu('a sign-in that is replaced, and the pull requests that waited for it', [
    ...addTo('gitlab'), connected(LAB_STATUS), url('https://gitlab.com/acme/web'), connect, connected(LAB_STATUS, { readOnly: true }), isLab(false), labToken('token'), click('gitlab-connect-connect-btn'), answer(lab.connect, { ok: true, site: 'https://gitlab.com', account: 'you' }),
    answer(MISSING, {}), answer(RESOLVE, { task: null, linked: false, reason: 'not-found' }), refuse(RESOLVE, 'boom'), connected(LAB_STATUS), ready, answer(ADD, source('new', 'gitlab', 'acme/web')),
  ], waitingPullRequests),
  menu('a saved source is changed', [
    ...opened, sourceMenu('hub'), click('edit-source-hub'), label(' front '), click('import-source-save-btn'), click('import-source-save-btn'), refuse(UPDATE, 'The file is locked'), enter('import-source-label-input'), refuse(UPDATE, ''), back,
    sourceMenu('hub'), click('edit-source-hub'), label(''), enter('import-source-label-input'), answer(UPDATE, source('hub', 'github_issues', 'acme/web')), sourceMenu('notes'), click('edit-source-notes'), back,
  ]),
  menu('a saved script is changed', [
    ...opened, sourceMenu('script'), click('edit-source-script'), sourceName(' '), enter('import-source-name-input'), click('import-source-save-btn'), sourceName(' Ours '), enter('import-source-name-input'), answer(UPDATE, { ...saved[3], label: 'Ours' }),
  ]),
  menu('a source of no known kind', [...opened, sourceMenu('gone'), click('edit-source-gone'), sourceMenu('gone'), click('remove-source-gone'), refuse(REMOVE, 'boom'), sourceMenu('gone'), click('remove-source-gone'), answer(REMOVE, null)]),
  menu('connected again', [
    ...opened, sourceMenu('lab'), click('reconnect-source-lab'), connected(LAB_STATUS, { readOnly: true, prefill: { site: 'https://git.example.com', method: 'token' } }), ownLab, click('gitlab-connect-cancel-btn'),
    sourceMenu('lab'), click('reconnect-source-lab'), refuse(LAB_STATUS, 'boom'), isLab(false), labToken('token'), click('gitlab-connect-connect-btn'), answer(lab.connect, { ok: true, site: 'https://gitlab.com', account: 'you' }), answer(MISSING, { [LAB_PR]: 'GitLab' }),
  ], waitingPullRequests),
  menu('a folder', [
    ...addTo('obsidian'), click('import-source-type-obsidian_notes'), answer(FOLDER, null), click('import-source-type-obsidian_checklist'), refuse(FOLDER, 'boom'), click('import-source-type-obsidian_checklist'), answer(FOLDER, '/mock/vault/Daily notes'),
    connect, answer(CHECK, { available: false, authenticated: false, error: 'The folder is gone.' }), back,
  ]),
  menu('a script', [
    ...addTo('script'), sourceName('Ours'), enter('import-source-name-input'), url('node list.js'), sourceName('  '), enter('import-source-label-input'), sourceName(' Ours '), label('ours'), connect, ready, answer(ADD, source('new', 'script', 'Ours')),
  ]),
  menu('a board from a list', [
    openMenu, answer(SOURCES, existingSources), click('add-import-source-btn'), click('import-provider-trello'), connected(TRELLO_STATUS), answer(LIST, listed), click('trello-board-short1'), answer(CHECK, { available: true, authenticated: false }),
    click('trello-board-short1'), ready, answer(ADD, source('new', 'trello', 'Sprint')), openMenu, click('add-import-source-btn'), click('import-provider-trello'), connected(TRELLO_STATUS), answer(LIST, listed), click('trello-board-short3'),
  ]),
  menu('a list of boards that is refused', [
    ...addTo('trello'), connected(TRELLO_STATUS), answer(LIST, { boards: [], error: 'invalid token' }), notOffered, key('key'), token('token'), click('trello-setup-save-btn'), answer(TRELLO_CONNECT, { ok: true }), answer(LIST, { boards: [], error: 'invalid key' }),
    click('trello-setup-cancel-btn'),
  ]),
  menuInBrowser('a press outside', [...opened, press('import-popover'), press('import-sources-btn'), sourceMenu('hub'), press('edit-source-hub'), press('page'), openMenu, click('add-import-source-btn'), press('page'), openMenu]),
  menuInBrowser('a press beside a dialog', [...addTo('asana'), missing('boards:asana:authStatus'), press('page'), escape]),
  menuInBrowser('Escape goes back', [
    ...addTo('github'), click('import-source-type-github_issues'), escape, escape, escape, escape,
    openMenu, answer(SOURCES, saved), sourceMenu('hub'), escape, sourceMenu('hub'), click('edit-source-hub'), escape, click('add-import-source-btn'), click('import-provider-azure'), escape, escape, escape,
  ]),
];

const list = walk('import-dialog');
const listInBrowser = (name: string, steps: Step[], props?: Record<string, unknown>): Walk => ({ ...list(name, steps, props), inBrowser: true });
const CACHED = 'backlog:importGetCached';
const RECONCILE = 'backlog:importReconcile';
const EXECUTE = 'backlog:importExecute';
const BACKLOG = 'backlog:list';
const of = (kind: string, more: object = {}) => ({ source: source('src', kind, 'acme/web', more) });
const issue = (externalId: string, title: string, more: object = {}) => ({
  externalId, externalSource: 'github_issues', externalUrl: `https://github.com/acme/web/issues/${externalId}`, title, body: `About ${title}`, labels: [], assignee: null, state: 'open', stateCategory: 'open',
  createdAt: '2026-01-02T00:00:00.000Z', updatedAt: '2026-01-02T00:00:00.000Z', alreadyImported: false, attachmentCount: 0, ...more,
});
const issues = [
  issue('41', 'The oldest', { createdAt: '2025-01-01T00:00:00.000Z', labels: ['bug', 'web', 'a', 'b', 'c', 'd'], assignee: 'dana', state: 'Doing', stateOrder: 2, workItemType: 'Task' }),
  issue('42', 'The newest', { createdAt: '2026-03-01T00:00:00.000Z', labels: ['Bug'], assignee: 'alex', state: 'To do', stateOrder: 1, workItemType: 'Epic', priority: 'High', dueDate: '2026-05-01', displayId: 'ENG-42' }),
  issue('43', 'With a file', { attachmentCount: 2, fileAttachments: [{ url: 'https://example.com/a.png', filename: 'a.png', sizeBytes: 12, externalRef: 'ref-1' }], state: 'unknown' }),
  issue('44', 'Closed & done', { state: 'Done', stateCategory: 'closed', stateOrder: 3 }),
  issue('45', 'Here already', { alreadyImported: true, assignee: 'dana', state: 'Doing', stateOrder: 4 }),
  issue('46', 'With no date', { createdAt: '', state: 'Anywhere', labels: ['web'] }),
];
const cached = (found: object[]) => answer(CACHED, { issues: found });
const reconciled = (found: object[]) => answer(RECONCILE, { issues: found, added: found.length, updated: 0, removed: 0 });
const listOf = (found: object[]) => [cached([]), ready, reconciled(found)];
const search = (text: string) => type('import-search', text);
const all = click('import-select-all');
const importThem = click('import-execute-btn');
const imported = (count: number, more: object = {}) => answer(EXECUTE, { imported: count, skippedDuplicates: 0, skippedAttachments: 0, items: [], ...more });
const row = (externalId: string) => click(`import-issue-${externalId}`);
const option = (key: string, value: string) => click(`filter-option-${key}-${value}`);
const connectAgain = click('import-connect-provider-btn');
const chooseFolder = click('import-choose-folder-btn');
const imports = issues.map((found) => ({ ...found, alreadyImported: true }));
const github = of('github_issues');
const listWalks = [
  list('what was kept shows first', [cached(issues), ready, reconciled([...issues, issue('47', 'One more')]), clickText('Cancel')], github),
  list('the check answers before what was kept', [ready, cached([]), reconciled([])], github),
  list('what was kept cannot be read', [refuse(CACHED, 'boom'), ready, reconciled(issues)], github),
  list('what was kept is nothing', [cached([]), ready, reconciled([issue('1', 'The only one')])], github),
  list('a search', [
    ...listOf(issues), search('42'), search('#41'), search(' #41 '), search('41'), search('# '), search('eng-42'), search('newest'), search('BUG'), search('@dana'), search('epic'), search('about'), search('unknown'), search('the oldest#'), search('  '),
    search('nothing has this'), click('import-clear-filters-btn'),
  ], github),
  list('the states', [...listOf(issues), all, clickText('Closed'), all, clickText('All'), clickText('Imported'), clickText('Open'), search('here'), clickText('Closed'), clickText('Imported'), click('import-clear-filters-btn')], github),
  list('a state with nothing in it', [...listOf([issues[0]]), clickText('Closed'), clickText('Imported')], github),
  list('the filters', [
    ...listOf(issues), clickText('Status'), option('status', 'To do'), option('status', 'Doing'), option('status', 'To do'), clickText('Status'), clickText('Type'), option('type', 'Epic'), click('import-clear-filters-btn'), option('type', 'Epic'), clickText('Type'),
    clickText('Assignee'), option('assignee', 'dana'), clickText('Assignee'), click('import-clear-filters-btn'), clickText('Label'), option('label', 'web'), option('label', 'Bug'), clickText('Clear'), clickText('Label'),
  ], github),
  list('states with no place in an order', [
    ...listOf([issue('1', 'One', { state: 'open' }), issue('2', 'Two', { state: 'Blocked' }), issue('3', 'Three', { state: '\u00c4ndern' }), issue('4', 'Four', { state: 'closed', stateOrder: 1 }), issue('5', 'Five', { state: 'backlog', stateOrder: 1 })]), clickText('Status'), option('status', 'Blocked'),
  ], github),
  list('import', [
    ...listOf(issues), all, importThem, imported(4, { skippedDuplicates: 1, skippedAttachments: 1, detailUnavailable: 2 }), answer(BACKLOG, []),
  ], of('github_issues', { taskLabel: ' web ' })),
  list('import with nothing to tell besides', [...listOf([issues[0]]), all, importThem, imported(1, { skippedAttachments: 3, detailUnavailable: 1 })], of('github_issues', { taskLabel: '  ' })),
  list('import what a filter hides by now', [...listOf(issues), all, search('newest'), importThem, imported(4), refuse(BACKLOG, 'boom')], github),
  list('as many are hidden as show', [...listOf(issues), search('newest'), all, search('oldest'), all, all, search('')], github),
  list('an import that fails', [
    ...listOf(issues), all, importThem, refuse(EXECUTE, `Error invoking remote method '${EXECUTE}': RefusalError: The project is gone.`), importThem, refuse(EXECUTE, 'boom'), clickText('Retry'), reconciled(issues), importThem, refuse(EXECUTE, ''),
  ], github),
  list('closed while it imports', [...listOf(issues), all, importThem, clickText('Cancel'), remove, imported(4), answer(BACKLOG, [])], github),
  list('closed while an import fails', [...listOf(issues), all, importThem, remove, refuse(EXECUTE, 'boom')], github),
  list('closed before the answers', [remove, cached(issues), ready], github),
  list('closed while it syncs', [cached(issues), ready, remove, refuse(RECONCILE, 'boom')], of('jira')),
  list('it cannot sync', [cached([]), ready, refuse(RECONCILE, ''), clickText('Retry'), refuse(RECONCILE, `Error invoking remote method '${RECONCILE}': Error: The network is down`), clickText('Retry'), reconciled(issues)], github),
  list('it cannot sync with something kept', [cached(issues), ready, refuse(RECONCILE, 'boom'), clickText('Retry'), reconciled([])], github),
  list('it cannot sync because the sign-in ended', [cached(issues), ready, refuse(RECONCILE, 'boom'), answer(CHECK, { available: true, authenticated: false, error: 'Sign in to Jira again.' })], of('jira')),
  list('it cannot sync with a sign-in that ended for no reason', [cached([]), ready, refuse(RECONCILE, 'boom'), answer(CHECK, { available: true, authenticated: false })], of('jira')),
  list('it cannot sync with a sign-in that works', [cached([]), ready, refuse(RECONCILE, 'boom'), ready, clickText('Retry'), refuse(RECONCILE, 'boom'), answer(CHECK, { available: false, authenticated: false, error: 'no' })], of('jira')),
  list('it cannot sync, nor ask for the sign-in', [cached([]), ready, refuse(RECONCILE, 'boom'), refuse(CHECK, 'boom')], of('jira')),
  list('a retry while the sign-in is asked for', [cached([]), ready, refuse(RECONCILE, 'boom'), remove, answer(CHECK, { available: true, authenticated: false })], of('jira')),
  list('no tool to ask with', [answer(CHECK, { available: false, authenticated: false, error: 'Install the GitHub CLI.\nThen sign in.' }), cached(issues)], github),
  list('a tool with no sign-in', [cached(issues), answer(CHECK, { available: true, authenticated: false })], github),
  list('a check that fails', [cached([]), refuse(CHECK, `Error invoking remote method '${CHECK}': Error: spawn failed`)], github),
  list('a check that says nothing', [cached([]), refuse(CHECK, ''), clickText('Closed')], github),
  list('connected again', [
    cached([]), answer(CHECK, { available: true, authenticated: false, error: 'Jira refused the saved token.' }), connectAgain, connected(STATUS, { prefill: { site: 'https://acme.atlassian.net', method: 'api-token', email: 'you@example.com' } }), signIn(false),
    answer(DETECT, cloud), click('jira-connect-cancel-btn'), connectAgain, refuse(STATUS, 'boom'), signIn(false), site('https://acme.atlassian.net'), answer(DETECT, cloud), email('you@example.com'), secret('token'), click('jira-connect-connect-btn'),
    answer(CONNECT, { ok: true, site: cloud.site, account: 'You' }), answer(MISSING, {}), ready, reconciled(issues),
  ], { ...of('jira'), ...waitingPullRequests }),
  list('connected again with something in the list', [
    cached(issues), answer(CHECK, { available: true, authenticated: false }), connectAgain, pat('1/abc'), click('asana-setup-save-btn'), answer(PAT, { ok: true, email: 'you@example.com' }), refuse(CHECK, 'boom'),
  ], of('asana')),
  list('all are here already', [...listOf(imports), clickText('Refresh to check for new items'), search('x'), reconciled(imports), search(''), clickText('Imported'), clickText('Closed')], github),
  list('a project', [...listOf([issue('PVTI_1', 'An issue', { externalSource: 'github_projects', externalUrl: 'https://github.com/acme/web/issues/7' }), issue('PVTI_2', 'A draft', { externalSource: 'github_projects', externalUrl: 'https://github.com/orgs/acme/projects/1' })]), search('7'), search('#7'), search('PVTI')], of('github_projects')),
  list('a source with no states', [...listOf([issue('a', 'Changes', { externalSource: 'script', createdAt: '' })])], of('script', { url: 'node a.js' })),
  list('a folder that is gone', [
    cached([]), answer(CHECK, { available: false, authenticated: false, error: 'The folder is gone.' }), chooseFolder, chooseFolder, answer(FOLDER, null), chooseFolder, answer(FOLDER, ''), chooseFolder, refuse(FOLDER, 'boom'), chooseFolder, answer(FOLDER, '/mock/vault/New'),
    refuse(ADD, `Error invoking remote method '${ADD}': RefusalError: This folder is in no vault.`), chooseFolder, answer(FOLDER, '/mock/vault/New'), refuse(ADD, ''), chooseFolder, answer(FOLDER, '/mock/vault/New'), answer(ADD, source('new', 'obsidian_notes', 'New')), answer(REMOVE, null),
  ], of('obsidian_notes', { url: '/mock/vault/Old', taskLabel: 'notes' })),
  list('a folder that is back', [
    cached([]), answer(CHECK, { available: false, authenticated: false, error: 'The folder is gone.' }), chooseFolder, answer(FOLDER, '/mock/vault/Old'), answer(ADD, source('src', 'obsidian_notes', 'Old')), ready, reconciled([issue('n', 'A note')]),
  ], of('obsidian_notes')),
  list('the old folder stays', [
    cached([]), answer(CHECK, { available: false, authenticated: false, error: 'The folder is gone.' }), chooseFolder, answer(FOLDER, '/mock/vault/New'), remove, answer(ADD, source('new', 'obsidian_notes', 'New')), refuse(REMOVE, 'boom'),
  ], of('obsidian_checklist')),
  listInBrowser('the rows', [
    cached(issues), row('42'), row('41'), row('42'), ready, reconciled([issue('47', 'One more', { createdAt: '2026-04-01T00:00:00.000Z', labels: ['WEB'], title: '#47' }), ...issues.slice(1)]), clickText('All'), clickText('Imported'), row('45'), row('44'), importThem, press('page'), escape,
    refuse(EXECUTE, 'boom'), escape,
  ], of('github_issues', { taskLabel: 'web' })),
  listInBrowser('a long list', [
    ...listOf(Array.from({ length: 300 }, (_, index) => issue(String(index), `Number ${index}`, index % 7 ? {} : { labels: ['a long label that takes room', 'another label that takes room', 'x', 'y', 'z'] }))),
    scroll(3000), scroll(200), all, scroll(9000), search('29'), scroll(0), search(''), scroll(100_000),
  ], github),
  listInBrowser('a press beside it, and Escape', [
    cached([]), answer(CHECK, { available: true, authenticated: false }), connectAgain, answer(STATUS, { connected: false, signInAvailable: false }), signIn(false), press('page'), escape,
  ], of('jira')),
];

export const walks: Walk[] = [...dialogWalks, ...backlogList, ...labelsAndPriorities, ...listWalks, ...menuWalks, ...asanaWalks, ...jiraWalks, ...trelloWalks, ...boardWalks, ...gitlabWalks, ...bitbucketWalks, ...issueWalks];
