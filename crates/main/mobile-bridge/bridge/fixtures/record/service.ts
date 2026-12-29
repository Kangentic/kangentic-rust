// The whole phone link through scripted steps: its phones, a pairing and the notifications.
// `src/tests/service.rs` runs the port through the same ones.
import { promises as files } from 'node:fs';
import { mock } from 'node:test';
import { ed25519 } from '@noble/curves/ed25519.js';
import { bytesToHex, ed25519Sign, signRosterEntry, type CapabilityVerb, type TransportState } from '../../../../../../packages/protocol/src/index';
import { PATHS } from '../../../../../../src/main/config/paths';
import { mobileVerbReporter } from '../../../../../../src/main/mobile-bridge/capability-router';
import { mobileBridgeReporter } from '../../../../../../src/main/mobile-bridge/mobile-bridge-report';
import { MobileBridgeService, resetForcedRedialTelemetryForTests } from '../../../../../../src/main/mobile-bridge/mobile-bridge-service';
import type { BoardChange } from '../../../../../../src/main/mobile-bridge/board-event-bus';
import { encodeAccessForSigning } from '../../../../../../src/main/mobile-bridge/roster-store';
import { clearSpawnProgress, createProgressCallback, getInFlightSpawnProgress } from '../../../../../../src/main/transition-engine/spawn-progress';
import { isUserConfigurationError } from '../../../../../../src/shared/error-reporting/user-configuration-error';
import type { MobileAccessLevel, Session } from '../../../../../../src/shared/types';
import { app, note, type World } from './app';
import { makeContext, replaceTools, settle, type Step } from './phone';
import { DESKTOP, End, keyOfPhone, PAIRED_ID, PUSH_KEY_HEX, relay, says, saysGoodbye, saysMessage } from './relay';
import { lane, project, session, task, terminal } from './rows';

/** What the files hold before the app starts. Without phones there are no keys either. */
interface Setup {
  phones?: Array<{ id: string; verbs: string[]; level?: MobileAccessLevel }>;
  /** The phones that asked for notifications, with what they asked for. */
  wakes?: Record<string, object>;
}
interface Config { enabled: boolean; relayUrl: string }

const IDENTITY = '/config/mobile-bridge-identity.json';
const ROSTER = '/config/mobile-bridge-roster.json';
const PUSHES = '/config/mobile-push-registrations.json';
const MASTER = new Uint8Array(32).fill(7);
const AT = '2026-01-01T00:00:00.000Z';

function filesOf(_world: World, { phones, wakes }: Setup): Record<string, string> {
  const written: Record<string, string> = { '/config/other.json': '{}' };
  if (phones) {
    const masterKey = bytesToHex(ed25519.getPublicKey(MASTER));
    const secret = JSON.stringify({
      staticSecretKeyHex: bytesToHex(DESKTOP.secretKey), staticPublicKeyHex: bytesToHex(DESKTOP.publicKey),
      masterSigningSecretKeyHex: bytesToHex(MASTER), masterSigningPublicKeyHex: masterKey, createdAt: AT,
    });
    written[IDENTITY] = JSON.stringify({ encrypted: `e${Buffer.from(`v11:${secret}`).toString('base64')}` });
    const devices = phones.map(({ id, verbs, level = 'custom' }) => {
      const phoneKey = keyOfPhone(id);
      const access = { accessLevel: level, addedByDevRig: false };
      const { staticPublicKey, signature, ...rest } = signRosterEntry(MASTER, {
        deviceId: id, staticPublicKey: phoneKey, displayName: `Name of ${id}`, capabilities: verbs as CapabilityVerb[], pairedAt: AT, expiresAt: null,
      });
      return {
        ...rest, staticPublicKeyHex: bytesToHex(staticPublicKey), signatureHex: bytesToHex(signature), accessLevel: level,
        accessSignatureHex: bytesToHex(ed25519Sign(encodeAccessForSigning(id, phoneKey, access), MASTER)),
      };
    });
    written[ROSTER] = JSON.stringify({ masterSigningPublicKeyHex: masterKey, devices });
  }
  if (wakes) {
    written[PUSHES] = JSON.stringify(Object.fromEntries(Object.entries(wakes).map(([id, more]) => [id, {
      expoPushToken: `ExponentPushToken[${id}]`, pushKeyHex: PUSH_KEY_HEX, platform: 'ios', registeredAt: AT, ...more,
    }])));
  }
  return written;
}

/** What a log line has to begin with to be noted. */
const LOGGED = ['device ', 'Device ', 'slow request ', 'response to ', 'the computer woke up: ', 'screen unlocked: '].map((start) => `[mobile-bridge] ${start}`);

async function everythingSettles(): Promise<void> {
  await settle();
  await new Promise((resolve) => { setImmediate(resolve); });
  await settle();
}

