/**
 * Artifacts for board-both.mjs. `artifact-tools` asks each `kangentic_artifact_*` tool the same in both apps, as a session
 * outside the task does, for no agent runs here. `artifacts` is what a person does in the Artifacts view, on what those
 * tools saved: the view, its notes and versions, and the page of the viewer. Its safety rules are in `artifact-safety.mjs`.
 */
import fs from 'node:fs';
import path from 'node:path';
import { sleep } from '../../port-bench/cdp.mjs';
import { callTools } from './agent.mjs';
import { asked as askedSite, SITE, serve } from './site.mjs';

export const TITLE = 'Draws';
export const test = (id) => `[data-testid="${id}"]`;
export const PNG = 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==';

const board = (color, words, more = '') => `<!doctype html><html><head><title>${words}</title><style>body{margin:0;background:${color};font:20px Arial}
.box{width:300px;height:200px;background:#fff;margin:40px}</style></head><body><h1>${words}</h1><div class="box" id="one"></div>
<div style="height:500px"></div>${more}</body></html>`;

/** Beside the project, because the port's program for development reads no file outside its test folder. */
export const at = (run, ...parts) => path.join(path.dirname(run.project), 'drawn', ...parts);
export function write(run, name, content) {
  const file = at(run, name);
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.writeFileSync(file, content);
  return file;
}

export function writeAll(run) {
  write(run, 'page.html', board('#1a7f37', 'A page'));
  write(run, 'page 2.html', board('#0969da', 'A page, changed'));
  write(run, 'canvas/canvas.json', JSON.stringify({ boards: [
    { file: 'boards/pricing.html', title: 'Pricing', width: 800, options: [{ label: 'A1 Tabs' }, { label: 'A2 Cards', recommended: true }] },
    { file: 'boards/shape.html', title: 'One or several', width: 600, fidelity: 'wireframe' },
    { file: 'boards/moves.html', title: 'It moves', width: 500 },
  ] }));
  write(run, 'canvas/boards/pricing.html', board('#ffffff', 'Pricing', '<link rel="stylesheet" href="../kangentic-canvas.css">'));
  write(run, 'canvas/boards/shape.html', board('#ddf4ff', 'Shape'));
  write(run, 'canvas/boards/moves.html', board('#fff8c5', 'Moves', '<button id="go" onclick="document.body.style.background=\'#cf222e\'">Go</button>'));
  write(run, 'loose/one.html', board('#8250df', 'Loose'));
  write(run, 'broken/canvas.json', JSON.stringify({ boards: [{ file: 'nothing.html', title: 'Gone', width: 800 }] }));
  write(run, 'wrong/canvas.json', '{ "boards": 3 }');
  write(run, 'fidelity/canvas.json', JSON.stringify({ boards: [{ file: 'a.html', title: 'A', width: 800, fidelity: 'sketch' }] }));
  write(run, 'fidelity/a.html', 'a');
  write(run, 'one.png', Buffer.from(PNG, 'base64'));
  write(run, 'notes.md', '# Notes\n\n- one\n- **two**\n\n<script>alert(1)</script>\n');
  write(run, 'table.csv', 'name,count\n"a, b",1\nc,2\n');
  write(run, 'data.json', '{"a":[1,2,{"b":null}]}');
  write(run, 'thing.bin', Buffer.from([0, 1, 2, 3, 255]));
  write(run, 'book.ipynb', JSON.stringify({ nbformat: 4, nbformat_minor: 5, metadata: {}, cells: [
    { cell_type: 'markdown', source: ['# Head'], metadata: {} },
    { cell_type: 'code', source: ['1 + 1'], metadata: {}, execution_count: 3, outputs: [{ output_type: 'execute_result', data: { 'text/plain': ['2'] }, metadata: {}, execution_count: 3 }] }] }));
}

const idOf = (name) => (kept, text) => { kept[name] = /\b(?=[a-z0-9]*\d)(?=[a-z0-9]*[a-z])[a-z0-9]{12}\b/.exec(text)?.[0] ?? kept[name]; };
export const save = (name, file, more = {}, keep = undefined) => [name, 'kangentic_artifact_save', (kept, run) => ({ path: at(run, file), taskId: '1', ...(typeof more === 'function' ? more(kept) : more) }), keep];
const tool = (name, what, more = {}, keep = undefined) => [name, `kangentic_artifact_${what}`, (kept, run) => ({ taskId: '1', ...(typeof more === 'function' ? more(kept, run) : more) }), keep];
const asked = (calls) => async (hand, run) => {
  const answers = await callTools(run, calls);
  await sleep(1500);
  return { answers };
};

