/**
 * The phone link: pairing, what the relay can read, every verb with good and wrong input, the text of a terminal, the feeds,
 * the push messages, what a desktop changes about a phone that is connected, a phone that is still known after a restart,
 * and one phone with two desktops. The phone speaks the original's own protocol to both programs.
 */
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { sleep } from '../../port-bench/cdp.mjs';
import { openTerminal } from '../phone-terminal.mjs';
import { makeHome, makeProject, openOnce, openProject, startProgram } from '../program.mjs';
import { loadProtocol, makePhone, startPushService, startRelay, until } from '../relay.mjs';
import { calm, report, reportEnds, stored } from '../stored.mjs';

const PRELOAD = path.join(path.dirname(fileURLToPath(import.meta.url)), '..', 'original-outside.cjs');
const NOBODY = '00000000-0000-4000-8000-000000000000';
const PUSH_TOKEN = 'ExponentPushToken[box]';
/** What the scripted phone asks for as its own size. The mock agent draws its frame again at each size. */
const PHONE_SIZE = { cols: 60, rows: 20 };
const PHONE_NAME = 'Phone of the test';

/** What the page is told about phones, kept there until it is read. */
const listenInPage = () => {
  const { mobile, tasks } = window.electronAPI;
  const heard = { sas: [], confirmed: [], ended: [], streams: [], moves: [], changed: 0 };
  window.portToolsPhones = heard;
  mobile.onPairingSas((payload) => heard.sas.push(payload));
  mobile.onPairingConfirmed((payload) => heard.confirmed.push(payload));
  mobile.onPairingEnded((payload) => heard.ended.push(payload));
  mobile.onTerminalStreamsChanged((ids) => heard.streams.push(ids));
  mobile.onStateChanged(() => { heard.changed += 1; });
  // Only the board of the phone's own move reloads by it.
  tasks.onMovedByMobile((projectId) => heard.moves.push(projectId ?? null));
};

/** The kinds of values in it, by their names. A list has the shape of its first. */
function shapeOf(value) {
  if (Array.isArray(value)) return value.length > 0 ? [shapeOf(value[0])] : [];
  if (value === null || typeof value !== 'object') return value === null ? 'null' : typeof value;
  return Object.fromEntries(Object.entries(value).sort(([one], [other]) => one.localeCompare(other)).map(([name, item]) => [name, shapeOf(item)]));
}

/** Events by kind, each kind once with the last of its shape: how often one comes depends on the load of the computer. */
function feeds(events) {
  const last = new Map();
  for (const event of events) {
    const type = event.payload?.type ?? event.payload?.kind ?? event.payload?.change ?? '';
    last.set(`${event.kind} ${type}`, shapeOf(event.payload ?? event));
  }
  return Object.fromEntries([...last].sort(([one], [other]) => one.localeCompare(other)));
}

/** Asks `window.electronAPI.<group>.<method>` of a program. */
const askPage = (program, group, method, ...given) => program.page.evaluate(
  ([of, name, values]) => Promise.resolve(window.electronAPI[of][name](...values)).then((value) => ({ value: value ?? null }), (error) => ({ refused: error.message })),
  [group, method, given],
);

/** The same, for what cannot be refused here. */
async function getPage(program, group, method, ...given) {
  const { value, refused } = await askPage(program, group, method, ...given);
  if (refused) throw new Error(`${group}.${method}: ${refused}`);
  return value;
}

const turnLink = (program, enabled, relay) => program.page.evaluate(
  ([on, url]) => window.electronAPI.config.set({ mobileBridge: { enabled: on, relayMode: 'custom', relayUrl: url } }),
  [enabled, relay.url],
);

const registration = (protocol, key) => ({ action: 'register', expoPushToken: PUSH_TOKEN, pushKeyBase64: protocol.base64UrlEncode(key), platform: 'ios', acceptsClears: true });

/** Each notice that went out, opened with the key of the phone. A message that only takes notices back is left out. */
function opened(pushes, protocol, phone, key) {
  return pushes.messages.flatMap(({ body: { data, ...visible } }) => {
    const sealed = data?.[protocol.PUSH_ENVELOPE_DATA_KEY];
    if (!sealed) return [];
    // Which older notices one takes back with it depends on what was read by then.
    const { clears: _, ...notice } = protocol.openPushEnvelope(key, Buffer.from(phone.id, 'hex'), sealed);
    return [{ visible, notice }];
  });
}

/** A column with no agent, whose only automation is Notify me. */
async function makeShelf(program, projectId) {
  const shelf = await getPage(program, 'swimlanes', 'create', { name: 'Shelf', auto_spawn: false }, projectId);
  const row = { name: 'Tell me', type: 'notify', trigger: 'enter', enabled: true, config: { title: '{{title}} is on the shelf', body: 'Have a look.' }, final_line: null, text_match_source: 'agent', filter: null };
  await getPage(program, 'automations', 'replaceForColumn', shelf.id, [row], projectId);
  return shelf.id;
}

