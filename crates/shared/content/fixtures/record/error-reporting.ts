import { BENIGN_RENDERER_ERRORS, isBenignRendererError } from '../../../../../src/shared/error-reporting/benign-renderer-errors';
import {
  errnoTagOf,
  errorCodeOf,
  errorNameOf,
  isRuntimeDefect,
  pathFreeCopy,
  syscallOf,
  unnamedErrnoOf,
} from '../../../../../src/shared/error-reporting/handled-error-copy';
import { IPC_REJECTION_DUPLICATE_PATTERN, isIpcRejectionMainSaw } from '../../../../../src/shared/error-reporting/ipc-rejection';
import { RefusalError, SIGN_IN_REFUSED_ERROR_NAME, SignInRefusedError } from '../../../../../src/shared/error-reporting/refusal';
import {
  REPORTED_FAILURE_MARKER,
  hasReportedFailureMarker,
  rejectionMessage,
  withoutReportedFailureMarker,
} from '../../../../../src/shared/error-reporting/reported-failure-marker';
import {
  CONSOLE_BREADCRUMB_TAGS,
  EXTERNAL_CONSOLE_BREADCRUMB_PREFIXES,
  KANGENTIC_URL_PREFIXES,
  RELAY_DIAL_BREADCRUMB_CATEGORY,
  filterBreadcrumb,
  keepPowerMonitorBreadcrumb,
  redactPaths,
} from '../../../../../src/shared/error-reporting/sentry-breadcrumbs';
import type { BreadcrumbShape } from '../../../../../src/shared/error-reporting/sentry-breadcrumbs';
import { SENTRY_DATA_COLLECTION } from '../../../../../src/shared/error-reporting/sentry-data-collection';
import {
  AgentUserSetupError,
  UserConfigurationError,
  isUserConfigurationError,
} from '../../../../../src/shared/error-reporting/user-configuration-error';
import type { UserSetupMatch } from '../../../../../src/shared/error-reporting/user-configuration-error';
import { constant, each, samples } from './shared';

// An error is no JSON, so a recording describes one. With no name it is a thrown value that is no error.
interface Caught {
  name?: string;
  message?: string;
  code?: string | number;
  errno?: number;
  syscall?: string;
  stack?: string;
}
const thrown = ({ name, message = '', stack, ...fields }: Caught): unknown => {
  if (name === undefined) return Object.keys(fields).length > 0 ? { ...fields, stack } : message;
  const error = Object.assign(new Error(message), fields);
  error.name = name;
  // A stack of its own would name this computer's folders.
  error.stack = stack ?? 'Error: with no frames';
  return error;
};

interface Crumb {
  category?: string;
  message?: string;
  level?: string;
  data?: Record<string, unknown>;
  arguments?: unknown[];
}
const isDescribed = (value: unknown): value is { error: Caught } => typeof value === 'object' && value !== null && 'error' in value;
const breadcrumb = ({ category, message, level, data, arguments: logged }: Crumb): BreadcrumbShape => ({
  ...(category === undefined ? {} : { category }),
  ...(message === undefined ? {} : { message }),
  ...(level === undefined ? {} : { level }),
  ...(data || logged
    ? { data: { ...data, ...(logged ? { arguments: logged.map((value) => (isDescribed(value) ? thrown(value.error) : value)) } : {}) } }
    : {}),
});
const logged = (values: unknown[], level = 'log'): Crumb => ({ category: 'console', level, message: 'as logged', arguments: values });
const withData = (category: string, data: Record<string, unknown>, message?: string): Crumb => ({ category, message, data });
const relayDial = (data: Record<string, unknown>) => withData(RELAY_DIAL_BREADCRUMB_CATEGORY, data, 'relay dial failed');

