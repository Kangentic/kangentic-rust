// The ways through the dialogs that connect a tracker, among them those of `tests/ui/{asana-auth,bitbucket-connect,
// gitlab-import,jira-import,trello-import}.spec.ts` that happen in the dialog.
import type { Step, Walk } from './walk';

const click = (testId: string): Step => ({ click: testId });
const type = (testId: string, text: string): Step => ({ type: [testId, text] });
const enter = (testId: string): Step => ({ key: [testId, 'Enter'] });
const blur = (testId: string): Step => ({ blur: testId });
const answer = (channel: string, value: unknown): Step => ({ answer: [channel, value] });
const refuse = (channel: string, message: string): Step => ({ refuse: [channel, message] });
const remove: Step = { remove: true };

const walk = (draw: string) => (name: string, steps: Step[], props?: Record<string, unknown>): Walk => ({ name: `${draw}: ${name}`, draw, ...(props && { props }), steps });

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
  bitbucket('closed while it connects', [ownBucket, bucketToken('token'), click('bitbucket-connect-connect-btn'), remove, refuse(bucket.connect, 'boom')], at('bitbucket.example.com')),
];

export const walks: Walk[] = [...asanaWalks, ...jiraWalks, ...trelloWalks, ...boardWalks, ...gitlabWalks, ...bitbucketWalks];