const moveTask = (program, projectId, taskId, targetSwimlaneId) => askPage(program, 'tasks', 'move', { taskId, targetSwimlaneId, targetPosition: 0 }, projectId);

/** Every line of the mock agent's frame at the phone's size. Only how often it drew one differs from run to run. */
const calmLines = (lines) => lines.map((line) => line.replace(/FRAME \d+/, 'FRAME <number>'));

/** The frame at the desktop's own size, which is another one in each program. The ruler is as wide as the agent thinks the terminal is. */
const frameOfAnySize = ({ cols, rows }, lines) => ({
  isWhole: lines[0].endsWith(`cols=${cols} rows=${rows}`) && lines[1].length === cols && lines[1].endsWith('#END'),
  below: lines.slice(2, 12).map((line) => line.replace(/width \d+$/, 'width <columns>')),
});

/** The phone opens the terminal again until the agent has drawn its frame there. A phone waits as long after each change of the size. */
async function openDrawn(phone, session, what, fits = () => true) {
  let seen = 'no terminal';
  const drawn = until('a frame of its size', async () => {
    await sleep(300);
    const terminal = await openTerminal(phone, session);
    if (!terminal) return undefined;
    const lines = await terminal.lines();
    seen = `${terminal.cols}x${terminal.rows} ${JSON.stringify(lines.filter(Boolean).slice(0, 3))}`;
    return fits(terminal) && lines[0].endsWith(`cols=${terminal.cols} rows=${terminal.rows}`) && lines[1].endsWith('#END') ? { terminal, lines } : undefined;
  });
  return drawn.catch((error) => { throw new Error(`${what}: ${error.message}. The phone has ${seen}`); });
}

const isPhoneSize = ({ cols, rows }) => cols === PHONE_SIZE.cols && rows === PHONE_SIZE.rows;
const resizeOf = (sessionId) => ({ sessionId, action: 'resize', dimensions: PHONE_SIZE });

/** The text of a terminal: at the desktop's size, at the phone's with what is typed there, and with the size given back. */
async function readTerminal(phone, session, said, ask) {
  const first = await openDrawn(phone, session, 'The first screen');
  said['terminal, the first screen'] = frameOfAnySize(first.terminal, first.lines);
  await ask('another size', 'interactive-terminal', resizeOf(session));
  const { terminal } = await openDrawn(phone, session, 'The size of the phone', isPhoneSize);
  await ask('typed', 'interactive-terminal', { sessionId: session, data: 'typed on the phone' });
  const shown = await until('what the phone typed on its screen', async () => {
    const lines = await terminal.lines();
    return lines.some((line) => line.includes('TOLD typed on the phone')) && lines;
  });
  said['terminal, at the size of the phone'] = calmLines(shown);
  // What the phone has by now is what it would get if it opened the terminal anew.
  const anew = await openTerminal(phone, session);
  said['terminal, opened anew'] = calmLines(await anew.lines());
  await ask('its size back', 'interactive-terminal', { sessionId: session, action: 'release-size' });
  const back = await openDrawn(phone, session, 'The size given back', (one) => !isPhoneSize(one));
  said['terminal, with its size back'] = frameOfAnySize(back.terminal, back.lines);
}

