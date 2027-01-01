// The pages and canvases that agents save, read, picture and delete.
import { CODE_REVIEW, DONE, EXECUTING, NOW, PLANNING, type Step, type Values, type World, row, scenarios, task } from './world';

const [A, B] = ['aaaaaaaaaaaa', 'bbbbbbbbbbbb'];
/** The id of the first artifact a scenario saves from `/src/plan`. */
const FIRST = '00000000000f';
const REMOTE = { hostId: 'host-1', path: '/home/dev/a' };
const SHEET = '<link rel="stylesheet" href="kangentic-canvas.css">';
const TASKS = [
  task('t1', 1, { swimlane_id: PLANNING }), task('t2', 2, { swimlane_id: EXECUTING, worktree_path: '/a/.kangentic/worktrees/2' }), task('t3', 3), task('t4', 4, { swimlane_id: DONE }), task('not_an_id', 5, { swimlane_id: PLANNING }),
];
type Caller = NonNullable<World['caller']>;
const by = (designRole?: Caller['designRole'], values: Caller = {}): World => ({ caller: { callerTaskId: 't1', callerSessionId: 's1-session', designRole, ...values } });
const WORLD: World = { rows: { a: TASKS }, ...by() };

const board = (file: string, title: string, values: Values = {}) => ({ file, title, width: 800, ...values });
const manifest = (...boards: Values[]) => JSON.stringify({ boards });
const under = (folder: string, files: Record<string, string>) => Object.fromEntries(Object.entries(files).map(([name, text]) => [`${folder}/${name}`, text]));
const artifactFolder = (taskId: string, artifactId: string) => `/a/.kangentic/artifacts/${taskId}/${artifactId}`;
/** An artifact on the disk: its record, and the files of its versions by the name of their folder. */
const held = (artifactId: string, values: Values, files: Record<string, Record<string, string>> = {}, taskId = 't1') => ({
  [`${artifactFolder(taskId, artifactId)}/artifact.json`]: JSON.stringify({
    id: artifactId, taskId, name: 'Plan', kind: 'page', original: null, versions: [version(1)], nextVersion: 2, createdAt: '2026-01-01T00:00:00.000Z', updatedAt: '2026-01-01T00:00:00.000Z', ...values,
  }),
  ...Object.assign({}, ...Object.entries(files).map(([folder, inside]) => under(`${artifactFolder(taskId, artifactId)}/${folder}`, inside))) as Record<string, string>,
});
const version = (number: number, values: Values = {}) => ({ number, savedAt: `2026-01-0${number}T00:00:00.000Z`, bytes: number * 100, ...values });
const original = (kind: string, values: Values = {}) => ({ kind, bytes: 9, savedAt: '2026-01-01T00:00:00.000Z', ...values });
const files = (changed: Record<string, string | null>): Step => ['files', changed];