const messageOf = (error: unknown): object => ({ threw: (error as Error).name, message: (error as Error).message });

async function runService(world: World, _setup: Setup, config: Config, steps: Step[]): Promise<unknown> {
  mock.timers.enable({ apis: ['setTimeout', 'setInterval', 'Date'], now: 0 });
  Object.assign(app, { world: { ...world }, log: [], startMs: 0, waiting: [], certain: [], syncIds: [] });
  Object.assign(relay, { dials: 'opens', ends: new Map(), desktopKey: DESKTOP.publicKey });
  resetForcedRedialTelemetryForTests();
  const real = { now: performance.now, log: console.log, warn: console.warn };
  performance.now = () => Date.now();
  const logs = (line: unknown): void => { if (LOGGED.some((start) => String(line).startsWith(start))) note({ logs: line }); };
  Object.assign(console, { log: logs, warn: logs });
  PATHS.configDir = '/config';
  const restoreTools = replaceTools();
  const reports = (key: string): typeof mobileBridgeReporter.report => (error, options) => {
    if (!isUserConfigurationError(error)) note({ [key]: (error as Error).name, tags: options?.tags ?? {} });
    return true;
  };
  mobileBridgeReporter.report = reports('report');
  mobileVerbReporter.report = reports('fails');

  const { sessionManager, boardEvents, context } = makeContext();
  let terminals: { isSizeHeld(id: string): boolean; hasStreamSubscriber(id: string): boolean } | null = null;
  Object.assign(sessionManager, { setMobileTerminalProbe: (probe: typeof terminals) => { terminals = probe; } });
  const service = new MobileBridgeService(config);
  let token = new Uint8Array(0);
  const endOf = (name: unknown): End => {
    const end = relay.ends.get(name as string);
    if (!end) throw new Error(`nobody dialed ${String(name)}`);
    return end;
  };
  const idOf = (name: unknown): string => (name === 'paired' ? PAIRED_ID : name as string);
  for (const event of ['stateChanged', 'terminalStreamsChanged', 'pairingConfirmed', 'pairingEnded']) {
    service.on(event, (value?: unknown) => { note({ tells: event, ...(value === undefined ? {} : { value }) }); });
  }
  service.on('pairingSas', ({ sas, phoneStaticPublicKeyHex }) => {
    note({ tells: 'pairingSas', agrees: sas.digits === endOf('pairing').digits(), phone: phoneStaticPublicKeyHex });
  });
  const attempt = (work: () => void): void => {
    try {
      work();
    } catch (error) {
      note(messageOf(error));
    }
  };
  const window = { isDestroyed: () => false, webContents: { isDestroyed: () => false, send: () => undefined } } as never;

  let requests = 0;
  for (const [what, first, second, third] of steps) {
    if (what === 'attach') service.attachContext(context);
    else if (what === 'config') service.reconcile(first as Config);
    else if (what === 'status') {
      const { identityFingerprint, ...status } = service.getStatus();
      note({ status: { ...status, keys: identityFingerprint === null ? 'none' : identityFingerprint === bytesToHex(DESKTOP.publicKey) ? 'known' : 'new' } });
    } else if (what === 'devices') note({ devices: service.listDevices() });
    else if (what === 'now') Object.assign(app.world, first);
    else if (what === 'wait') {
      const step = (second as number | undefined) ?? 100;
      for (let passed = 0; passed < (first as number); passed += step) {
        mock.timers.tick(step);
        await everythingSettles();
      }
    } else if (what === 'gives') app.waiting.shift()?.resolve(first);
    else if (what === 'dials') relay.dials = first as typeof relay.dials;
    else if (what === 'dial-ends') endOf(first).ends(second as typeof relay.dials);
    else if (what === 'link') endOf(first).set(second as TransportState);
    else if (what === 'answers') endOf(first).answers();
    else if (what === 'buffers') endOf(first).buffered = second as number;
    else if (what === 'raw') endOf(first).arrives(Uint8Array.from(Buffer.from(second as string, 'hex')));
    else if (what === 'says-text') says(endOf(first), second as string);
    else if (what === 'says-goodbye') saysGoodbye(endOf(first));
    // The settings change before the service gets to what the phone said.
    else if (what === 'goodbye-and-config') {
      saysGoodbye(endOf(first));
      service.reconcile(second as Config);
    }
    else if (what === 'asks') {
      requests += 1;
      saysMessage(endOf(first), { type: 'capability-request', requestId: `r${requests}`, verb: second as CapabilityVerb, payload: third as never });
    } else if (what === 'rename') attempt(() => service.renameDevice(idOf(first), second as string));
    else if (what === 'revoke') attempt(() => service.revokeDevice(idOf(first)));
    else if (what === 'grant') attempt(() => service.setDeviceCapabilities(idOf(first), second as CapabilityVerb[]));
    else if (what === 'pair') {
      void service.startPairing().then(({ qrPayload, qrUri }) => {
        token = qrPayload.pairingToken;
        relay.desktopKey = qrPayload.desktopStaticPublicKey;
        note({ shows: { relay: qrPayload.relayAddress, until: qrPayload.expiresAt, version: qrPayload.protocolVersion, uri: qrUri.length } });
      }, (error: unknown) => { note(messageOf(error)); });
    } else if (what === 'cancel') service.cancelPairing(first as string | undefined);
    else if (what === 'scans') endOf('pairing').scans(token, first as string);
    else if (what === 'confirms') endOf('pairing').confirmsPairing();
    else if (what === 'resume') service.resumeAllSessions('the computer woke up');
    else if (what === 'probe') service.probeAllPresence('screen unlocked');
    else if (what === 'releases') service.releaseDiffHandlesUnder(first as string);
    else if (what === 'terminals') {
      const id = first as string;
      note({ terminal: id, sizeHeld: terminals!.isSizeHeld(id), streamed: terminals!.hasStreamSubscriber(id), all: service.terminalStreamedSessionIds() });
    } else if (what === 'emits') sessionManager.emit(first as string, ...(second as unknown[]));
    else if (what === 'board') boardEvents.emitBoardChanged({ projectId: first as string, change: second as BoardChange, ids: third as string[] });
    else if (what === 'words') createProgressCallback(window, first as string)(second as string);
    else if (what === 'workflow-task') service.notifyWorkflowTask(first as Parameters<typeof service.notifyWorkflowTask>[0]);
    else if (what === 'workflow-complete') service.notifyWorkflowComplete(first as Parameters<typeof service.notifyWorkflowComplete>[0]);
    else if (what === 'automation') service.notifyAutomation(first as Parameters<typeof service.notifyAutomation>[0]);
    else if (what === 'deletes') await files.rm(first as string);
    else if (what === 'listeners') note({ listeners: sessionManager.eventNames().reduce((sum, name) => sum + sessionManager.listenerCount(name), 0) });
    else if (what === 'dispose') service.dispose();
    else throw new Error(`no step is called ${what}`);
    await everythingSettles();
  }
  service.dispose();
  service.removeAllListeners();
  for (const taskId of Object.keys(getInFlightSpawnProgress())) clearSpawnProgress(window, taskId);
  performance.now = real.now;
  Object.assign(console, { log: real.log, warn: real.warn });
  restoreTools();
  mock.timers.reset();
  return app.log;
}