/** What the desktop changes about a phone while it is connected and looks at a terminal it holds. */
async function changeConnected({ program, mobile, devices, phone, protocol, said, relay }) {
  const session = await until('the running agent of the task', async () => {
    const task = (await getPage(program, 'tasks', 'list')).find(({ title }) => title === 'From the phone');
    const sessions = await getPage(program, 'sessions', 'list');
    return sessions.find(({ id, status }) => id === task?.session_id && status === 'running')?.id;
  });
  // Opened first, as a phone does. A low strip on the desktop takes the size back from a phone that does not look.
  await openDrawn(phone, session, 'The terminal, before the rights change');
  const sized = await phone.ask('interactive-terminal', resizeOf(session));
  said['connected, the size of the phone'] = sized;
  await openDrawn(phone, session, `The size of the phone, answered with ${JSON.stringify(sized)}`, isPhoneSize);
  const boardChanges = () => phone.events.filter(({ kind, payload }) => kind === 'board' && payload?.change === 'grant-changed').length;
  const change = async (verbs) => {
    const before = boardChanges();
    const answer = await mobile('setDeviceCapabilities', phone.id, verbs);
    await until('the news of its rights on the phone', () => boardChanges() > before);
    return [answer, await devices()];
  };
  said['connected, may only look'] = await change(protocol.MOBILE_VIEW_VERBS);
  const back = await openDrawn(phone, session, 'The size back after a lost right', (one) => !isPhoneSize(one));
  said['connected, may only look: its size'] = frameOfAnySize(back.terminal, back.lines);
  said['connected, may only look: typing'] = await phone.ask('interactive-terminal', { sessionId: session, data: 'x' });
  said['connected, may only look: a board tool'] = await phone.ask('board-tool-write', { tool: 'create_task', params: { title: 'Not from here' } });

  said['connected, may read the board only'] = await change(['read-board']);
  await sleep(1000);
  const seen = phone.events.length;
  await getPage(program, 'sessions', 'write', session, 'not for the phone');
  await sleep(2000);
  said['connected, may read the board only: what still comes of the terminal'] = phone.events.slice(seen).filter(({ kind }) => /^(terminal|activity|transcript)/.test(kind)).length;
  said['connected, may read the board only: the terminal'] = await phone.ask('read-stream', { sessionId: session, action: 'subscribe' });
  said['connected, may do all again'] = await change(protocol.CAPABILITY_VERBS);
  said['connected, may do all again: the terminal'] = Boolean(await openTerminal(phone, session));

  said['connected, renamed'] = [await mobile('renameDevice', phone.id, 'Named while connected'), await devices(), (await phone.ask('read-board', {})).ok];
  // Off is no goodbye: the phone would forget the desktop after one.
  await turnLink(program, false, relay);
  await until('the end of the connection', () => !phone.isConnected());
  said['the link off, while connected'] = { isRevoked: Boolean(phone.isRevoked), devices: await mobile('listDevices').then(({ value, refused }) => refused ?? value?.length) };
  await turnLink(program, true, relay);
  await phone.connect(relay.url);
  await until('the phone as connected', async () => (await devices())[0].connectionState === 'connected');
  said['the link on again'] = [await devices(), (await phone.ask('read-board', {})).ok];
}

/** The notices of a Notify me automation and of a workflow. */
async function hearNotices({ program, protocol, phone, key, pushes, project, said }) {
  const next = async (what, isIt) => {
    const found = () => opened(pushes, protocol, phone, key).find(({ notice }) => isIt(notice));
    return until(what, found, 90_000).catch((error) => error.message);
  };
  const shelf = await makeShelf(program, project.id);
  const task = (await getPage(program, 'tasks', 'list')).find(({ title }) => title === 'With an upload');
  said['push, a Notify me automation: the move'] = Boolean((await moveTask(program, project.id, task.id, shelf)).refused);
  said['push, a Notify me automation'] = await next('the notice of the automation', ({ title }) => title?.includes('on the shelf'));

  const { id: plan } = await getPage(program, 'workflows', 'create', project.id, null);
  const ask = (method, ...given) => getPage(program, 'workflows', method, project.id, plan, ...given);
  const lanes = await getPage(program, 'swimlanes', 'list', project.id);
  const lane = (name) => lanes.find((one) => one.name === name).id;
  await ask('rename', 'Mend the house');
  await ask('setRoute', await ask('addTask', { title: 'Hang the door' }), [lane('Executing')]);
  await ask('start', []);
  said['push, a workflow that waits'] = await next('the notice of the workflow that waits', ({ taskTitle, category, detail }) => taskTitle === 'Hang the door' && category === 'input-required' && detail.startsWith('Waiting'));
  const { id: door } = (await getPage(program, 'tasks', 'list')).find(({ title }) => title === 'Hang the door');
  // While its agent works, a running workflow gives a task to nobody.
  await until('the move to Done', async () => !(await moveTask(program, project.id, door, lane('Done'))).refused);
  said['push, a workflow that is complete'] = await next('the notice of the workflow that is complete', ({ category }) => category === 'workflow-complete');
  return { shelf, task: task.id, todo: lane('To Do') };
}