const save = (params: Values, changes?: World): Step => ['artifact_save', params, changes];
const plan = (params: Values = {}, changes?: World) => save({ path: '/src/plan', name: 'Card links review', ...params }, changes);
const again = (params: Values = {}, changes?: World) => save({ path: '/src/plan', artifactId: FIRST, ...params }, changes);
const PLAN = under('/src/plan', { 'canvas.json': manifest(board('a.html', 'First')), 'a.html': '<h1>One</h1>' });
const saveSteps: Step[] = [
  save({}), save({ path: ' ' }), save({ path: 4 }), save({ path: '/src/plan' }), save({ path: '/src/plan', name: ' ' }), save({ path: '/src/plan', artifactId: 'NOPE' }), plan({ name: 'x'.repeat(41) }), plan({ name: `${'\u{1F600}'.repeat(20)}x` }),
  plan({ name: ` ${'x'.repeat(40)} ` }, { caller: {} }), plan({ taskId: '#9' }, by()), plan({ path: '/src/none' }), plan({ path: 'src/plan' }), again({ artifactId: A }), plan({ taskId: 'not_an_id' }),
];
const turnSteps: Step[] = [
  plan({}), again(), files({ '/src/plan/a.html': '<h1>Two</h1>' }), again({ name: 'Links' }, { turns: { 's1-session': 1000 } }), again(), files({ '/src/plan/a.html': '<h1>Three</h1>' }), again(),
  again({}, { turns: { 's1-session': 2000 } }), again({}, by(undefined, { callerSessionId: 's2' })), again({}, by()), ['artifact_list', {}], ['artifact_read', { artifactId: FIRST }], again({ name: '  ' }), again({ name: 'y'.repeat(41) }),
];
/** What the task has saved of its window. */
const windowOf = (state: string | null): Step => ['sql', `UPDATE tasks SET detail_view_state = ${state === null ? 'NULL' : `'${state}'`}, artifacts = '[]' WHERE id = 't1'`];
const gone = files(Object.fromEntries(['1', '4', '7', 'a', 'd'].map((count) => [`${artifactFolder('t1', count.padStart(12, '0'))}`, null])));
const viewSteps: Step[] = [
  windowOf('{"changesOpen":true,"browserOpen":true,"artifactsOpen":false,"split":0.5,"2":1}'), plan(), plan({ name: 'Second' }), files({ '/a/.kangentic/artifacts/t1': null }), windowOf('not json'), plan(), files({ '/a/.kangentic/artifacts/t1': null }), windowOf('[1]'), plan(),
  files({ '/a/.kangentic/artifacts/t1': null }), windowOf(null), plan(), plan({ taskId: 't3' }), plan({ taskId: 't4' }), gone,
];
const pageSteps: Step[] = [
  save({ path: '/src/page.html', name: 'Page' }), save({ path: 'C:\\src\\page.html', name: 'Page' }), save({ path: '/src/notes.md', name: 'Notes' }), save({ path: '/src/pic.png', name: 'Picture' }), save({ path: '/src/doc.pdf', name: 'Doc' }), save({ path: '/src/data.bin', name: 'Data' }),
  save({ path: '/src/loose', name: 'Loose' }), save({ path: '/src/missing', name: 'Missing' }), save({ path: '/src/broken', name: 'Broken' }), save({ path: '/src/skips', name: 'Skips' }), save({ path: '/src/kit', name: 'Kit' }), save({ path: '/src/sheet', name: 'Sheet' }),
];
const PAGES: Record<string, string> = {
  '/src/page.html': '<title>Hi</title>', 'C:/src/page.html': '<title>Hi</title>', '/src/notes.md': '# Notes\n\nText', '/src/pic.png': 'png', '/src/doc.pdf': '%PDF', '/src/data.bin': '\u0000\u0001',
  ...under('/src/loose', { 'a.html': 'a' }), ...under('/src/missing', { 'canvas.json': manifest(board('a.html', 'A'), board('b.html', 'B')), 'a.html': 'a' }), ...under('/src/broken', { 'canvas.json': '{' }),
  ...under('/src/skips', { 'index.html': 'page', '.git/x': 'x', 'node_modules/y.js': 'y', '.kangentic/z': 'z', 'kit-markup/pages/p.html': 'p', 'more/deep/one.css': 'a{}' }),
  ...under('/src/kit', { 'index.html': '<link href="kit/styles.css"><img src="kit/assets/used.png">', 'kit/styles.css': '@font-face{src:url(assets/font.woff2)}', 'kit/assets/used.png': 'used', 'kit/assets/font.woff2': 'font', 'kit/assets/unused.png': 'unused', 'kit-markup/pages/p.html': 'p' }),
  ...under('/src/sheet', { 'canvas.json': manifest(board('a.html', 'A')), 'a.html': SHEET }),
};
const noIndex: Step = ['sql', "CREATE TRIGGER no_index BEFORE UPDATE OF local_artifacts ON tasks BEGIN SELECT RAISE(FAIL, 'No index.'); END"];

/** A drawer that saves after its task left the column of the first version. */
const movedTo = (column: string | null, columnName?: string): Step => ['sql', ...(columnName ? [`UPDATE swimlanes SET name = '${columnName}' WHERE id = '${column}'`] : []), `UPDATE tasks SET swimlane_id = '${column}' WHERE id = 't1'`];
const LONG_NOTE = 'Make the plan cards line up with the header grid, and give the annual toggle more room so the savings badge never wraps under it';
const NOTED = { pendingPrompt: [LONG_NOTE, ' Option\n 2 '], pendingPromptFrom: ['owner', 'task_agent'] };
const laneSteps: Step[] = [
  plan({}, by('drawer')), again(), movedTo(EXECUTING, 'Build "it"'), again(), again({}, { turns: { 's1-session': 5 } }), again(), files(held(A, { versions: [version(1, { savedInLane: PLANNING })], ...NOTED })), again({ artifactId: A }), again({ artifactId: A }, { turns: {}, noteError: 'No agent.' }),
  files(held(B, {})), again({ artifactId: B }, by('drawer')), again({ artifactId: A }, by('task_agent')), movedTo(PLANNING), again({ artifactId: A }, by('drawer')),
  ['sql', 'PRAGMA foreign_keys = OFF', "UPDATE tasks SET swimlane_id = 'lost' WHERE id = 't1'"], again({ artifactId: A }),
];