/** The task the artifacts are of, in a column that would run an agent. */
export const START = [
  ['a task that draws', async (hand, run) => {
    writeAll(run);
    await hand.createTask(TITLE);
    await hand.dragTo(TITLE, 'Planning');
    await hand.inColumn(TITLE, 'Planning');
  }],
];

export const SAVED = [
  save('a page', 'page.html', { name: 'The page' }, idOf('page')),
  save('a canvas', 'canvas', { name: 'The canvas' }, idOf('canvas')),
];

export const ARTIFACT_TOOLS = [
  ...START,
  ['nothing yet', asked([tool('list', 'list'), tool('list of a task that is not there', 'list', { taskId: '99' }), tool('list of no task', 'list', { taskId: undefined })])],
  ['save', asked([
    ...SAVED,
    save('no name', 'page.html'),
    save('a name that is too long', 'page.html', { name: 'x'.repeat(41) }),
    save('a file that is not there', 'none.html', { name: 'Gone' }),
    ['a path that is not whole', 'kangentic_artifact_save', { path: 'page.html', name: 'Short', taskId: '1' }],
    save('a folder of loose files', 'loose', { name: 'Loose' }),
    save('a board that is not there', 'broken', { name: 'Broken' }),
    save('a list that is none', 'wrong', { name: 'Wrong' }),
    save('a fidelity that is none', 'fidelity', { name: 'Fidelity' }),
    save('an artifact that is not there', 'page.html', { artifactId: 'abcdef123456' }),
    save('for no task', 'page.html', { name: 'Nobody', taskId: undefined }),
  ])],
  ['save files of other kinds', asked([['one.png', 'A picture'], ['notes.md', 'Some notes'], ['table.csv', 'A table'], ['data.json', 'Some data'], ['book.ipynb', 'A notebook'], ['thing.bin', 'Anything']]
    .map(([file, name]) => save(file, file, { name }, idOf(file))))],
  ['save again', asked([
    save('the page, changed', 'page 2.html', (kept) => ({ artifactId: kept.page })),
    save('the same once more', 'page 2.html', (kept) => ({ artifactId: kept.page })),
    save('with a new name', 'page.html', (kept) => ({ artifactId: kept.page, name: 'The first page' })),
    tool('list', 'list'),
  ])],
  ['read', asked([
    tool('the newest', 'read', (kept) => ({ artifactId: kept.page })),
    tool('the first', 'read', (kept) => ({ artifactId: kept.page, version: 1 })),
    tool('one that is not there', 'read', (kept) => ({ artifactId: kept.page, version: 9 })),
    tool('its Original', 'read', (kept) => ({ artifactId: kept.page, version: 'original' })),
    tool('a canvas', 'read', (kept) => ({ artifactId: kept.canvas })),
    tool('a file', 'read', (kept) => ({ artifactId: kept['notes.md'] })),
    tool('no artifact', 'read', { artifactId: 'abcdef123456' }),
  ])],
  ['picture of what is saved', asked([
    tool('the page', 'picture', (kept) => ({ artifactId: kept.page })),
    tool('its first version', 'picture', (kept) => ({ artifactId: kept.page, version: 1 })),
    tool('the second board', 'picture', (kept) => ({ artifactId: kept.canvas, board: 1 })),
    tool('a board that is not there', 'picture', (kept) => ({ artifactId: kept.canvas, board: 7 })),
    tool('an element', 'picture', (kept) => ({ artifactId: kept.canvas, selector: '#one' })),
    tool('an element that is not there', 'picture', (kept) => ({ artifactId: kept.canvas, selector: '#none' })),
    tool('no selector', 'picture', (kept) => ({ artifactId: kept.canvas, selector: '>>' })),
    tool('a part', 'picture', (kept) => ({ artifactId: kept.canvas, crop: { x: 20, y: 60, width: 200, height: 120 } })),
    tool('a part and an element', 'picture', (kept) => ({ artifactId: kept.canvas, selector: '#one', crop: { x: 0, y: 0, width: 10, height: 10 } })),
    tool('a file that is no page', 'picture', (kept) => ({ artifactId: kept['thing.bin'] })),
    tool('a picture', 'picture', (kept) => ({ artifactId: kept['one.png'] })),
    tool('nothing named', 'picture', {}),
  ])],
  ['picture of what is not saved', asked([
    tool('a page', 'picture', (kept, run) => ({ path: at(run, 'page.html') })),
    tool('one file of a folder', 'picture', (kept, run) => ({ path: at(run, 'loose'), file: 'one.html', width: 400 })),
    tool('a folder with no list', 'picture', (kept, run) => ({ path: at(run, 'loose') })),
    tool('a width that is too small', 'picture', (kept, run) => ({ path: at(run, 'loose'), file: 'one.html', width: 100 })),
    tool('steps', 'picture', (kept, run) => ({ path: at(run, 'canvas'), board: 2, steps: [{ picture: 'before' }, { click: '#go' }, { wait: 200 }, { picture: 'after' }] })),
    tool('a step that finds nothing', 'picture', (kept, run) => ({ path: at(run, 'canvas'), board: 2, steps: [{ click: '#none' }, { picture: 'x' }] })),
    tool('a step of no kind', 'picture', (kept, run) => ({ path: at(run, 'canvas'), board: 2, steps: [{ jump: 1 }] })),
    tool('a wait that is too long', 'picture', (kept, run) => ({ path: at(run, 'canvas'), board: 2, steps: [{ wait: 9000 }, { picture: 'x' }] })),
  ])],
  ['an Original', asked([
    tool('of a picture', 'original', (kept, run) => ({ path: at(run, 'one.png'), name: 'The app now' }), idOf('original')),
    tool('of a file that is no picture', 'original', (kept, run) => ({ path: at(run, 'notes.md'), name: 'No picture' })),
    tool('of a browser that is not open', 'original', { name: 'No browser' }),
    tool('with a path and an artifact', 'original', (kept, run) => ({ path: at(run, 'one.png'), artifactId: kept.page })),
    tool('read it', 'read', (kept) => ({ artifactId: kept.original, version: 'original' })),
    tool('the kit with no page', 'kit'),
    tool('the kit with a name that is none', 'kit', { fragments: { 'Not a name': 'body' } }),
  ])],
  ['rename', asked([
    tool('a name', 'rename', (kept) => ({ artifactId: kept.canvas, name: 'Renamed canvas' })),
    tool('no name', 'rename', (kept) => ({ artifactId: kept.canvas, name: ' ' })),
    tool('too long', 'rename', (kept) => ({ artifactId: kept.canvas, name: 'y'.repeat(41) })),
    tool('no artifact', 'rename', { artifactId: 'abcdef123456', name: 'Gone' }),
  ])],
  ['open', asked([
    tool('the canvas', 'open', (kept) => ({ artifactId: kept.canvas })),
    tool('a version', 'open', (kept) => ({ artifactId: kept.page, version: 1 })),
    tool('a version that is not there', 'open', (kept) => ({ artifactId: kept.page, version: 9 })),
  ])],
  ['the notes and the guide', asked([
    tool('notes from outside', 'notes', (kept) => ({ artifactId: kept.canvas, notes: 'A2, please' })),
    tool('notes of no task', 'notes', (kept) => ({ artifactId: kept.canvas, notes: 'A2, please', taskId: undefined })),
    ['read the guide', 'kangentic_design_guide', { action: 'read' }],
    ['add a rule from outside', 'kangentic_design_guide', { action: 'add', rule: 'Use blue.', summary: 'Blue' }],
    ['a rule with no text', 'kangentic_design_guide', { action: 'add' }],
  ])],
  ['delete', asked([
    tool('one version', 'delete', (kept) => ({ artifactId: kept.page, version: 1 })),
    tool('it again', 'delete', (kept) => ({ artifactId: kept.page, version: 1 })),
    tool('both ways at once', 'delete', (kept) => ({ artifactId: kept.page, version: 2, olderThan: 2 })),
    tool('the versions before', 'delete', (kept) => ({ artifactId: kept.page, olderThan: 3 })),
    tool('the only version', 'delete', (kept) => ({ artifactId: kept['notes.md'], version: 1 })),
    tool('all of it', 'delete', (kept) => ({ artifactId: kept['notes.md'] })),
    tool('what is gone', 'delete', (kept) => ({ artifactId: kept['notes.md'] })),
    tool('list', 'list'),
  ])],
];