async function play(kind, { home, folder, protocol, work }) {
  const relay = await startRelay();
  const pushes = await startPushService();
  const options = { preload: PRELOAD, environment: { KANGENTIC_PORT_TEST_PUSHES: pushes.url } };
  const said = {};
  let program;
  try {
    program = await startProgram(kind, home, options);
    const mobile = (method, ...given) => askPage(program, 'mobile', method, ...given);
    const heard = () => program.page.evaluate(() => window.portToolsPhones);
    await program.page.evaluate(listenInPage);
    const project = await openProject(program, folder);

    said['status, off'] = await mobile('getStatus');
    said['pairing, off'] = await mobile('startPairing');
    await turnLink(program, true, relay);
    await until('the link', async () => (await mobile('getStatus')).value?.enabled);
    said['status, on'] = await mobile('getStatus');
    const { value: reached } = await mobile('testRelay', relay.url);
    said['relay, reached'] = { ...reached, latencyMs: typeof reached.latencyMs };
    said['relay, no address'] = await mobile('testRelay', 'nonsense');
    said['relay, no TLS'] = await mobile('testRelay', 'ws://example.invalid');
    said['relay, nobody there'] = await mobile('testRelay', 'ws://127.0.0.1:9');

    // A pairing that is given up, one with a wrong code, and one that works.
    await mobile('startPairing');
    said['pairing, given up'] = await mobile('cancelPairing');
    const phone = makePhone(protocol, PHONE_NAME);
    const { value: shown } = await mobile('startPairing');
    const wrong = await phone.pair(shown.qrUri, { token: new Uint8Array(32).fill(7) });
    await sleep(500);
    said['pairing, a wrong code'] = { sas: (await heard()).sas.length, ended: (await heard()).ended };
    wrong.leave();
    const { value: again } = await mobile('startPairing');
    const pairing = await phone.pair(again.qrUri);
    const [sas] = await until('the digits on the desktop', async () => { const { sas: all } = await heard(); return all.length > 0 && all; });
    said['pairing, the code'] = { protocol: pairing.code.protocolVersion, relay: pairing.code.relayAddress === relay.url, minutes: Math.round((Date.parse(pairing.code.expiresAt) - Date.now()) / 60_000) };
    said['pairing, the digits'] = { equal: sas.digits === pairing.digits, length: sas.digits.length, key: sas.phoneStaticPublicKeyHex === phone.id };
    pairing.confirm();
    const [confirmed] = await until('the phone on the desktop', async () => { const { confirmed: all } = await heard(); return all.length > 0 && all; });
    said['pairing, confirmed'] = { ...confirmed, deviceId: confirmed.deviceId === phone.id };
    pairing.leave();
    const devices = async () => (await mobile('listDevices')).value.map((device) => ({ ...device, deviceId: device.deviceId === phone.id }));
    said['devices, paired'] = await devices();
    await phone.connect(relay.url);
    await until('the phone as connected', async () => (await devices())[0].connectionState === 'connected');
    said['status, connected'] = await mobile('getStatus');

    await askEverything(phone, said, project, folder);

    // What the desktop decides about a phone.
    said['moves of the phone, told to the page'] = (await heard()).moves.map((id) => id === project.id);
    said['device, renamed'] = [await mobile('renameDevice', phone.id, 'Another name'), await devices()];
    said['device, only looks'] = [await mobile('setDeviceCapabilities', phone.id, protocol.MOBILE_VIEW_VERBS), await phone.ask('start-session', { taskId: NOBODY, projectId: project.id })];
    await mobile('setDeviceCapabilities', phone.id, protocol.CAPABILITY_VERBS);
    await changeConnected({ program, mobile, devices, phone, protocol, said, relay });
    said['device, a stranger'] = await mobile('renameDevice', 'ab'.repeat(32), 'Nobody');

    // A push goes out only to a phone that is away.
    const key = protocol.randomBytes(32);
    said['push, registered'] = await phone.ask('register-push', registration(protocol, key));
    said['push, a short key'] = await phone.ask('register-push', { action: 'register', expoPushToken: PUSH_TOKEN, pushKeyBase64: 'AAAA' });
    phone.leave();
    await until('the phone as away', async () => (await devices())[0].connectionState !== 'connected');
    const running = await program.page.evaluate((projectId) => window.electronAPI.sessions.list(projectId), project.id);
    const live = running.find(({ status }) => status === 'running');
    if (live) await program.page.evaluate((id) => window.electronAPI.sessions.write(id, 'one more\r'), live.id);
    const pushed = await until('a push message', () => pushes.messages.length > 0 && pushes.messages, 90_000).catch((error) => error.message);
    said['push, what goes out'] = typeof pushed === 'string' ? pushed : pushed.slice(0, 1).map(({ body, ...rest }) => {
      const { data, ...visible } = body;
      const sealed = data[protocol.PUSH_ENVELOPE_DATA_KEY];
      const notice = sealed ? protocol.openPushEnvelope(key, Buffer.from(phone.id, 'hex'), sealed) : data;
      return { ...rest, visible, keys: Object.keys(data), opened: notice };
    });
    const { shelf, task, todo } = await hearNotices({ program, protocol, phone, key, pushes, project, said });

    // The relay starts again, and then the program does.
    relay.cut();
    await phone.connect(relay.url);
    said['after a cut'] = (await phone.ask('read-board', {})).ok;
    // Who asked to be told is told on a phone that is connected too.
    const shelved = () => opened(pushes, protocol, phone, key).filter(({ notice }) => notice.title?.includes('on the shelf')).length;
    // Counted first. A notice that went out twice would else stand for the second one.
    const before = shelved();
    said['push, a Notify me automation: how often'] = before;
    await moveTask(program, project.id, task, todo);
    await moveTask(program, project.id, task, shelf);
    said['push, a Notify me automation while connected'] = await until('the second notice of the automation', () => shelved() > before, 30_000).catch((error) => error.message);
    phone.leave();
    said['heard by the page'] = await heard().then(({ changed, streams, ...rest }) => ({ ...rest, changed: changed > 0, streams: streams.length > 0, sas: rest.sas.length, confirmed: rest.confirmed.length }));
    await program.close();
    program = await startProgram(kind, home, options);
    await until('the phone after a restart', async () => (await mobile('listDevices')).value?.length === 1);
    await phone.connect(relay.url);
    await until('the phone as connected again', async () => (await devices())[0].connectionState === 'connected');
    said['push, a Notify me automation: how often in the end'] = shelved();
    said['after a restart'] = [await devices(), (await phone.ask('read-board', {})).ok];
    said['device, revoked'] = await mobile('revokeDevice', phone.id);
    await until('the goodbye', () => phone.isRevoked || !phone.isConnected());
    said['devices, none'] = [await devices(), Boolean(phone.isRevoked)];

    // Nothing the relay carried can be read there.
    const carried = Buffer.concat(relay.seen.map(({ bytes }) => bytes)).toString('latin1');
    said['the relay reads nothing'] = ['capability', 'From the phone', 'README', project.id, PUSH_TOKEN].filter((text) => carried.includes(text));
    said['how the desktop dials'] = [...new Set(relay.dials.filter(({ role }) => role === 'desktop').map(({ names }) => names.join(' ')))];
    said['the phone could read all'] = phone.errors;
    said['the feeds'] = feeds(phone.events);
  } finally {
    await program?.close().catch(() => undefined);
    await relay.close();
    await pushes.close();
    fs.writeFileSync(path.join(work, `phone-${kind}.json`), JSON.stringify(said, null, 1));
  }
  const { index, files } = stored(home);
  const own = Object.fromEntries(Object.entries(files).filter(([name]) => /mobile|roster|identity|push/i.test(name)));
  // Keys of its own, which each program makes anew.
  for (const file of Object.values(own)) if (typeof file?.encrypted === 'string') file.encrypted = typeof file.encrypted;
  return { said, stored: { index, own } };
}