const BOARD = 'read-board';
const STREAM = 'read-stream';
const PUSH = 'register-push';
const TYPES = 'interactive-terminal';
const DIFF = 'read-diff';
const ON: Config = { enabled: true, relayUrl: 'wss://relay.example.com' };
const OFF: Config = { ...ON, enabled: false };
const wait = (ms: number, step?: number): Step => ['wait', ms, step];
const answers = (name = 'phone-1'): Step => ['answers', name];
const START: Step[] = [['attach'], ['config', ON]];
const UP: Step[] = [...START, answers()];
const one = (...verbs: string[]): Setup => ({ phones: [{ id: 'phone-1', verbs }] });
const both = (...verbs: string[]): Setup => ({ phones: [{ id: 'phone-1', verbs }, { id: 'phone-2', verbs }] });
const watches = (projectId = 'p1', name = 'phone-1'): Step => ['asks', name, BOARD, { projectId }];
const opens = (sessionId = 's1', name = 'phone-1', more: object = {}): Step => ['asks', name, STREAM, { sessionId, action: 'subscribe', wantsTerminal: true, ...more }];
const changes = (projectId = 'p1'): Step => ['board', projectId, 'task-updated', ['a']];
const world = (more: World = {}): World => ({
  projects: [project('p1'), project('p2')], columns: { p1: [lane('doing', 0)] }, tasks: { p1: [task('a')], p2: [task('b', { title: 'The other one' })] },
  sessions: [session('s1', 'a')], activity: { s1: 'thinking' }, seeds: { s1: { text: 'The screen', barrier: 100 } }, screens: { s1: 'The screen' },
  replies: { 'transcript.mobileSync': { payloads: [], preview: null } }, writable: ['s1'], sizes: { s1: { cols: 100, rows: 30 } }, ...more,
});

const IN_TREE = task('a', { worktree_path: '/trees/a', base_branch: 'dev' });
const LARGE = { files: [{ path: 'large.ts', status: 'M' as const, insertions: 1, deletions: 0, binary: false }], totalInsertions: 1, totalDeletions: 0 };