const DECISIONS = manifest(
  board('copy.html', 'Copy', { options: [{ label: 'B1 Keep the kit' }, { label: 'B2 Drop it', recommended: true }] }), board('layout.html', 'Layout', { options: [{ label: ' A1 Tabs ', picked: true }, { label: 'A2 Rail' }] }),
  board('plain.html', 'Plain', { width: 1280, options: [{ label: 'Light' }, { label: 'Dark' }] }), board('notes.html', 'Notes', { fidelity: 'wireframe', options: [] }),
);
const NO_SPACE_NOTE = `${'x'.repeat(100)}`;
const HELD = {
  ...held(A, { name: 'Decisions', kind: 'canvas', versions: [version(1), version(2, { prompt: [LONG_NOTE, ' Option\n 2 ', NO_SPACE_NOTE, `${'y'.repeat(79)}\u{1F600}`, `aa ${'z'.repeat(90)}`], promptFrom: ['owner', 'task_agent', 'owner', 'owner', 'owner'] })], nextVersion: 3 }, { v2: { 'canvas.json': DECISIONS, 'copy.html': 'c' }, v1: { 'canvas.json': 'broken' } }),
  ...held(B, { name: 'Page', createdAt: '2026-01-02T00:00:00.000Z' }, { v1: { 'index.html': 'p', 'readable.md': 'r', 'content.md': 'c' } }),
  ...held('cccccccccccc', { name: 'From a link', createdAt: '2026-01-03T00:00:00.000Z', versions: [], original: original('web', { url: 'https://example.com/', file: 'index.html' }) }, { original: { 'index.html': 'w', 'canvas.json': manifest(board('index.html', 'One')) } }),
  ...held('dddddddddddd', { name: 'From Claude', createdAt: '2026-01-04T00:00:00.000Z', versions: [], original: original('claude', { url: 'https://claude.ai/x' }) }, { original: { 'canvas.json': manifest(board('a.html', 'A', { options: [{ label: 'x' }] }), board('b.html', 'B')) } }),
  ...held('eeeeeeeeeeee', { name: 'A sheet', createdAt: '2026-01-05T00:00:00.000Z', versions: [version(1)], original: original('document', { file: 'plan.docx', readable: 'plan.md' }) }, { original: { 'plan.docx': 'd', 'plan.md': 'm' }, v1: { 'index.html': 'x' } }),
  ...held('ffffffffffff', { name: 'Empty', createdAt: '2026-01-06T00:00:00.000Z', versions: [] }),
  [`${artifactFolder('t1', 'gggggggggggg')}/artifact.json`]: 'broken',
};
const read = (params: Values, changes?: World): Step => ['artifact_read', params, changes];
const readSteps: Step[] = [
  ['artifact_list', {}], ['artifact_list', { taskId: 't2' }], ['artifact_list', { taskId: '#1' }, by(undefined, { callerTaskId: null })], ['artifact_list', {}], ['artifact_list', { taskId: '#77' }], ['artifact_list', { taskId: ' ' }, by()], ['artifact_list', { taskId: 'not_an_id' }],
  read({}), read({ artifactId: 5 }), read({ artifactId: 'nope' }), read({ artifactId: 'zzzzzzzzzzzz' }), read({ artifactId: ` ${A} ` }), read({ artifactId: A, version: 1 }), read({ artifactId: A, version: 3 }), read({ artifactId: A, version: 1.5 }), read({ artifactId: A, version: '2' }), read({ artifactId: A, version: null }), read({ artifactId: A, version: 'original' }),
  ...[B, 'cccccccccccc', 'dddddddddddd', 'eeeeeeeeeeee', 'ffffffffffff'].map((artifactId) => read({ artifactId })), read({ artifactId: 'eeeeeeeeeeee', version: 'original' }), read({ artifactId: 'cccccccccccc', version: 1 }),
  ...(['drawer', 'task_agent', 'outside', 'unset'] as const).map((role) => read({ artifactId: B }, by(role))),
];
const roleSteps = (['drawer', 'task_agent', 'outside', 'unset'] as const).flatMap((role): Step[] => [
  plan({}, by(role)), save({ path: '/src/page.html', name: 'Page' }), ['artifact_list', {}], ['artifact_rename', { artifactId: A, name: 'New' }], ['artifact_open', { artifactId: A }], ['artifact_delete', { artifactId: A, olderThan: 1 }], read({ artifactId: 'nope' }), ['artifact_original', { path: '/src/pic.png' }],
]);