/** The status line of one agent, as Claude writes it after a turn. Not before the agent has written its own whole. */
function tellUsage(folder, session) {
  const file = path.join(folder, '.kangentic', 'sessions', session, 'status.json');
  let own;
  try {
    own = JSON.parse(fs.readFileSync(file, 'utf8'));
  } catch {
    return false;
  }
  const usage = { model: { id: 'mock', display_name: 'Mock' }, cost: { total_cost_usd: 0.5, total_duration_ms: 1000 }, context_window: { context_window_size: 1000, used_percentage: 10 } };
  fs.writeFileSync(file, JSON.stringify({ ...own, ...usage }));
  return true;
}

/** Every verb as a phone uses it, and then with nothing, with a wrong kind and with ids nobody has. */
async function askEverything(phone, said, project, folder) {
  const ask = async (what, verb, payload) => {
    const answer = await phone.ask(verb, payload);
    said[`${verb}: ${what}`] = answer;
    return answer.payload;
  };
  const projectId = project.id;
  await ask('the projects', 'read-board', {});
  const tool = (what, name, params, verb = 'board-tool-read') => ask(what, verb, { tool: name, params });
  await tool('a new task', 'create_task', { title: 'From the phone', description: 'Typed there.' }, 'board-tool-write');
  await tool('a new task that names a file', 'create_task', { title: 'With a file', attachments: [{ filePath: path.join(folder, 'README.md') }] }, 'board-tool-write');
  await tool('a tool nobody may use', 'query_db', { sql: 'SELECT 1' });
  await tool('a write through the reading verb', 'delete_task', { taskId: '1' });
  for (const name of ['search_tasks', 'find_task', 'board_summary', 'list_board_profiles', 'list_workflows', 'get_usage_stats']) await tool(name, name, { query: 'phone', displayId: 1 });
  const board = await ask('one project', 'read-board', { projectId, view: 'full' });
  await ask('the sessions', 'read-board', { projectId, view: 'sessions' });
  await ask('an older phone', 'read-board', { projectId });
  await ask('what is done', 'read-board', { projectId, action: 'archived', limit: 5 });
  const task = board.tasks.find(({ title }) => title === 'From the phone');
  const lane = (name) => board.columns.find((column) => column.name === name).id;

  await ask('into a column with an agent', 'move-task', { taskId: task.id, targetSwimlaneId: lane('Executing'), targetPosition: 0, projectId });
  const session = await until('the agent of the task', async () => {
    const { payload } = await phone.ask('read-board', { projectId, view: 'full' });
    return payload.tasks.find(({ id }) => id === task.id)?.session_id;
  }, 40_000);
  const stream = await until('the text of the terminal', async () => {
    const { payload } = await phone.ask('read-stream', { sessionId: session, action: 'subscribe' });
    return payload?.scrollback && payload;
  });
  // The mock agent tells its usage once, as it starts, which can be before the phone listens or after. So it is told once more.
  const seenBefore = phone.events.length;
  await until('the first status line of the agent', () => tellUsage(folder, session));
  await until('the usage on the phone', () => phone.events.slice(seenBefore).some(({ kind, payload }) => kind === 'activity' && payload?.type === 'usage' && payload.usage?.cost?.totalCostUsd === 0.5));
  // The text is that of a mock agent, drawn at a moment that differs from start to start. What it shows is read further down.
  said['read-stream: subscribe'] = Object.fromEntries(Object.entries(stream).map(([key, value]) => [key, ['scrollback', 'usage', 'activity'].includes(key) ? typeof value : value]));
  await ask('a window of the conversation', 'read-stream', { sessionId: session, action: 'transcript-window', limit: 5 });
  await readTerminal(phone, session, said, ask);
  await ask('a message', 'send-user-message', { sessionId: session, text: 'Hello from the phone' });
  await ask('a prompt nobody waits for', 'answer-permission-prompt', { sessionId: session, promptId: 'none', decision: 'approve' });

  const bytes = Buffer.from('a file of the phone\n');
  const upload = await ask('begin', 'upload-attachment', { action: 'begin', projectId, filename: '../../note.txt', mediaType: 'text/plain', sizeBytes: bytes.length });
  const piece = (offset) => ({ action: 'piece', uploadId: upload.uploadId, offset, data: bytes.subarray(offset).toString('base64url') });
  await ask('too early', 'upload-attachment', { action: 'finish', uploadId: upload.uploadId });
  await ask('out of order', 'upload-attachment', piece(3));
  await ask('a piece', 'upload-attachment', piece(0));
  await ask('how much is there', 'upload-attachment', { action: 'status', uploadId: upload.uploadId });
  await ask('the end', 'upload-attachment', { action: 'finish', uploadId: upload.uploadId });
  await tool('a task with the upload', 'create_task', { title: 'With an upload', uploadIds: [upload.uploadId] }, 'board-tool-write');
  await ask('too large', 'upload-attachment', { action: 'begin', projectId, filename: 'a', mediaType: 'x/y', sizeBytes: 1e12 });

  await ask('the files', 'read-diff', { projectId, taskId: task.id });
  fs.writeFileSync(path.join(folder, 'src', 'main.ts'), 'export const two = 2;\n');
  await ask('one file', 'read-diff', { projectId, taskId: task.id, filePath: 'src/main.ts' });
  await ask('stop', 'read-diff', { projectId, taskId: task.id, action: 'unsubscribe' });

  await ask('the task runs', 'start-session', { taskId: task.id, projectId });
  await ask('the agent', 'pause-session', { taskId: task.id, projectId });
  await until('the pause', async () => {
    const { payload } = await phone.ask('read-board', { projectId, view: 'full' });
    return payload.tasks.find(({ id }) => id === task.id)?.paused;
  });
  await ask('opened, paused by the person', 'start-session', { taskId: task.id, projectId, trigger: 'open' });
  await ask('again', 'start-session', { taskId: task.id, projectId });
  await ask('earlier ones', 'command-terminal', { action: 'list-earlier', projectId });
  const terminal = await ask('a new one', 'command-terminal', { action: 'start', projectId });
  await ask('a task is no terminal', 'command-terminal', { action: 'stop', sessionId: session });
  if (terminal?.sessionId) await ask('its end', 'command-terminal', { action: 'stop', sessionId: terminal.sessionId });

  const strange = {
    'read-stream': [{ sessionId: NOBODY, action: 'subscribe' }, { sessionId: 1, action: 'subscribe' }, { sessionId: NOBODY, action: 'x' }],
    'read-board': [{ projectId: NOBODY }, { projectId, action: 'x' }, { projectId, action: 'archived', limit: -1 }],
    'read-diff': [{ projectId: NOBODY }, { projectId, action: 'pull-request-checks' }, { projectId, taskId: task.id, filePath: '../../outside' }],
    'send-user-message': [{ sessionId: NOBODY, text: 'x' }, { sessionId: NOBODY }, { action: 'pull-request-problems', projectId, taskId: task.id }],
    'move-task': [{ taskId: NOBODY, targetSwimlaneId: lane('Executing'), targetPosition: 0, projectId }, { taskId: task.id, targetSwimlaneId: NOBODY, targetPosition: 0, projectId }],
    'answer-permission-prompt': [{ sessionId: NOBODY }],
    'interactive-terminal': [{ sessionId: NOBODY, data: 'x' }, { sessionId: NOBODY, action: 'resize', dimensions: { cols: 0, rows: 0 } }],
    'board-tool-read': [{ tool: 'nothing', params: {} }, { tool: 'find_task' }],
    'board-tool-write': [{ tool: 'find_task', params: {} }, { tool: 'update_column', params: { column: 'Planning', sessionTarget: 'nowhere' } }],
    'register-push': [{ action: 'x' }],
    'start-session': [{ taskId: NOBODY, projectId }, { taskId: task.id, projectId, trigger: 'x' }],
    'pause-session': [{ taskId: NOBODY, projectId }],
    'command-terminal': [{ action: 'x' }, { action: 'start', projectId: NOBODY }, { action: 'resume', projectId, agentSessionId: NOBODY }],
    'upload-attachment': [{ action: 'x' }, { action: 'status', uploadId: NOBODY }],
    'a-newer-verb': [{}],
  };
  for (const [verb, payloads] of Object.entries(strange)) {
    // By its place, because a payload has ids that only one of the programs knows.
    for (const [at, payload] of [null, 'text', ...payloads].entries()) await ask(`wrong ${at + 1}`, verb, payload);
  }
}