const linkCases: Array<[World, Setup, Config, Step[]]> = [
  // A day with one phone.
  [world(), one(BOARD, STREAM), OFF, [
    ['status'], ['devices'], ['attach'], ['status'], ['config', ON], ['status'], answers(), ['devices'], wait(600), watches(), changes(), ['asks', 'phone-1', 'move-task', {}],
    ['link', 'phone-1', 'reconnecting'], wait(3000), ['devices'], ['link', 'phone-1', 'connected'], answers(), wait(1000), ['status'], ['revoke', 'phone-1'], ['status'], ['devices'], wait(1000)]],
  // On from the start, and off again.
  [world(), both(BOARD), ON, [['config', ON], ['attach'], ['status'], ['config', ON], answers(), answers('phone-2'), watches(), wait(600), ['config', OFF], ['status'], ['devices'], changes(), wait(600), ['config', OFF], ['config', ON]]],
  // Another relay.
  [world(), both(BOARD), ON, [...UP, ['config', { ...ON, relayUrl: 'ws://127.0.0.1:8080' }], answers('phone-2'), ['devices'], ['config', { ...OFF, relayUrl: 'wss://other.example.com' }], ['config', { ...ON, relayUrl: 'wss://other.example.com' }]]],
  // Two changes in one go.
  [world(), both(BOARD), OFF, [['attach'], ['config', ON], ['config', OFF], ['config', ON], ['status']]],
  // No real key store, and one that does not answer the first time.
  [world({ secure: false }), one(BOARD), ON, [...START, ['status'], ['devices'], ['pair']]],
  [world({ secure: 'gone' }), one(BOARD), ON, [...START, ['status'], ['now', { secure: true }], ['config', ON], ['status']]],
  // Nothing was ever paired.
  [world(), {}, ON, [...START, ['status'], ['devices'], ['rename', 'phone-1', 'Name'], ['grant', 'phone-1', [BOARD]], ['revoke', 'phone-1'], ['resume'], ['probe']]],
  // The dial fails, or takes its time.
  [world(), both(BOARD), ON, [['dials', 'fails'], ...START, ['status'], ['link', 'phone-2', 'reconnecting'], ['status'], wait(600), ['link', 'phone-1', 'connected'], ['status'], wait(600)]],
  [world(), one(BOARD), ON, [['dials', 'waits'], ...START, ['status'], ['dial-ends', 'phone-1', 'opens'], answers(), ['status'], ['link', 'phone-1', 'closed'], ['status'], wait(3000)]],
  // The levels got new verbs, and a phone that was set by hand keeps what it has.
  [world(), { phones: [{ id: 'phone-1', verbs: [BOARD], level: 'view' }, { id: 'phone-2', verbs: [BOARD], level: 'custom' }] }, ON, [...START, ['devices'], ['config', OFF], ['config', ON]]],
  [world(), { phones: [{ id: 'phone-1', verbs: [BOARD], level: 'full' }] }, OFF, [['attach'], ['devices']]],
  // A name.
  [world(), one(BOARD), ON, [...START, ['rename', 'phone-1', '  New \u0007 name '], ['devices'], ['rename', 'phone-9', 'x'], ['grant', 'phone-9', [BOARD]], ['revoke', 'phone-9']]],
  // Rights that change while the phone is there.
  [world(), { ...one(BOARD, STREAM, PUSH), wakes: { 'phone-1': {} } }, ON, [
    ...UP, watches(), watches('p2'), opens(), ['terminals', 's1'], ['grant', 'phone-1', [STREAM, PUSH]], changes(), ['devices'], ['grant', 'phone-1', [PUSH, STREAM]], ['grant', 'phone-1', [PUSH]], ['terminals', 's1'],
    ['grant', 'phone-1', []], ['asks', 'phone-1', BOARD, { projectId: 'p1' }], wait(600)]],
  [world(), { ...one(BOARD, PUSH), wakes: { 'phone-1': {} } }, ON, [['attach'], ['grant', 'phone-1', [BOARD, STREAM]], ['config', ON], answers(), ['config', OFF], ['grant', 'phone-1', [BOARD]]]],
  // The rights to see changes and to type go while the phone uses them.
  [world({ tasks: { p1: [IN_TREE] }, desktopSizes: { s1: { cols: 120, rows: 40 } } }), one(BOARD, STREAM, TYPES, DIFF), ON, [
    ...UP, watches(), opens(), ['asks', 'phone-1', TYPES, { sessionId: 's1', action: 'resize', dimensions: { cols: 50, rows: 20 } }], ['asks', 'phone-1', DIFF, { projectId: 'p1', taskId: 'a' }], ['terminals', 's1'],
    ['grant', 'phone-1', [BOARD, STREAM, TYPES]], ['terminals', 's1'], ['grant', 'phone-1', [BOARD, STREAM]], ['terminals', 's1']]],
  // The projects cannot be read, so the phone is not told of its new rights.
  [world(), one(BOARD, STREAM), ON, [...UP, ['now', { projects: 'gone' }], ['grant', 'phone-1', [STREAM]], ['devices'], ['now', { projects: [project('p1')] }], ['grant', 'phone-1', [BOARD]], ['devices']]],
  // The right goes while the request is on its way.
  [world({ seeds: {} }), one(BOARD, STREAM), ON, [...UP, opens(), ['grant', 'phone-1', [BOARD]], ['gives', { text: 'Late', barrier: 5 }], ['terminals', 's1']]],
  [world({ openProject: 'p1', tools: {} }), one('board-tool-read'), ON, [...UP, ['asks', 'phone-1', 'board-tool-read', { projectId: 'p1', tool: 'find_task', params: {} }], ['grant', 'phone-1', [BOARD]], ['gives', { success: true, data: [1] }]]],
  // What a phone shows of the terminals.
  [world({ sessions: [session('s1', 'a'), session('s2', 'a')], seeds: { s1: { text: 'One', barrier: 1 }, s2: { text: 'Two', barrier: 1 } } }), both(STREAM, TYPES), ON, [
    ...UP, answers('phone-2'), opens('s2'), opens('s1'), opens('s1', 'phone-2'), ['terminals', 's1'], ['asks', 'phone-1', TYPES, { sessionId: 's1', cols: 60, rows: 40 }], ['terminals', 's1'],
    ['asks', 'phone-1', STREAM, { sessionId: 's1', action: 'unsubscribe' }], ['asks', 'phone-1', STREAM, { sessionId: 's2', action: 'unsubscribe' }], ['link', 'phone-2', 'reconnecting'], wait(3000), ['link', 'phone-2', 'connected'], wait(12_000), ['terminals', 's1']]],
  // The phone unpairs, alone or while it is unpaired here too.
  [world(), { ...both(BOARD), wakes: { 'phone-1': {}, 'phone-2': {} } }, ON, [...UP, answers('phone-2'), watches(), ['says-goodbye', 'phone-1'], ['devices'], changes(), ['says-goodbye', 'phone-2'], ['devices'], ['status'], wait(600)]],
  // The end of an earlier connection comes late, and the phone stays.
  [world(), one(BOARD), ON, [...UP, watches(), ['goodbye-and-config', 'phone-1', { ...ON, relayUrl: 'wss://other.example.com' }], ['devices'], answers(), ['says-goodbye', 'earlier phone-1'], ['link', 'earlier phone-1', 'reconnecting'], ['devices'], watches(), changes(), wait(600)]],
  // A phone that is removed while it is away, or before it was ever there, does not come in later.
  [world(), one(BOARD, STREAM), ON, [...UP, watches(), ['link', 'phone-1', 'reconnecting'], ['revoke', 'phone-1'], ['link', 'phone-1', 'connected'], changes(), ['config', ON], ['status'], ['devices'], wait(3000)]],
  [world(), one(BOARD), ON, [['dials', 'waits'], ...START, ['revoke', 'phone-1'], ['dial-ends', 'phone-1', 'opens'], ['config', ON], ['status'], ['devices'], wait(3000)]],
  // It is removed while its request is on its way.
  [world({ seeds: {} }), one(BOARD, STREAM), ON, [...UP, opens(), ['revoke', 'phone-1'], ['gives', { text: 'Late', barrier: 5 }], ['terminals', 's1'], ['devices'], wait(600)]],
  // Nobody can read these.
  [world(), one(BOARD), ON, [
    ...UP, ['raw', 'phone-1', '07aa'], ['raw', 'phone-1', '00aabb'], ['raw', 'phone-1', '07aa'], ['raw', 'phone-1', '07aa'], wait(10_000), ['raw', 'phone-1', '07aa'], ['raw', 'phone-1', '07aa'], ['says-text', 'phone-1', '{"type":"new"}'],
    ['says-text', 'phone-1', '{"type":"capability-request","requestId":"r9","verb":"make-coffee","payload":{}}'], ['says-text', 'phone-1', '{"type":"heartbeat"}']]],
  [world(), one(BOARD), ON, [...START, ['raw', 'phone-1', '00aabb'], ['raw', 'phone-1', `00${'aa'.repeat(96)}`], answers()]],
  // The computer woke up, and the phone that went silent is dialed again.
  [world(), both(BOARD), ON, [...UP, ['resume'], ['link', 'phone-1', 'connected'], ['link', 'phone-2', 'connected'], answers(), ['probe'], answers(), ['link', 'phone-2', 'reconnecting'], ['probe'], ['resume'], wait(130_000, 1000), ['link', 'phone-1', 'connected'], answers(), wait(260_000, 1000)]],
  [world(), one(BOARD), ON, [...UP, wait(120_000, 1000), ['asks', 'phone-1', BOARD, { projectId: 'p2' }], answers(), wait(120_000, 1000), ['asks', 'phone-1', BOARD, { projectId: 'p2' }], wait(20_000, 500)]],
  // An answer that takes long.
  [world({ seeds: {} }), one(STREAM), ON, [...UP, opens(), wait(800), ['buffers', 'phone-1', 2100], ['gives', { text: 'Slow', barrier: 5 }], opens('s1', 'phone-1', { wantsTerminal: false }), ['asks', 'phone-1', STREAM, { sessionId: 's9' }]]],
  // An answer too long to send.
  [world({ tasks: { p1: [IN_TREE] }, diffs: { '/trees/a': LARGE }, contents: { 'large.ts': { original: { noise: 3_000_000 }, modified: '', language: 'typescript' } } }), one(DIFF), ON, [...UP, ['asks', 'phone-1', DIFF, { projectId: 'p1', taskId: 'a', filePath: 'large.ts' }]]],
  // The list of phones is gone while one is there.
  [world(), one(BOARD), ON, [...UP, watches(), ['deletes', ROSTER], ['config', ON], ['status'], ['devices'], changes(), wait(600)]],
  // The end, in the middle of it all.
  [world(), both(BOARD, STREAM), ON, [...UP, watches(), opens(), ['listeners'], ['link', 'phone-2', 'reconnecting'], ['releases', '/work/p1/worktree'], ['dispose'], ['listeners'], ['dispose'], ['config', ON], changes(), ['status'], wait(3000)]],
  [world(), one(BOARD), ON, [['config', ON], ['dispose'], ['status']]],
  // Asked before the app is there.
  [world(), one(BOARD), ON, [['grant', 'phone-1', [BOARD]], ['releases', '/work'], ['workflow-task', { projectId: 'p1', taskId: 'a', detail: 'x' }], ['automation', { title: 't', body: 'b', projectId: 'p1', taskId: 'a' }], ['workflow-complete', { projectId: 'p1', workflowId: 'w', title: 't', taskCount: 1 }], ['pair']]],
  // Its rights change while it is dialed, or after the dial and before the phone has answered.
  [world(), one(BOARD, STREAM), ON, [['dials', 'waits'], ...START, ['grant', 'phone-1', [STREAM]], ['dial-ends', 'phone-1', 'opens'], answers(), watches(), opens(), ['devices']]],
  [world(), one(BOARD, STREAM), ON, [...START, ['grant', 'phone-1', [STREAM]], answers(), watches(), opens(), ['devices']]],
];