const changed = (command: string, ...calls: Values[]): Step[] => calls.map((params) => [command, params]);
const VERSIONS = {
  ...held(A, { versions: [version(1), version(2), version(4)], nextVersion: 5 }, { v1: { 'index.html': '1' }, v2: { 'index.html': '2' }, v4: { 'index.html': '4' } }), ...held(B, { name: 'Other', versions: [version(1)] }, { v1: { 'index.html': 'b' } }),
  ...held('cccccccccccc', { versions: [version(1)], original: original('image', { file: 'a.png' }) }, { v1: { 'index.html': 'c' }, original: { 'a.png': 'x' } }),
};
const changeSteps: Step[] = [
  ...changed('artifact_rename', {}, { name: ' ' }, { name: 'x'.repeat(41) }, { name: 'New' }, { artifactId: 'nope', name: 'New' }, { artifactId: A, name: '  New \n name ' }, { artifactId: A, name: 'New', taskId: '#9' }),
  ...changed('artifact_delete', { version: 1, olderThan: 2 }, { version: '1' }, { version: 0 }, { version: 1.5 }, { olderThan: 'x' }, { olderThan: -1 }, { artifactId: A, taskId: '#9' }, {}, { artifactId: 'zzzzzzzzzzzz' }, { artifactId: A, version: 3 }, { artifactId: A, olderThan: 3 }, { artifactId: A, olderThan: 1 }, { artifactId: A, version: 1 }, { artifactId: A, olderThan: 4 }, { artifactId: A, version: 4 }, { artifactId: A }, { artifactId: 'cccccccccccc', version: 1 }, { artifactId: 'cccccccccccc', version: null }, { artifactId: B, version: 1 }, { artifactId: B }),
];
const openSteps: Step[] = [
  ...changed('artifact_open', {}, { artifactId: A }, { artifactId: A, version: 2 }, { artifactId: A, version: 3 }, { artifactId: A, version: 'original' }, { artifactId: 'cccccccccccc', version: 'original' }, { artifactId: A, taskId: 't3' }, { artifactId: A, taskId: 't4' }, { artifactId: A, taskId: 'none' }),
  ...changed('local_artifacts_move_refusal', { taskId: 't1' }, { taskId: '#2' }, { taskId: 'none' }, { taskId: 'not_an_id' }),
];

const notes = (params: Values, changes?: World): Step => ['artifact_notes', { artifactId: A, notes: ' Make it blue ', ...params }, changes];
const noteSteps: Step[] = [
  notes({}), notes({}, by('unset')), notes({}, by('drawer')), notes({}, by('task_agent')), notes({ version: 1 }, { relay: 'starting' }), notes({ version: 3 }), notes({ version: '1' }), notes({ version: null }), notes({ notes: ' ' }), notes({ notes: 5 }), notes({ notes: 'x'.repeat(4001) }), notes({ notes: '\u{1F600}'.repeat(2000) }), notes({ artifactId: 'nope' }), notes({ artifactId: 'ffffffffffff' }),
  notes({ taskId: 't2' }), notes({ taskId: 't2', forEvaluation: true }), notes({ taskId: 't2', forEvaluation: 'true' }), notes({}, { relay: { refused: 'The Design agent is off.' } }), notes({}, { relay: { failed: 'It broke.' } }),
  notes({}, { relay: 'sent', ...by('outside', { callerTaskId: null }) }), notes({ taskId: 't1' }), notes({ taskId: 't1', forEvaluation: true }), notes({ taskId: '#99', forEvaluation: true }), notes({ taskId: 't1', forEvaluation: true }, by('outside', { callerTaskId: null, callerSessionId: null })),
];

