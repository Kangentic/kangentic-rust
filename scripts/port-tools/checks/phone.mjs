/**
 * The phone link: pairing, what the relay can read, every verb with good and wrong input, the feeds, the push messages,
 * and a phone that is still known after a restart. The phone speaks the original's own protocol to both programs.
 */
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { sleep } from '../../port-bench/cdp.mjs';
import { makeHome, makeProject, openProject, startProgram } from '../program.mjs';
import { loadProtocol, makePhone, startPushService, startRelay, until } from '../relay.mjs';
import { calm, report, reportEnds, stored } from '../stored.mjs';

const PRELOAD = path.join(path.dirname(fileURLToPath(import.meta.url)), '..', 'original-outside.cjs');
const NOBODY = '00000000-0000-4000-8000-000000000000';
const PUSH_TOKEN = 'ExponentPushToken[box]';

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

async function play(kind, { home, folder, protocol, work }) {
  const relay = await startRelay();
  const pushes = await startPushService();
  const options = { preload: PRELOAD, environment: { KANGENTIC_PORT_TEST_PUSHES: pushes.url } };
  const said = {};
  let program;
  try {
    program = await startProgram(kind, home, options);
    const mobile = (method, ...given) => program.page.evaluate(
      ([name, values]) => window.electronAPI.mobile[name](...values).then((value) => ({ value: value ?? null }), (error) => ({ refused: error.message })),
      [method, given],
    );
    const heard = () => program.page.evaluate(() => window.portToolsPhones);
    await program.page.evaluate(listenInPage);
    const project = await openProject(program, folder);

    said['status, off'] = await mobile('getStatus');
    said['pairing, off'] = await mobile('startPairing');
    await program.page.evaluate((url) => window.electronAPI.config.set({ mobileBridge: { enabled: true, relayMode: 'custom', relayUrl: url } }), relay.url);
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
    const phone = makePhone(protocol, 'Phone of the test');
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
    said['device, a stranger'] = await mobile('renameDevice', 'ab'.repeat(32), 'Nobody');

    // A push goes out only to a phone that is away.
    const key = protocol.randomBytes(32);
    said['push, registered'] = await phone.ask('register-push', { action: 'register', expoPushToken: PUSH_TOKEN, pushKeyBase64: protocol.base64UrlEncode(key), platform: 'ios', acceptsClears: true });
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
      const opened = sealed ? protocol.openPushEnvelope(key, Buffer.from(phone.id, 'hex'), sealed) : data;
      return { ...rest, visible, keys: Object.keys(data), opened };
    });

    // The relay starts again, and then the program does.
    relay.cut();
    await phone.connect(relay.url);
    said['after a cut'] = (await phone.ask('read-board', {})).ok;
    phone.leave();
    said['heard by the page'] = await heard().then(({ changed, streams, ...rest }) => ({ ...rest, changed: changed > 0, streams: streams.length > 0, sas: rest.sas.length, confirmed: rest.confirmed.length }));
    await program.close();
    program = await startProgram(kind, home, options);
    await until('the phone after a restart', async () => (await mobile('listDevices')).value?.length === 1);
    await phone.connect(relay.url);
    await until('the phone as connected again', async () => (await devices())[0].connectionState === 'connected');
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
  // The text is that of a mock agent, drawn at a size and a moment that differ from start to start.
  said['read-stream: subscribe'] = Object.fromEntries(Object.entries(stream).map(([key, value]) => [key, ['scrollback', 'usage', 'activity'].includes(key) ? typeof value : value]));
  await ask('a window of the conversation', 'read-stream', { sessionId: session, action: 'transcript-window', limit: 5 });
  await ask('typed', 'interactive-terminal', { sessionId: session, data: 'x' });
  await ask('another size', 'interactive-terminal', { sessionId: session, action: 'resize', dimensions: { cols: 60, rows: 20 } });
  await ask('its size back', 'interactive-terminal', { sessionId: session, action: 'release-size' });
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

export async function checkPhone({ work, count }) {
  const base = path.join(work, 'phone-base');
  const home = path.join(work, 'phone-home');
  makeHome(home);
  const folder = makeProject(home, 'Harbor');
  const maker = await startProgram('original', home);
  await openProject(maker, folder);
  await maker.close();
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
}