const REMOVE_KEYS: Step = ['deletes', IDENTITY];
const pairingCases: Array<[World, Setup, Config, Step[]]> = [
  [world(), one(BOARD), ON, [...UP, ['pair'], ['status'], ['scans', '  My \u0000phone '], ['confirms'], ['status'], ['devices'], answers('paired'), ['asks', 'paired', BOARD, { projectId: 'p2' }], ['revoke', 'paired'], ['devices']]],
  // The first one makes the keys.
  [world(), {}, ON, [...START, ['pair'], ['status'], ['scans', 'Phone'], ['cancel'], ['status'], REMOVE_KEYS]],
  [world(), {}, ON, [...START, ['pair'], ['pair'], ['cancel', 'Enough'], ['cancel'], REMOVE_KEYS]],
  // The keys take a while: a second one waits for the same ones, and the link goes off or away meanwhile.
  [world({ sealing: 'waits' }), {}, ON, [...START, ['pair'], ['pair'], ['status'], ['gives', null], ['status'], ['cancel'], REMOVE_KEYS]],
  [world({ sealing: 'waits' }), {}, ON, [...START, ['pair'], ['config', OFF], ['gives', null], ['status'], REMOVE_KEYS]],
  [world({ sealing: 'waits' }), {}, ON, [...START, ['pair'], ['dispose'], ['gives', null], ['status'], REMOVE_KEYS]],
  // They cannot be kept the first time.
  [world({ sealing: 'gone' }), {}, ON, [...START, ['pair'], ['status'], ['now', { sealing: null }], ['pair'], ['status'], ['cancel'], REMOVE_KEYS]],
  // It cannot begin.
  [world(), one(BOARD), OFF, [['attach'], ['pair']]],
  [world(), one(BOARD), { ...ON, relayUrl: 'http://relay.example.com' }, [['pair'], ['status']]],
  [world(), one(BOARD), { ...ON, relayUrl: 'nonsense' }, [['pair']]],
  [world(), one(BOARD), ON, [...START, ['dials', 'fails'], ['pair'], ['status']]],
  // Another one takes its place, or the link goes off or away.
  [world(), one(BOARD), ON, [...START, ['pair'], ['pair'], ['scans', 'Phone'], ['confirms'], ['status']]],
  [world(), one(BOARD), ON, [...START, ['dials', 'waits'], ['pair'], ['status'], ['cancel'], ['status'], ['dial-ends', 'pairing', 'opens']]],
  [world(), one(BOARD), ON, [...START, ['dials', 'waits'], ['pair'], ['cancel'], ['dial-ends', 'pairing', 'fails']]],
  [world(), one(BOARD), ON, [...START, ['pair'], ['config', OFF], ['status'], ['pair']]],
  [world(), one(BOARD), ON, [...START, ['pair'], ['config', { ...ON, relayUrl: 'wss://other.example.com' }], ['status']]],
  [world(), one(BOARD), ON, [...START, ['pair'], ['scans', 'Phone'], ['dispose'], ['pair'], ['status']]],
  // The relay is another one by the time the dial ends.
  [world(), one(BOARD), ON, [...START, ['dials', 'waits'], ['pair'], ['config', { ...ON, relayUrl: 'wss://other.example.com' }], ['dial-ends', 'pairing', 'opens'], ['cancel']]],
  // An earlier dial fails while another pairing goes on.
  [world(), one(BOARD), ON, [...START, ['dials', 'waits'], ['pair'], ['dials', 'opens'], ['pair'], ['dial-ends', 'earlier pairing', 'fails'], ['status'], ['scans', 'Phone'], ['confirms'], ['status']]],
  // Nobody scans it, and nobody says yes.
  [world(), one(BOARD), ON, [['attach'], ['pair'], wait(601_000, 1000), ['status']]],
  [world(), one(BOARD), ON, [['attach'], ['pair'], ['scans', 'Phone'], ['raw', 'pairing', 'aabb'], wait(301_000, 1000), ['status']]],
];