const DIAL = '0123456789abcdef';
const crumbs: Crumb[] = [
  logged(['[agent-detect] claude: found via PATH at C:\\Users\\dev\\.local\\bin\\claude.EXE (2.1.0)']),
  logged(['Analytics: Failed to send event']),
  ...CONSOLE_BREADCRUMB_TAGS.map((tag) => logged([`${tag} something happened`])),
  logged(['[SHUTDOWN] pty-drain:timeout 1500ms lingering=4120,4188 blind=1 deferred=2']),
  logged(['[UPDATER] Download failed, retrying in 30s:', { error: { name: 'Error', message: 'open C:\\Users\\dev\\x.zip', code: 'ENOENT' } }]),
  logged(["Error occurred in handler for 'task:move':", { error: { name: 'Error', message: 'fatal: a branch' } }]),
  logged(['[APP] Startup failed:', { error: { name: 'Fix the login redirect', code: 'task: Fix' } }]),
  logged(['[APP] Startup failed:', { error: { name: 'TypeError', code: 'fix-the-login-redirect-1a2b' } }]),
  logged(['[APP] Startup failed:', { error: { name: 'Error', code: 128 } }, { error: { name: 'Error', code: -4058 } }]),
  logged(['[APP] Startup failed:', { error: { name: 'Error', code: 12_345_678_901 } }, { error: { name: 'Error', code: 1.5 } }]),
  logged(['[APP] Startup failed:', { error: { name: 'Error', code: 'SQLITE_BUSY' } }, { error: { name: 'A'.repeat(65), code: '42' } }]),
  logged(['[UPDATER] Counting:', 'getaddrinfo ENOTFOUND example-proxy.internal', { projectPath: 'C:\\Users\\dev' }, 3, false, null, [1], 0.5, -0]),
  logged(['[electron-updater] New version 0.44.0 has been downloaded to /home/dev/.cache/kangentic-updater/pending/x.deb']),
  logged(['[electron-updater] File has 12 changed blocks'], 'debug'),
  logged([]),
  logged([{ tag: '[APP]' }]),
  logged([' [APP] x']),
  { category: 'console', message: '[APP] x' },
  { category: 'console', message: '[APP] x', data: { logger: 'console' } },
  { category: 'ui.click', message: 'div.flex.min-w-0 > button.px-2.rounded[title="C:\\Users\\dev\\example-client\\app\n2 thinking, 0 idle"]' },
  { category: 'ui.click', message: 'div.row > input#branch.w-full[type="text"][name="fix-the-login"][aria-label="example-app: 1 running"][alt=""]' },
  { category: 'ui.input', message: 'textarea.xterm-helper-textarea[aria-label="Terminal input"]' },
  { category: 'ui.click', message: 'button.tab[title="notes"] and more (bash)"]' },
  { category: 'ui.click', message: 'div[data-path="src/example-client/secrets.ts"]' },
  { category: 'ui.click', message: 'button.px-2', data: { anything: 'x' } },
  { category: 'ui.click' },
  withData('electron', { id: 7, url: 'https://www.google.com/search?q=example' }, 'renderer.dom-ready'),
  withData('electron', { url: 'app:///.vite/index.html?taskId=abc#pane', title: 'Fix the login redirect', id: 1 }, 'renderer.dom-ready'),
  withData('electron', { url: 'app:///index.html#pane?x' }),
  withData('electron', { url: 'https://example.com/x', id: '7' }, 'renderer.dom-ready'),
  { category: 'electron', message: 'app.ready' },
  withData('child-process', { type: 'Utility', reason: 'killed', exitCode: 1, serviceName: 'kangentic-embeddings' }, "'Utility' process exited with 'killed'"),
  withData('child_process', { spawnfile: '/home/dev/.opencode/bin/opencode' }, "Child process errored with 'spawn /home/dev/.opencode/bin/opencode ENOENT'"),
  withData('child_process', { spawnfile: 'C:\\Program Files\\GitHub CLI\\gh.EXE', cwd: 'x' }, "Child process exited with code '1'"),
  withData('child_process', { spawnfile: 'folder/' }),
  withData('child_process', { cwd: 'C:\\Users\\dev\\example-client' }, "Child process errored with 'spawn C:\\Users\\dev\\example-client\\tool.exe ENOENT'"),
  { category: 'child_process' },
  withData('electron.net', { url: 'https://github.com/Kangentic/kangentic/releases/latest?utm=x#top', status_code: 504, method: 'GET' }),
  withData('electron.net', { method: 'GET', url: 'https://release-assets.githubusercontent.com/github-production-release-asset/1/2?X-Amz-Signature=abc' }),
  withData('fetch', { method: 'GET', url: 'https://user:secret@raw.githubusercontent.com/Kangentic/kangentic/main/announcements.json' }),
  withData('http', { 'http.method': 'POST', status_code: 200, url: 'https://hooks.example.com/services/T0000/B0000/secretvalue' }),
  withData('http', { 'http.method': 'GET', status_code: 401, url: 'https://example-org.atlassian.net/rest/api/3/issue/EX-1', 'http.query': '?fields=summary' }, 'GET https://example-org.atlassian.net/x'),
  withData('xhr', { method: 'GET', url: 'https://github.com/kangentic-lookalike/app/releases' }),
  withData('xhr', { method: null, status_code: true, url: 'HTTPS://GitHub.com:443/kangentic/a/../b c' }),
  withData('fetch', { method: 'GET', url: '/relative/only' }),
  withData('fetch', { method: 'GET', url: 'data:text/plain,x' }),
  { category: 'http', message: 'GET https://example-org.atlassian.net/x' },
  relayDial({ slot: 'secret-slot-value', outcome: 'failed', stack: 'chromium', relay_dial_id: DIAL, reason: 'net::ERR to relay.example.com' }),
  ...['opened', 'timed_out', 'closed by peer', 1].map((outcome) => relayDial({ relay_dial_id: DIAL, stack: 'node', outcome })),
  ...[`${DIAL}00`, DIAL.toUpperCase(), 123, `${DIAL}\n`].map((id) => relayDial({ relay_dial_id: id, stack: 'node', outcome: 'opened' })),
  ...['wss://relay.example.com', 'node2', 'Node', 'abcdefghijklmnopq', ''].map((stack) => relayDial({ relay_dial_id: DIAL, stack, outcome: 'opened' })),
  relayDial({ stack: 'node', outcome: 'opened' }),
  relayDial({ relay_dial_id: DIAL, outcome: 'opened' }),
  relayDial({ relay_dial_id: DIAL, stack: 'node' }),
  { category: RELAY_DIAL_BREADCRUMB_CATEGORY, message: 'relay dial failed' },
  { category: 'sentry.event', message: 'x' },
  { category: 'navigation', message: 'x' },
  { category: 'some.future.category', message: 'x' },
  { message: 'x' },
  // Logged arguments on a crumb that is no log line go with the rest of its data.
  ...['ui.click', 'ui.input', 'electron', 'child_process', 'http', 'electron.net', 'fetch', 'xhr'].map((category): Crumb => ({ category, message: 'button.px-2', arguments: ['C:\\Users\\dev\\secret'] })),
  { ...relayDial({ relay_dial_id: DIAL, stack: 'node', outcome: 'opened' }), arguments: ['C:\\Users\\dev\\secret'] },
  // Thrown values that are no error.
  logged(['[APP] x', { error: { message: 'boom' } }, { error: { code: 'EBUSY' } }, 1]),
];