/** Makes a phone known to a program as a person does: the code, the same digits, the tap on Confirm. */
async function pairWith(program, phone) {
  const { qrUri } = await getPage(program, 'mobile', 'startPairing');
  const pairing = await phone.pair(qrUri);
  const digits = await until('the digits on the desktop', async () => (await program.page.evaluate(() => window.portToolsPhones)).sas[0]?.digits);
  if (digits !== pairing.digits) throw new Error('The digits are not the same on both sides');
  pairing.confirm();
  await until('the phone on the desktop', async () => (await program.page.evaluate(() => window.portToolsPhones)).confirmed.length > 0);
  pairing.leave();
}

/**
 * One phone with both programs at the same time, each with a home of its own: one key of the phone, one address for its
 * notices, one relay. `apart` is what no desktop may have of the other one, and has to be true in all its parts.
 */
async function playSideBySide({ homes, protocol }) {
  const relay = await startRelay();
  const pushes = await startPushService();
  const keys = protocol.generateX25519KeyPair();
  const key = protocol.randomBytes(32);
  const ends = {};
  const said = { original: {}, port: {} };
  const apart = {};
  try {
    for (const [kind, { home, folder }] of Object.entries(homes)) {
      const program = await startProgram(kind, home, { preload: PRELOAD, environment: { KANGENTIC_PORT_TEST_PUSHES: pushes.url } });
      ends[kind] = { program, phone: makePhone(protocol, PHONE_NAME, keys) };
      await program.page.evaluate(listenInPage);
      ends[kind].project = await openProject(program, folder);
      await turnLink(program, true, relay);
      await until('the link', async () => (await getPage(program, 'mobile', 'getStatus')).enabled);
      await pairWith(program, ends[kind].phone);
    }
    const both = Object.entries(ends);
    const { original, port } = ends;
    const list = async ({ program, phone }) => (await getPage(program, 'mobile', 'listDevices')).map((device) => ({ ...device, deviceId: device.deviceId === phone.id }));
    const isSeen = async (end) => (await list(end))[0]?.connectionState === 'connected';
    for (const [, end] of both) await end.phone.connect(relay.url);
    for (const [, end] of both) await until('the phone as connected', () => isSeen(end));
    apart['a key of its own for each desktop'] = protocol.bytesToHex(original.phone.desktopKey) !== protocol.bytesToHex(port.phone.desktopKey);
    apart['connected with both at once'] = both.every(([, { phone }]) => phone.isConnected());

    for (const [kind, end] of both) {
      const { program, phone, project } = end;
      said[kind].devices = await list(end);
      said[kind]['a new task'] = await phone.ask('board-tool-write', { tool: 'create_task', params: { title: 'On this desktop only' } });
      said[kind]['the projects'] = await phone.ask('read-board', {});
      said[kind].tasks = (await phone.ask('read-board', { projectId: project.id, view: 'full' })).payload.tasks.map(({ title }) => title);
      end.shelf = await makeShelf(program, project.id);
      said[kind]['push, registered'] = await phone.ask('register-push', registration(protocol, key));
    }
    apart['no project of the other desktop'] = !JSON.stringify(said.original['the projects']).includes(port.project.id) && !JSON.stringify(said.port['the projects']).includes(original.project.id);
    for (const [, { phone }] of both) phone.leave();
    for (const [, end] of both) await until('the phone as away', async () => !await isSeen(end));

    for (const [kind, { program, phone, project, shelf }] of both) {
      const [task] = await getPage(program, 'tasks', 'list');
      await moveTask(program, project.id, task.id, shelf);
      const ofThis = () => opened(pushes, protocol, phone, key).filter(({ notice }) => notice.projectId === project.id);
      said[kind]['push, what goes out'] = await until('the notice of this desktop', () => ofThis().length > 0 && ofThis());
    }
    // Time for a second one.
    await sleep(2000);
    apart['each desktop sends its own notice, and nobody a second one'] = opened(pushes, protocol, original.phone, key).length === 2;

    for (const [, end] of both) await end.phone.connect(relay.url);
    for (const [, end] of both) await until('the phone as connected again', () => isSeen(end));
    said.original['device, revoked'] = await getPage(original.program, 'mobile', 'revokeDevice', original.phone.id);
    await until('the goodbye of the original', () => original.phone.isRevoked);
    apart['one that lets the phone go changes nothing for the other'] = !port.phone.isRevoked && await isSeen(port) && (await port.phone.ask('read-board', {})).ok;
    said.port['device, revoked'] = await getPage(port.program, 'mobile', 'revokeDevice', port.phone.id);
    await until('the goodbye of the port', () => port.phone.isRevoked);
    for (const [kind, end] of both) said[kind]['devices, none'] = await list(end);
    for (const [kind, { phone }] of both) said[kind]['the phone could read all'] = phone.errors;
  } finally {
    for (const { program } of Object.values(ends)) await program.close().catch(() => undefined);
    await relay.close();
    await pushes.close();
  }
  return { said, apart };
}