const pane = (values: Values = {}, width = 1440): World => ({ original: { name: 'My board', kind: 'web', url: 'http://localhost:5173/', captured: true, files: [{ path: 'index.html', text: '<h1>Pane</h1>' }, { path: 'canvas.json', text: manifest(board('index.html', 'My board', { width })) }], ...values } });
const taken = (params: Values = {}, changes?: World): Step => ['artifact_original', params, changes];
const originalSteps: Step[] = [
  taken(), taken({ path: '/src/pic.png', artifactId: A }), taken({ path: '/src/page.html' }), taken({ path: '/src/none.png' }), taken({ path: '/src/pic.png' }), taken({ path: 'C:\\src\\Big Shot.JPEG' }), taken({ path: '/src/pic.png', name: ' Settings  now ' }), taken({ path: '/src/pic.png', name: 'x'.repeat(41) }), taken({ path: `/src/${'long '.repeat(9)}.png` }), taken({ path: '/src/.png' }),
  taken({}, pane()), taken({ taskId: 't2' }), taken({ taskId: 'none' }), taken({}, pane({ name: 'x'.repeat(50) })), taken({ name: 'Short' }), taken({ artifactId: ' ' }, pane({ provisional: true, kind: 'claude' })),
];
const intoSteps: Step[] = [
  taken({ artifactId: 'nope' }, pane()), taken({ artifactId: A }), taken({ artifactId: A }), taken({ artifactId: A, name: ' The Settings, again! ' }), taken({ artifactId: A, name: '\u65e5\u672c' }), taken({ artifactId: A, name: 'SCREEN' }), taken({ artifactId: A, name: `${'ab '.repeat(19)}cde fgh` }), taken({ artifactId: A, name: `${'ab-'.repeat(20)}-x` }),
  taken({ artifactId: A }, pane({ name: `${'word '.repeat(30)}` })), taken({ artifactId: A, name: 'Fresh' }, pane({ files: [{ path: 'index.html', text: 'x' }] })), taken({ artifactId: B, taskId: 't2', name: 'Other' }, pane()),
];

const page = (url = 'http://localhost:5173/board?x=1', values: Values = {}): World => ({ kit: { url, sheets: ['.a{color:red}', '.b{}'], page: '<main>Page</main>', fragments: ['<button>Go</button>', null], assets: { 'font.woff2': 'font' }, ...values } } as World);
const COMMIT = 'abcdef0123456789abcdef0123456789abcdef01';
const served = (values: Values = {}) => ({ url: 'http://localhost:5173/', port: 5173, buildKey: 'abcdef0', commit: COMMIT, dirty: false, startedAt: '2026-12-24T09:03:07.000Z', state: 'ready', ...values });
const kit = (params: Values = {}, changes?: World): Step => ['artifact_kit', params, changes];
const PICKS = [{ name: 'go', selector: 'button' }, { name: 'gone', selector: '.--none' }];
const kitSteps: Step[] = [
  kit(), kit({}, { serves: true }), kit({}, { kit: { detail: 'The page did not load.' } }), kit({}, { serves: false }), kit({}, { served: { t1: served({ state: 'starting' }) } }), ...[{ exitCode: 1, outputTail: 'npm error\nlast line ', afterReady: false }, { exitCode: null, outputTail: '', afterReady: true }, undefined].map((failure) => kit({}, { serves: true, served: { t1: served({ state: 'failed', buildKey: '', commit: '', failure }) } })), kit({ taskId: 'none' }),
  kit({ picks: Array.from({ length: 21 }, (_, index) => ({ name: `p${index}`, selector: 'a' })) }, page()), kit({ picks: Array.from({ length: 13 }, (_, index) => ({ name: `p${index}`, selector: 'a' })) }), ...['../x', 'con', 'Card', 'a b', '', '-a', 'x'.repeat(49)].map((name) => kit({ picks: [{ name, selector: 'a' }] })),
  kit({ picks: PICKS }), kit({ picks: [null, 'x', { name: 'go' }, { selector: 'a' }, [], { name: 'late', selector: 'a', more: 1 }] }, page('http://localhost:5173/settings', { fragments: ['<i>Late</i>'], sheets: ['.b{}', '.c{}'], assets: { 'font.woff2': 'other', 'two.png': '2' } })), kit({ picks: 'all' }, page('about:blank')), kit({}, page('not a url')),
];
const servedSteps: Step[] = [
  kit({ picks: PICKS }, { ...page(), serves: true, served: { t1: served() } }), kit({}, { served: { t2: served({ dirty: true, buildKey: 'abcdef0-12345678' }) } }), kit({}, { served: { t1: served({ url: 'http://localhost:9999/' }), t2: served({ state: 'failed' }) } }), kit({}, page('https://example.com/a.html#/deep/Route')),
  kit({}, { kit: { detail: '' }, served: {} }), kit({}, { ancestors: [COMMIT] }), kit({ taskId: 't2' }), kit({}, { served: { t1: served() }, ancestors: [] }), kit({ picks: PICKS }, { served: { t1: served({ state: 'starting' }) }, ...page() }),
];
const checkoutThere = { '/a/file': 'x', '/a/.kangentic/worktrees/2/file': 'x' };