const paths = [
  'found via PATH at C:\\Users\\First Last\\.local\\bin\\claude.EXE (2.1.0)',
  'fatal: packfile D:/work/example-client/.git/objects/pack/x.pack',
  'at file:///C:/Users/dev/app/index.js:1:2',
  'loaded FILE:///Users/dev/example-client/index.html',
  'share \\\\fileserver\\clients\\example-client\\notes.md is offline',
  'share \\\\?\\UNC\\fileserver\\clients\\example-client\\notes.md is offline',
  'open \\\\?\\C:\\Users\\dev\\example-client\\node_modules\\x.node failed',
  'open \\\\.\\C:\\Users\\dev\\example-client\\x.db failed',
  '--cwd /home/dev/projects/example-client/.kangentic/worktrees/1 --model x',
  'mounted at /Volumes/Work Drive/example-client/src',
  "ENOENT: no such file or directory, open '/Users/dev/Library/Caches/x/update.zip'",
  'at C:\\Users\\dev\\app.asar\\main.js:12:5',
  'C:\\Users\\dev\\a;D:\\work\\b',
  'PATH=/usr/local/bin:/home/dev/.local/bin',
  '(/Users/dev/x/y)',
  '/home/dev/a /srv/example-client/b',
  'https://github.com/Kangentic/kangentic/releases/download/v0.44.0/latest.yml',
  'dev server at http://localhost:5176/index.html',
  'renderer at app:///.vite/build/renderer/main_window/index.html',
  'cache at ~/.cache/kangentic-updater',
  'status n/a after 1/3 attempts in /tmp',
  '[SHUTDOWN] pty-drain:start n=2 blind=0 deferred=1',
  'xC:\\Users\\dev\\a 9C:/b \u00e9C:\\Users\\dev',
  'line /home/dev/a\n/srv/b/c \u00e9/home/dev/x',
  '',
];