export async function checkPhone({ work, count }) {
  const base = path.join(work, 'phone-base');
  const home = path.join(work, 'phone-home');
  makeHome(home);
  const folder = makeProject(home, 'Harbor');
  await openOnce(home, folder);
  fs.cpSync(home, base, { recursive: true, verbatimSymlinks: true });
  const protocol = await loadProtocol(work);
  const results = {};
  for (const kind of ['original', 'port']) {
    fs.rmSync(home, { recursive: true, force: true });
    fs.cpSync(base, home, { recursive: true, verbatimSymlinks: true });
    results[kind] = await play(kind, { home, folder, protocol, work });
  }
  const { original, port } = results;
  count(reportEnds('phone', { original: original.said, port: port.said }));
  // Two empty lists would be equal too.
  count(report('phone: a move of the phone reached the page of the original', true, original.said['moves of the phone, told to the page'].includes(true)));
  for (const what of Object.keys(original.said)) count(report(`phone: ${what}`, calm(original.said[what]), calm(port.said[what])));
  for (const part of Object.keys(original.stored)) count(report(`phone, stored: ${part}`, calm(original.stored[part]), calm(port.stored[part])));
  // Equal in both, so a comparison of the two programs says nothing about it.
  for (const [kind, { said }] of Object.entries(results)) {
    count(report(`phone: a terminal opened anew shows what was there (${kind})`, said['terminal, at the size of the phone'], said['terminal, opened anew']));
    const held = {
      'one that may only look cannot type': said['connected, may only look: typing'].ok === false,
      'one that may only look cannot make a task': said['connected, may only look: a board tool'].ok === false,
      'one that may read the board only gets nothing more of a terminal': said['connected, may read the board only: what still comes of the terminal'] === 0,
      'one that may read the board only cannot open a terminal': said['connected, may read the board only: the terminal'].ok === false,
      'one that may do all again opens a terminal': said['connected, may do all again: the terminal'],
      'a move sends one notice, and one more for the next move': said['push, a Notify me automation: how often'] === 1 && said['push, a Notify me automation: how often in the end'] === 2,
      'a link that is switched off is no goodbye': said['the link off, while connected'].isRevoked === false,
    };
    for (const [what, isSo] of Object.entries(held)) count(report(`phone: ${what} (${kind})`, true, isSo));
  }

  const homes = {};
  for (const kind of ['original', 'port']) {
    const own = path.join(work, `phone-beside-${kind}`);
    makeHome(own);
    homes[kind] = { home: own, folder: makeProject(own, 'Harbor') };
    await openOnce(own, homes[kind].folder);
  }
  const { said, apart } = await playSideBySide({ homes, protocol });
  count(reportEnds('phone, two desktops', said));
  // The color of a project comes from its id, and here each desktop has made its own. `play` compares it for one project.
  const anyColor = (value) => JSON.parse(JSON.stringify(value).replace(/"#[0-9a-f]{6}"/g, '"<color>"'));
  for (const what of Object.keys(said.original)) count(report(`phone, two desktops: ${what}`, anyColor(calm(said.original[what])), anyColor(calm(said.port[what]))));
  for (const [what, isSo] of Object.entries(apart)) count(report(`phone, two desktops: ${what}`, true, isSo));
}