const picture = (params: Values, changes?: World): Step => ['artifact_picture', params, changes];
const saved = (params: Values = {}, changes?: World) => picture({ artifactId: A, ...params }, changes);
const draft = (params: Values = {}, changes?: World) => picture({ path: '/src/two', ...params }, changes);
const TWO = under('/src/two', { 'canvas.json': manifest(board('a.html', 'First'), board('b.html', 'Second "it"', { width: 500 })), 'a.html': SHEET, 'b.html': '<h1>B</h1>', 'parts/header.html': '<header>', 'z.htm': 'z', 'pic.png': 'png' });
const CAPTURES: World = { captures: { location: 'local' } };
const badPictures = [
  { selector: '.a', crop: {} }, { crop: 5 }, { crop: { x: 0, y: 0, width: 5 } }, { crop: { x: -1, y: 0, width: 5, height: 5 } }, { crop: { x: 0, y: 0, width: 0, height: 5 } }, { crop: { x: '0', y: 0, width: 1, height: 5 } }, { width: 500 }, { board: 1.5 }, { board: -1 }, { board: '1' }, { file: 'a.html', board: 0 }, { file: '../a.html' }, { file: 'a.css' }, { file: 'nul.html' }, { file: 'a.html', width: 239 }, { file: 'a.html', width: 3841 }, { file: 'a.html', width: '500' }, { file: 'a.html', width: 300.5 },
  { steps: [] }, { steps: 'x' }, { steps: [{ wait: 5 }] }, { steps: [{ click: 'a', wait: 1 }] }, { steps: [{ hover: 'a' }] },
];
const STEPS = [{ click: ' .go ' }, { wait: 200 }, { wheel: { deltaY: 40 } }, { wheel: { selector: '.list', deltaX: 1.5, shiftKey: true } }, { picture: ' After ' }, { picture: 'Later' }];
const FRAMES = [{ label: 'After', width: 300, height: 200 }, { label: 'Later', width: 320, height: 200 }];
const askSteps: Step[] = [
  saved(), saved({}, CAPTURES), ...badPictures.map((params) => saved(params)), picture({}), picture({ artifactId: '' }), picture({ artifactId: null, path: ' ' }), picture({ artifactId: 5 }), draft({ artifactId: A }), draft({ version: 1 }), saved({ taskId: 'none' }), saved({ artifactId: 'nope' }), saved({ version: 9 }), saved({ board: 9 }), saved({ file: 'none.html' }),
];
const drawnSteps: Step[] = [
  saved({ board: 1 }), saved({ version: 1 }), saved({ selector: ' .go ' }), saved({ crop: { x: 1.5, y: 0, width: 20, height: 30.25 } }), saved({ artifactId: B }), saved({ artifactId: B, board: 1 }), saved({ artifactId: 'cccccccccccc' }), saved({ artifactId: 'dddddddddddd', board: 1 }), saved({ artifactId: 'eeeeeeeeeeee', version: 'original' }), saved({ artifactId: 'ffffffffffff' }),
  saved({}, { picture: null }), saved({ selector: '%' }, { picture: { width: 1, height: 1, fails: { selector: 'invalid' } } }), saved({ selector: '.x' }, { picture: { width: 1, height: 1, fails: { selector: 'missing' } } }), saved({ steps: STEPS }, { picture: { width: 1, height: 1, fails: { step: 2, reason: 'left_board' } } }), saved({}, { picture: { width: 1, height: 1, fails: { capture: 'UnknownVizError' } } }), saved({}, { picture: { width: 1, height: 1, fails: { other: 'It broke.' } } }),
  saved({}, { picture: { width: 1280, height: 900, shown: { base64: 'c21hbGw=', mimeType: 'image/jpeg', width: 640, height: 450 }, failedFrames: ['frames/a.html'] } }), saved({}, { picture: { width: 1280, height: 900, shown: null, failedFrames: ['a', 'b', 'c', 'd', 'e'] } }), saved({}, { picture: { width: 1280, height: 900, failedFrames: ['a', 'b', 'c', 'd', 'e', 'f', 'g'] }, captures: { location: 'host', local: 'C:\\captures\\1.png' } }), saved({}, { captures: { location: 'local', fails: 'No folder.' } }),
  saved({}, { picture: { width: 100, height: 50 }, ...CAPTURES, ...by('task_agent') }), saved({}, by('outside')), saved({}, by('drawer')), saved({ steps: STEPS }, { picture: { width: 300, height: 200, frames: FRAMES, failedFrames: ['x'] } }), saved({ steps: [{ picture: 'One' }], selector: '.a' }, { picture: { width: 300, height: 200, frames: [FRAMES[0]], shown: null } }), saved({ steps: STEPS, crop: { x: 0, y: 0, width: 5, height: 5 } }, { ...by('task_agent'), picture: { width: 300, height: 200, frames: FRAMES }, captures: { location: 'host', local: 'C:\\captures\\1.png' } }),
];
const LATE_FRAMES = [FRAMES[0], { ...FRAMES[1], lateMs: 300 }];
const lateSteps: Step[] = [saved({ steps: STEPS }, { picture: { width: 300, height: 200, frames: LATE_FRAMES } }), saved({ steps: STEPS }, { ...by('task_agent'), picture: { width: 300, height: 200, frames: LATE_FRAMES, failedFrames: ['x'] } })];
const seenDraft = (...reads: string[]): World => ({ picture: { width: 100, height: 50, reads } });
const draftSteps: Step[] = [
  draft({}, { ...CAPTURES, ...by(undefined, { callerTaskId: null }), ...seenDraft('canvas.json', 'a.html', 'b.html', 'kangentic-canvas.css', 'none.html') }), draft({ board: 1, selector: '.x' }), draft({ board: 2 }), draft({ file: 'b.html' }), draft({ file: 'b.html', width: 700 }), draft({ file: 'parts/header.html' }), draft({ file: 'none.html' }), draft({ path: '/src/loose' }), draft({ path: '/src/loose', file: 'a.html', steps: STEPS }), draft({ path: '/src/loose', file: 'q.html' }), draft({ path: '/src/css', file: 'q.html' }), draft({ path: '/src/css' }),
  draft({ path: '/src/page.html' }, seenDraft('index.html', 'canvas.json')), draft({ path: '/src/page.html', board: 1 }), draft({ path: '/src/gone' }), draft({ path: '/src/missing' }), draft({ path: '/src/notes.md' }), draft({}, { picture: { width: 1, height: 1, fails: { selector: 'missing' } } }), draft({}, { picture: null }),
  saved({ file: 'copy.html' }, { ...by(), ...seenDraft('canvas.json', 'copy.html', 'none.html') }), saved({ file: 'copy.html', width: 640, steps: STEPS }), saved({ artifactId: B, file: 'index.html' }),
];
const LARGE = 26 * 1024 * 1024;
const LARGE_FILES: World['disk'] = { ...under('/src/large', { 'index.html': 'page' }), '/src/large/film.mp4': { text: 'film', times: LARGE / 4, end: '' }, '/src/large/long.mp4': { text: 'x'.repeat(1024), times: 81 * 1024, end: '' } };