const WAKES = { 'phone-1': { acceptsClears: true, platform: 'android' } };
const TURN = { kind: 'turn-active' };
const emits = (name: string, ...values: unknown[]): Step => ['emits', name, values];
const goes = (activity: string, id = 's1'): Step => emits('activity', id, activity, TURN);
const snapshot = (id: string, activity: 'idle' | 'thinking' | 'permission', more: object = {}): Step =>
  ['now', { snapshots: { [id]: { activity, permissionPending: activity === 'permission', ...more } } }];
const quiet = (id = 's1'): Step[] => [goes('thinking', id), snapshot(id, 'idle'), goes('idle', id), wait(46_000, 1000)];
const design = (more: Partial<Session> = {}): Session => session('d1', 'design-a', { transient: true, designAgentFor: 'a', ...more } as never);
const pushCases: Array<[World, Setup, Config, Step[]]> = [
  // A question, a turn that ended, and an agent that broke.
  [world(), { ...one(PUSH), wakes: WAKES }, ON, [['attach'], snapshot('s1', 'permission', { permissionWaitKind: 'question' }), goes('permission'), wait(2100), snapshot('s1', 'thinking'), goes('thinking'), wait(6000)]],
  [world(), { ...one(PUSH), wakes: WAKES }, ON, [['attach'], ...quiet(), emits('exit', 's1', 1, false), emits('exit', 's1', 4_294_967_295, false), wait(6000)]],
  [world(), { ...one(PUSH), wakes: { 'phone-1': {} } }, ON, [['attach'], emits('plan-exit', 's1'), ...quiet()]],
  // Off, or with the phone there.
  [world(), { ...one(PUSH), wakes: WAKES }, OFF, [['attach'], emits('plan-exit', 's1'), ['automation', { title: 't', body: 'b', projectId: 'p1', taskId: 'a' }]]],
  [world(), { ...one(PUSH), wakes: WAKES }, ON, [...UP, emits('plan-exit', 's1'), ['link', 'phone-1', 'reconnecting'], wait(3000), emits('plan-exit', 's1')]],
  // Whose session it is.
  [world({ sessions: [terminal('t1', 'slot-1', { commandTerminalLabel: 'Builds' } as never), terminal('t2', 'slot-2')] }), { ...one(PUSH), wakes: WAKES }, ON, [['attach'], emits('plan-exit', 't1'), emits('plan-exit', 't2'), emits('plan-exit', 't9')]],
  [world({ sessions: [design(), session('f1', 'a', { workflowId: 'w1' } as never), session('h1', 'a', { shellFor: { kind: 'task', taskId: 'a' } } as never), session('n1', '', {}), session('n2', 'a', { projectId: '' })] }), { ...one(PUSH), wakes: WAKES }, ON,
    [['attach'], ...['d1', 'f1', 'h1', 'n1', 'n2'].map((id) => emits('plan-exit', id))]],
  [world({ tasks: { p1: 'gone' } }), { ...one(PUSH), wakes: WAKES }, ON, [['attach'], emits('plan-exit', 's1')]],
  [world({ tasks: {} }), { ...one(PUSH), wakes: WAKES }, ON, [['attach'], emits('plan-exit', 's1')]],
  // The step of a workflow that runs says so itself.
  [world({ runningSteps: ['p1/a'] }), { ...one(PUSH), wakes: WAKES }, ON, [['attach'], ...quiet(), ['now', { runningSteps: [] }], ...quiet()]],
  // The Design agent still works.
  [world({ sessions: [session('s1', 'a'), design()], activity: { s1: 'idle', d1: 'thinking' } }), { ...one(PUSH), wakes: WAKES }, ON, [
    ['attach'], ['listeners'], ...quiet(), ['workflow-task', { projectId: 'p1', taskId: 'a', detail: 'It waits', waitingSessionId: 's1' }], ['listeners'], ['now', { activity: { s1: 'idle', d1: 'idle' } }], goes('idle', 'd1'), ['listeners'],
    ['workflow-task', { projectId: 'p1', taskId: 'a', detail: 'It waits again', waitingSessionId: 's1' }], wait(31_000, 1000)]],
  [world({ sessions: [session('s1', 'a'), design()], activity: { s1: 'idle', d1: 'thinking' } }), { ...one(PUSH), wakes: WAKES }, ON, [
    ['attach'], ['workflow-task', { projectId: 'p1', taskId: 'a', detail: 'It waits', waitingSessionId: 's1' }], ['now', { activity: { s1: 'idle', d1: 'idle' } }], goes('idle', 'd1'), ['listeners']]],
  // The task moves, goes, or is worked on.
  [world({ columns: { p1: [lane('doing', 0), lane('done', 1)] } }), { ...one(PUSH), wakes: WAKES }, ON, [
    ['attach'], emits('plan-exit', 's1'), changes(), wait(6000), ['now', { tasks: { p1: [task('a', { swimlane_id: 'done' })] }, visits: { 'a in done': 'auto-move' } }], changes(), wait(6000), ['now', { visits: { 'a in done': 'renderer' }, tasks: { p1: [task('a', { swimlane_id: 'doing' })] } }], changes(), wait(6000)]],
  [world(), { ...one(PUSH), wakes: WAKES }, ON, [['attach'], emits('plan-exit', 's1'), ['now', { tasks: { p1: 'gone' } }], changes(), wait(6000), ['now', { tasks: { p1: [] } }], changes(), wait(6000)]],
  [world(), { ...one(PUSH), wakes: WAKES }, ON, [['attach'], emits('plan-exit', 's1'), wait(1000), emits('turn-ended', { sessionId: 's1', taskId: 'a', projectId: 'p1', agentSessionId: null, isolatedSwimlaneId: null, turnStartedAt: 500, workSerial: 1, anchor: null }), wait(6000)]],
  [world(), { ...one(PUSH), wakes: WAKES }, ON, [['attach'], emits('exit', 's1', 1, false), emits('session-changed', 's2', session('s2', 'a')), wait(6000)]],
  // A start that takes long.
  [world(), { ...one(PUSH), wakes: WAKES }, ON, [['attach'], ['words', 'b', 'Creating worktree...'], wait(9000), ['words', 'z', 'Creating worktree...'], wait(9000)]],
  [world({ tasks: { p1: 'gone', p2: [task('b')] } }), { ...one(PUSH), wakes: WAKES }, ON, [['attach'], ['words', 'b', 'Creating worktree...'], ['dispose'], wait(9000)]],
  // A workflow and an automation.
  [world(), { ...one(PUSH), wakes: WAKES }, ON, [['attach'], ['workflow-task', { projectId: 'p1', taskId: 'a', detail: 'Pick one' }], ['workflow-task', { projectId: 'p2', taskId: 'gone', detail: 'Pick one' }],
    ['workflow-complete', { projectId: 'p1', workflowId: 'w1', title: 'All of it', taskCount: 3 }], ['automation', { title: 'Look', body: 'It is done', projectId: 'p2', taskId: 'b' }], ['dispose'], ['workflow-complete', { projectId: 'p1', workflowId: 'w2', title: 'x', taskCount: 3 }],
    ['workflow-task', { projectId: 'p1', taskId: 'a', detail: 'x' }], ['automation', { title: 'x', body: 'x', projectId: 'p2', taskId: 'b' }], emits('plan-exit', 's1')]],
  // The phone is gone from the list, so nothing can be sealed for it.
  [world(), { ...one(PUSH), wakes: { 'phone-2': {} } }, ON, [['attach'], emits('plan-exit', 's1')]],
];

export default {
  'service-links': { call: runService, files: filesOf, inputs: linkCases },
  'service-pairing': { call: runService, files: filesOf, inputs: pairingCases },
  'service-push': { call: runService, files: filesOf, inputs: pushCases },
};