export const press = (id, options) => async (hand) => { await hand.press(test(id), options); await sleep(1200); };
const key = (combo) => async (hand) => { await hand.key(combo); await sleep(900); };

/** Presses the first element of the kind that holds these words, wherever it stands. */
export async function pressWith(hand, selector, words) {
  const place = await hand.page.waitFor(({ wanted, held }) => {
    const element = [...document.querySelectorAll(wanted)].find((one) => one.getClientRects().length > 0 && one.innerText.includes(held));
    if (!element) return null;
    element.scrollIntoView({ block: 'nearest', behavior: 'instant' });
    const { x, y, width, height } = element.getBoundingClientRect();
    return { x: x + width / 2, y: y + height / 2 };
  }, { wanted: selector, held: words }, { what: `${selector} with ${words}` });
  await hand.page.click(place);
}
const openCard = (words) => async (hand) => { await pressWith(hand, test('artifacts-view-card'), words); await sleep(2500); };
const pickVersion = (words) => async (hand) => {
  await pressWith(hand, `${test('artifact-version-row')} [role="menuitem"], ${test('artifact-version-original')}`, words);
  await sleep(2000);
};

export const ARTIFACTS = [
  ...START,
  ['its artifacts', asked([...SAVED,
    save('the page, changed', 'page 2.html', (kept) => ({ artifactId: kept.page })),
    save('some notes', 'notes.md', { name: 'Some notes' })])],
  ['the menu of the chip on its card', async (hand) => { await hand.press(`${await hand.cardSelector(TITLE)} button[aria-haspopup], ${await hand.cardSelector(TITLE)} [data-testid*="artifact"]`); await sleep(800); }],
  ['the canvas, from that menu', async (hand) => {
    await pressWith(hand, '[role="menu"] [role="menuitem"]', 'The canvas');
    await hand.there(test('artifacts-view'));
    await sleep(3000);
  }],
  ['the first words about the view, put away', async (hand) => {
    if (await hand.has(test('artifacts-intro-dismiss'))) await hand.press(test('artifacts-intro-dismiss'));
    await sleep(500);
  }],
  ['100%', press('artifact-zoom-percent')],
  ['Fit view', press('artifact-fit-view')],
  ['Fit width', press('artifact-fit-width')],
  ['the menu of its name', press('artifacts-view-name')],
  ['Escape closes the menu', key('Escape')],
  // No agent runs here, so the row for a message says so. What a note does is in the specs and in the container.
  ['the way to the setting of the agent', press('artifact-choose-agent')],
  ['Escape closes the settings', key('Escape')],
  ['back to all', press('artifacts-view-back')],
  ['the page', openCard('The page')],
  ['its versions', press('artifact-version-chip')],
  ['the first of them', pickVersion('v1')],
  ['its versions again', press('artifact-version-chip')],
  ['a delete asks first', async (hand) => { await hand.press(test('artifact-version-delete')); await sleep(800); }],
  ['Escape keeps it', key('Escape')],
  ['Escape closes the versions', key('Escape')],
  ['back again', press('artifacts-view-back')],
  ['a new canvas', press('artifacts-view-new-canvas')],
  ['back from the new canvas', press('artifacts-view-back')],
  ['a file dropped on the view', async (hand) => {
    await hand.giveFiles(test('artifacts-view'), 'drop', [{ name: 'dropped.png', type: 'image/png', base64: PNG }]);
    await sleep(3000);
  }],
  ['the view closed with its key', key('Mod+Shift+O')],
  ['and opened with it', key('Mod+Shift+O')],
];