const marked = `Disk full${REPORTED_FAILURE_MARKER}`;
const STACK = 'Error: secret C:\\Users\\dev\\x\nmore text\n    at open (app.js:1:2)\n    at later (app.js:3:4)';

export const errorReporting = {
  'benign-renderer-error-patterns': constant(BENIGN_RENDERER_ERRORS.map((pattern) => pattern.source)),
  'benign-renderer-error': {
    call: (message: string) => {
      const answers = [isBenignRendererError(new Error(message)), isBenignRendererError(message)];
      if (answers[0] !== answers[1]) throw new Error('an error and its text answer differently');
      return answers[0];
    },
    inputs: each(['Uncaught TextModel got disposed before DiffEditorWidget model got reset.', 'trying to pop an empty stack', 'Trying to pop an empty stack', '']),
  },
  'caught-error': {
    call: (caught: Caught) => {
      const error = thrown(caught);
      return [errorNameOf(error), errorCodeOf(error), unnamedErrnoOf(error), errnoTagOf(error), syscallOf(error), isRuntimeDefect(error)].map(
        (value) => value ?? null,
      );
    },
    inputs: each<Caught>([
      { name: 'Error', message: 'x' },
      { name: 'TypeError' }, { name: 'RangeError' }, { name: 'ReferenceError' }, { name: 'SyntaxError' },
      { name: '' }, { name: 'My error' }, { name: '$_a1' }, { name: '1a' }, { name: 'A'.repeat(64) }, { name: 'A'.repeat(65) }, { name: 'Error\n' },
      { name: 'Error', code: 'ENOENT', errno: -4058, syscall: 'open' },
      { name: 'Error', code: 'enoent', errno: -4058, syscall: 'spawn git' },
      { name: 'Error', code: 5, errno: 0, syscall: 'lstat_x' },
      { name: 'Error', code: 'E'.repeat(65), errno: 1.5, syscall: 'a'.repeat(33) },
      { name: 'Error', errno: 9_007_199_254_740_991 }, { name: 'Error', errno: 9_007_199_254_740_992 },
      { message: 'a string' },
      { code: 'EBUSY', errno: 16 }, { errno: 16, syscall: 'read' },
      { name: 'Error', code: 'SQLITE_BUSY' }, { name: 'Error', code: 'E2BIG' }, { name: 'Error', code: 'E'.repeat(64), syscall: 'a'.repeat(32) },
    ]),
  },
  'path-free-copy': {
    call: (source: string, caught: Caught) => {
      const { name, message, stack } = pathFreeCopy(source, thrown(caught));
      // With no frames of its own the copy has the ones of this file, so the recording names one made up.
      const ownFrames = caught.name !== undefined && /\n\s+at /.test(caught.stack ?? '');
      return { name, message, stack: ownFrames ? stack : `${stack?.split(/\n\s+at /)[0]}\n    at here (own.ts:1:1)` };
    },
    inputs: [
      ['ipc', { name: 'TypeError', message: 'secret', stack: STACK }],
      ['ipc', { name: 'My error', message: 'secret', stack: 'Error\r\n\tat x' }],
      ['mcp_tool', { name: 'Error', message: 'secret', stack: 'Error: no frames at all' }],
      ['mcp_tool', { message: 'a string with a title' }],
      ['mcp_tool', { code: 'EBUSY', stack: STACK }],
    ],
  },
  'ipc-rejection-pattern': constant(IPC_REJECTION_DUPLICATE_PATTERN.source),
  'ipc-rejection': {
    call: isIpcRejectionMainSaw,
    inputs: each([
      "Error invoking remote method 'task:move': Error: Worktree setup failed",
      "Error invoking remote method 'x': ",
      "Error invoking remote method 'x': Error: No handler registered for 'x'",
      "Error invoking remote method 'x': Error: An object could not be cloned.",
      "Error invoking remote method 'x': TypeError: No handler registered for 'x'",
      " Error invoking remote method 'x': Error: y",
      "Error invoking remote method 'a\nb': Error: y",
      'Error: y',
    ]),
  },
  'user-errors': constant(
    [
      new UserConfigurationError('No.'),
      new AgentUserSetupError('login_required'),
      new RefusalError('No.'),
      new SignInRefusedError('No.', { cause: new Error('why') }),
    ].map((error) => {
      if (error instanceof SignInRefusedError && error.name !== SIGN_IN_REFUSED_ERROR_NAME) throw new Error(error.name);
      return [error.name, error.message, isUserConfigurationError(error), error instanceof RefusalError, error.cause instanceof Error ? error.cause.message : null];
    }),
  ),
  'user-setup-matches': samples<UserSetupMatch>([
    { failure: 'login_required', line: 'Please run /login' },
    { failure: 'bad_configuration', line: '' },
  ]),
  'reported-failure-marker': {
    call: (text: string) => [
      hasReportedFailureMarker(text),
      withoutReportedFailureMarker(text),
      rejectionMessage(new Error(text)),
      rejectionMessage(text),
    ],
    inputs: each([marked, `${marked} \n`, `${marked}\ufeff`, `${marked}.`, REPORTED_FAILURE_MARKER, REPORTED_FAILURE_MARKER.trim(), `${marked}${REPORTED_FAILURE_MARKER}`, 'Disk full  ', '', `${marked}\u0085`]),
  },
  'breadcrumb-lists': constant([CONSOLE_BREADCRUMB_TAGS, EXTERNAL_CONSOLE_BREADCRUMB_PREFIXES, KANGENTIC_URL_PREFIXES, RELAY_DIAL_BREADCRUMB_CATEGORY]),
  'filter-breadcrumb': {
    call: (described: Crumb) => {
      const kept = filterBreadcrumb(breadcrumb(described));
      return kept && [kept.category ?? null, kept.message ?? null, kept.level ?? null, kept.data ?? null];
    },
    inputs: each(crumbs),
  },
  'redact-paths': { call: redactPaths, inputs: each(paths) },
  'keep-power-monitor-breadcrumb': { call: keepPowerMonitorBreadcrumb, inputs: each(['speed-limit-change', 'suspend', '']) },
  'sentry-data-collection': constant(SENTRY_DATA_COLLECTION),
};