const onHost = (answers: string[][], hostFiles: World['host'] & object = { listening: [] }): World => ({ host: { ...hostFiles, listening: [], answers } });
const LISTED = ['file:canvas.json', 'file:a.html', 'ok'];
const HOST_FILES = { listening: [], files: { '/home/dev/plan/canvas.json': manifest(board('a.html', 'First')), '/home/dev/plan/a.html': '<h1>Host</h1>' } };
const hostSteps: Step[] = [
  ['artifact_list', {}, { host: null }], save({ path: '/home/dev/plan', name: 'Plan' }), draft({ path: '/home/dev/plan' }, CAPTURES), kit({}, { serves: true }), ['local_artifacts_move_refusal', { taskId: 't1' }], ['artifact_list', {}, onHost([['missing']])], ['artifact_list', {}, onHost([['refused', 'ok']])], ['artifact_list', {}, onHost([['error:cd']])],
  save({ path: '/home/dev/plan', name: 'Plan' }, onHost([['refused']])), save({ path: '/home/dev/plan', name: 'Plan' }, onHost([['missing']])), save({ path: '/home/dev/plan', name: 'Plan' }, onHost([['file:../x', 'ok']])), save({ path: '/home/dev/plan', name: 'Plan' }, onHost([['toomany', 'ok']])), save({ path: '/home/dev/plan', name: 'Plan' }, onHost([[]])),
  draft({ path: '/home/dev/plan' }, { ...onHost([LISTED], HOST_FILES), ...seenDraft('a.html', 'canvas.json') }), draft({ path: '/home/dev/plan', file: 'a.html' }, onHost([LISTED], HOST_FILES)),
  // A move asks for the artifacts of a task: the host says no, and the link is down.
  ['local_artifacts_move_refusal', { taskId: 't1' }, onHost([['refused', 'ok']])], ['local_artifacts_move_refusal', { taskId: 't1' }, onHost([['error:cd']])],
  // A board of a draft whose file cannot be read.
  draft({ path: '/home/dev/plan' }, { ...onHost([LISTED], { listening: [], files: { ...HOST_FILES.files, '/home/dev/plan/a.html': { error: 'The link is down.' } } }), ...seenDraft('a.html') }),
];