/** Presses the card of a link, waits until its copy has come or was refused, and says what shows then. */
export const openLink = (address) => async (hand) => {
  await hand.press(`${test('artifacts-view-link-card')}[data-artifact-url="${address}"], ${test('artifacts-view-card')}[data-artifact-url="${address}"]`);
  await hand.page.waitFor(() => !document.querySelector('[data-testid="artifact-link-spinner"], [data-testid="artifact-live-link-loading"], [data-testid="artifacts-view-link-card-busy"]'), undefined,
    { timeoutMs: 45_000, what: 'the link' });
  await sleep(2500);
  return { answers: { shows: await showing(hand) } };
};
const showing = (hand) => hand.page.evaluate(() => ['artifact-live-link', 'artifact-link-failure', 'artifact-viewer-frame', 'artifacts-view-overview']
  .filter((id) => [...document.querySelectorAll(`[data-testid="${id}"]`)].some((one) => one.getClientRects().length > 0)));
const leave = async (hand) => { await hand.key('Escape'); await sleep(3500); return { answers: { shows: await showing(hand) } }; };

/** What the view does with a link: a copy of the page, its live page when there is none to take, and a sign-in on the way. */
export const LINKS = [
  ...START,
  ['links by an agent', async (hand, run) => {
    await serve();
    return { answers: await callTools(run, [['add', 'kangentic_update_task', { taskId: '1', addArtifacts: [
      { url: `${SITE}/report`, name: 'The report' }, { url: `${SITE}/broken` }, { url: `${SITE}/members`, name: 'Members' }, { url: `${SITE}/own-lock`, name: 'Own lock' },
      { url: 'http://127.0.0.1:1/', name: 'Nobody there' }, { url: 'https://www.figma.com/design/abc123DEF456/Checkout-flow?node-id=1-2' },
    ] }], ['none that is a link', 'kangentic_update_task', { taskId: '1', addArtifacts: [{ url: 'ftp://nothing' }] }],
    ['the picture of the report', 'kangentic_artifact_list', { taskId: '1' }]]) };
  }],
  ['the menu on the card', async (hand) => { await hand.press(`${await hand.cardSelector(TITLE)} button[aria-haspopup], ${await hand.cardSelector(TITLE)} [data-testid*="artifact"]`); await sleep(800); }],
  ['Edit artifacts', async (hand) => { await pressWith(hand, '[role="menu"] [role="menuitem"]', 'Edit artifacts'); await hand.there(test('artifacts-view')); await sleep(1500); }],
  ['the first words about the view, put away', async (hand) => {
    if (await hand.has(test('artifacts-intro-dismiss'))) await hand.press(test('artifacts-intro-dismiss'));
    await sleep(500);
  }],
  ['a page is copied', openLink(`${SITE}/report`)],
  ['back from it', press('artifacts-view-back')],
  ['a site that is ill shows live', async (hand) => {
    askedSite.length = 0;
    const { answers } = await openLink(`${SITE}/broken`)(hand);
    return { answers: { ...answers, size: askedSite.filter((one) => one.includes('/size')) } };
  }],
  ['Escape leaves it', leave],
  ['a page behind a sign-in', openLink(`${SITE}/members`)],
  ['once signed in, it is copied', async (hand) => { await sleep(6000); return leave(hand); }],
  ['back from that', async (hand) => { if (await hand.has(test('artifacts-view-back'))) await hand.press(test('artifacts-view-back')); await sleep(1500); }],
  ['a page that asks for a word at its own address', openLink(`${SITE}/own-lock`)],
  ['back from the word', async (hand) => { if (await hand.has(test('artifacts-view-back'))) await hand.press(test('artifacts-view-back')); await sleep(1500); }],
  ['a link with nobody there', openLink('http://127.0.0.1:1/')],
  ['away from it', leave],
  ['what an agent reads of them', async (hand, run) => ({ answers: await callTools(run, [tool('list', 'list'), ['the task', 'kangentic_find_task', { displayId: 1 }]]) })],
  ['the sign-in when the app starts again', async (hand, run) => {
    await run.restart();
    await callTools(run, [['one more', 'kangentic_update_task', { taskId: '1', addArtifacts: [{ url: `${SITE}/members?again`, name: 'Again' }] }]]);
    const { hand: again } = run;
    if (!(await again.has(test('artifacts-view')))) await again.key('Mod+Shift+O');
    await again.there(test('artifacts-view'));
    await sleep(1500);
    if (await again.has(test('artifacts-view-back'))) await again.press(test('artifacts-view-back'));
    await sleep(1500);
    askedSite.length = 0;
    const said = await openLink(`${SITE}/members?again`)(again);
    return { answers: { ...said.answers, asked: [...new Set(askedSite)] } };
  }],
];