export const artifacts = {
  'artifacts-save': scenarios([
    [{ ...WORLD, disk: PLAN }, saveSteps], [{ ...WORLD, disk: PLAN }, turnSteps], [{ ...WORLD, disk: PLAN }, viewSteps], [{ ...WORLD, disk: PAGES }, pageSteps], [{ ...WORLD, disk: PLAN }, [noIndex, plan(), again()]], [{ ...WORLD, disk: { ...PLAN, ...held(A, { versions: [version(1, { savedInLane: PLANNING })], ...NOTED }, { v1: { 'index.html': 'x' } }) } }, laneSteps],
    [{ ...WORLD, disk: { ...PLAN, ...PAGES, ...held(A, {}, { v1: { 'index.html': 'x' } }) } }, roleSteps], [{ ...WORLD, rows: { a: [...TASKS, `DELETE FROM swimlanes WHERE id = '${CODE_REVIEW}'`] }, disk: { ...PLAN, ...Object.assign({}, ...Array.from({ length: 50 }, (_, index) => held(`h${String(index).padStart(11, '0')}`, {}))) as Record<string, string> } }, [plan()]],
    [{ ...WORLD, disk: PLAN, noWrite: 'a.html' }, [plan()]],
  ]),
  'artifacts-read': scenarios([[{ ...WORLD, disk: HELD }, readSteps]]),
  'artifacts-change': scenarios([[{ ...WORLD, disk: VERSIONS }, changeSteps], [{ ...WORLD, disk: VERSIONS }, openSteps]]),
  'artifacts-notes': scenarios([[{ ...WORLD, disk: { ...HELD, ...held(A, {}, {}, 't2') } }, noteSteps]]),
  'artifacts-original': scenarios([[{ ...WORLD, disk: { ...PAGES, 'C:/src/Big Shot.JPEG': 'jpeg', [`/src/${'long '.repeat(9)}.png`]: 'png', '/src/.png': 'png' } }, originalSteps], [{ ...WORLD, disk: { ...held(A, { name: 'Board' }), ...held(B, {}, {}, 't2') } }, intoSteps], [{ ...WORLD, disk: { ...PAGES, ...held(A, {}) }, noWrite: 'kangentic-canvas.css' }, [taken({ path: '/src/pic.png' }), taken({ artifactId: A }, pane())]]]),
  'artifacts-kit': scenarios([[WORLD, kitSteps], [{ ...WORLD, disk: checkoutThere }, servedSteps]]),
  'artifacts-remote': scenarios([[{ ...WORLD, remote: REMOTE as World['remote'] }, hostSteps]]),
};
/** Recorded below `newer/`: a failed picture is a warning with its cause, and a late one says so. */
export const pictures = {
  'artifacts-picture': scenarios([[{ ...WORLD, disk: HELD }, askSteps], [{ ...WORLD, disk: HELD, ...CAPTURES }, [...drawnSteps, ...lateSteps]], [{ ...WORLD, disk: { ...HELD, ...PAGES, ...TWO, '/src/css/q.css': 'a' } }, draftSteps], [{ ...WORLD, ...CAPTURES, disk: LARGE_FILES }, [draft({ path: '/src/large' }, seenDraft('film.mp4', 'long.mp4'))]]]),
};
export { A as ARTIFACT, by, files, held, TASKS, version };

