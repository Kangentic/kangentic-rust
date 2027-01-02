// Records what `src/preload/preload.ts` sends and hears. Run it from the repository's root:
//
//   node crates/shared/window-api/fixtures/record-preload.mts           writes the recordings
//   node crates/shared/window-api/fixtures/record-preload.mts --check   fails when one is out of date
//   ... --newer --original <folder>   the messages that 0.74.0 does not have, from a clone of the desktop repo, into newer/
//
// scripts/port-record.mjs refuses anything that uses `electron`, and this file is nothing else. So it
// runs here, whole and unchanged, with an `ipcRenderer` that writes down each call and sends nothing.
import fs from 'node:fs';
import path from 'node:path';
import { parseArgs } from 'node:util';
import esbuild from 'esbuild';
import ts from 'typescript';

type AnyFunction = (...values: unknown[]) => unknown;
type Case = { input: unknown[]; output: unknown };
interface Sent { kind: string; channel: string; given: unknown[] }

const fixtures = import.meta.dirname;
const { values: { check, newer, original } } = parseArgs({
  options: { check: { type: 'boolean', default: false }, newer: { type: 'boolean', default: false }, original: { type: 'string' } },
});
if (newer !== Boolean(original)) throw new Error('--newer needs --original <a clone of the desktop repo>, and nothing else takes one');
const ownRoot = path.resolve(fixtures, '../../../..');
const root = original ? path.resolve(original) : ownRoot;
const NOW = '2026-01-02T03:04:05.678Z';

const bundle = await esbuild.build({
  entryPoints: [path.join(root, 'src/preload/preload.ts')],
  absWorkingDir: root,
  // A clone has no libraries of its own.
  nodePaths: [path.join(ownRoot, 'node_modules')],
  bundle: true,
  write: false,
  platform: 'node',
  format: 'cjs',
  external: ['electron'],
  metafile: true,
  // The development build, which has every method. What the flag adds is read from `dev` alone.
  define: { __KANGENTIC_DEV__: 'true' },
  plugins: [{
    name: 'no-devtools',
    setup(builder) {
      // The one file of another task. It is told apart by its name in the recording.
      builder.onLoad({ filter: /install-globals\.ts$/ }, () => ({
        contents: 'export const installDevtoolsPreloadHooks = () => window.devtools();',
      }));
    },
  }],
});
const code = bundle.outputFiles[0].text;
const sources = Object.keys(bundle.metafile.inputs)
  .map((file) => file.replaceAll('\\', '/'))
  .filter((file) => file.startsWith('src/') && !file.includes('install-globals'))
  .sort();

/** `undefined` as port-record.mjs writes it, so the tests read both kinds of recording alike. */
function plain(value: unknown): unknown {
  if (value === undefined) return { $js: 'undefined' };
  if (Array.isArray(value)) return value.map(plain);
  if (value === null || typeof value !== 'object') return value;
  return Object.fromEntries(Object.entries(value).map(([key, member]) => [key, plain(member)]));
}

function start(options: { commandLine?: string[]; versions?: Record<string, string>; answers?: unknown; href?: string } = {}) {
  const sent: Sent[] = [];
  const steps: string[] = [];
  const logged: unknown[] = [];
  const listeners = new Map<string, Set<AnyFunction>>();
  const windowListeners = new Map<string, AnyFunction>();
  const note = (kind: string) => (channel: string, ...given: unknown[]) => {
    sent.push({ kind, channel, given });
    return Promise.resolve('answers' in options ? options.answers : '""');
  };
  let api: Record<string, unknown> = {};
  const electron = {
    contextBridge: { exposeInMainWorld: (_name: string, value: Record<string, unknown>) => { api = value; } },
    webUtils: { getPathForFile: () => 'path' },
    ipcRenderer: {
      invoke: note('Invoke'),
      send: note('Send'),
      sendSync: note('SendSync'),
      on: (channel: string, listener: AnyFunction) => {
        if (!listeners.has(channel)) listeners.set(channel, new Set());
        listeners.get(channel)?.add(listener);
      },
      removeListener: (channel: string, listener: AnyFunction) => listeners.get(channel)?.delete(listener),
    },
  };
  const window = {
    addEventListener: (type: string, listener: AnyFunction) => { steps.push(type); windowListeners.set(type, listener); },
    location: { href: options.href ?? 'app://window' },
    devtools: () => steps.push('devtools'),
  };
  class HeldDate extends Date {
    constructor() { super(NOW); }
  }
  const process = {
    argv: ['app', ...(options.commandLine ?? [])],
    platform: 'win32',
    arch: 'x64',
    versions: options.versions ?? { electron: '45.0.0', node: '24.0.0', chrome: '148.0.0' },
  };
  const run = new Function('require', 'module', 'exports', 'window', 'process', 'console', 'Date', code);
  run((name: string) => {
    if (name !== 'electron') throw new Error(`the preload asked for ${name}`);
    return electron;
  }, { exports: {} }, {}, window, process, { error: (...values: unknown[]) => logged.push(values[0]) }, HeldDate);
  const push = (channel: string, ...values: unknown[]) => {
    for (const listener of [...(listeners.get(channel) ?? [])]) listener({ ports: [] }, ...values);
  };
  /** Hands over a line to the terminals and gives back how the host speaks on it. */
  const connect = () => {
    let hear: AnyFunction = () => undefined;
    const port = { addEventListener: (_type: string, listener: AnyFunction) => { hear = listener; }, start: () => undefined };
    for (const listener of listeners.get('pty:port') ?? []) listener({ ports: [port] });
    return (data: unknown) => hear({ data });
  };
  return { api, sent, steps, logged, listeners, windowListeners, push, connect };
}

function methods(owner: Record<string, unknown>, prefix = ''): Array<[string, unknown]> {
  return Object.entries(owner).flatMap(([name, member]) => (member && typeof member === 'object' && !Array.isArray(member)
    ? methods(member as Record<string, unknown>, `${prefix}${name}.`)
    : [[`${prefix}${name}`, member] as [string, unknown]]));
}
const at = (api: unknown, method: string) =>
  method.split('.').reduce((owner, name) => (owner as Record<string, unknown>)[name], api) as AnyFunction;

/** Lets every promise that can settle do so. */
const settle = () => new Promise((resolve) => { setImmediate(resolve); });

const calls: Case[] = [];
const pushes: Case[] = [];
const withoutMessage: Case[] = [];
for (const [method, member] of methods(start().api)) {
  if (typeof member !== 'function') {
    withoutMessage.push({ input: [method], output: typeof member });
    continue;
  }
  const isPush = /(^|\.)on[A-Z]/.test(method);
  if (!isPush) {
    // The compiled function names each parameter the original declares, optional ones too.
    const labels = Array.from({ length: member.length }, (_, index) => `argument ${index}`);
    const outcomes = await Promise.all([labels, []].map(async (values) => {
      const { api, sent } = start();
      sent.length = 0;
      const answer = at(api, method)(...values);
      // A terminal's earlier output waits for a port that never comes, and fonts for a window.
      if (answer instanceof Promise) answer.catch(() => undefined);
      await settle();
      return sent;
    }));
    const [[whole], [bare]] = outcomes;
    if (outcomes.some((sent) => sent.length > 1)) throw new Error(`${method} sends more than one message`);
    if (whole) calls.push({ input: [method], output: { ...whole, bare: bare.given } });
    else withoutMessage.push({ input: [method], output: 'function' });
    continue;
  }
  // These two are held until the first subscriber, and only in the window they are for.
  const kind = { 'browser.onNavigateRequest': 'browser', 'popOut.onCommandTerminalReveal': 'command-terminal' }[method];
  const descriptor = Buffer.from(JSON.stringify({ kind, params: {} })).toString('base64');
  const { api, sent, listeners, push } = start({ commandLine: kind ? [`--kangentic-popout=${descriptor}`] : [] });
  const before = new Map([...listeners].map(([channel, callbacks]) => [channel, callbacks.size]));
  sent.length = 0;
  const heard: unknown[][] = [];
  const stop = at(api, method)((...values: unknown[]) => { heard.push(values); }) as () => void;
  const channel = kind
    ? { browser: 'browser:navigateRequest', 'command-terminal': 'popOut:commandTerminalReveal' }[kind]
    : [...listeners.keys()].find((name) => (listeners.get(name)?.size ?? 0) > (before.get(name) ?? 0));
  if (!channel || !listeners.has(channel)) {
    withoutMessage.push({ input: [method], output: 'function' });
    continue;
  }
  const labels = Array.from({ length: 6 }, (_, index) => `argument ${index}`);
  push(channel, ...labels);
  push(channel);
  stop();
  push(channel, ...labels);
  if (heard.length !== 2) throw new Error(`${method} was called ${heard.length} times`);
  pushes.push({ input: [method], output: { channel, heard: heard[0], bare: heard[1], sent } });
}

// Each agent input is answered once every callback of that subscriber has run, thrown or not.
const agentInput: Case[] = [];
for (const [webContentsId, active, reason, throws] of [
  [7, true, 'typing', false], [7, true, undefined, false], [7, true, null, true], [7, false, 'typing', false], [7, false, null, true],
] as const) {
  const { api, sent, push } = start();
  sent.length = 0;
  let heard: unknown[] = [];
  at(api, 'browser.onAgentInput')((...values: unknown[]) => { heard = values; if (throws) throw new Error('no pane'); });
  push('browser:agentInput', webContentsId, active, reason);
  agentInput.push({
    input: [webContentsId, active, reason, throws],
    output: { heard, sent: sent.filter((message) => message.channel !== 'diagnostics:crashReport') },
  });
}

// What a window reads from its command line.
const base64 = (text: string) => Buffer.from(text).toString('base64');
const popOut = (descriptor: unknown) => `--kangentic-popout=${base64(JSON.stringify(descriptor))}`;
const taskParams = { taskId: 'task-1', projectId: 'project-1' };
const windowStart: Case[] = [];
for (const commandLine of [
  [],
  ['--other', '--kangentic-error-reporting'],
  [popOut({ kind: 'browser', params: taskParams })],
  [popOut({ kind: 'command-terminal', params: { projectId: 'project-1', projectName: 'Café 🚀' } })],
  [popOut({ kind: 'stats', params: {} }), popOut({ kind: 'monitor', params: {} })],
  ['--kangentic-popout='],
  ['--kangentic-popout=%%%'],
  [`--kangentic-popout=${base64('{"kind":')}`],
  [popOut({ kind: 'stats', params: {} }).replace(/=+$/, '')],
  // Padding that is not whole, or too much. The first is the one before with one of its two signs.
  [popOut({ kind: 'stats', params: {} }).replace(/=+$/, '=')],
  [popOut({ kind: 'stats', params: {} }).replace(/=*$/, '====')],
  [popOut({ kind: 'stats', params: {} }).replace(/(.{8})$/, ' \n\t$1')],
  ['--kangentic-popout-warm=changes-file'],
  ['--kangentic-popout-warm=command-terminal'],
  ['--kangentic-popout-warm='],
  ['--kangentic-locale=de'],
  ['--kangentic-locale=zh-CN', popOut({ kind: 'shell', params: taskParams })],
  ['--kangentic-ephemeral', `--kangentic-preview-task-title=${base64('Größe 🎨 anpassen')}`],
  ['--kangentic-preview-task-title='],
  [`--kangentic-preview-task-title=${base64('\ufeffa title')}`],
  ['--kangentic-preview-task-title=/w=='],
]) {
  const { api, listeners } = start({ commandLine });
  windowStart.push({
    input: [commandLine],
    output: {
      popOut: at(api, 'popOut.getDescriptor')(),
      warmKind: at(api, 'popOut.warmKind'),
      locale: at(api, 'language.getBootLocale')(),
      errorReporting: at(api, 'analytics.errorReportingEnabled'),
      isEphemeralPreview: at(api, 'dev.isEphemeralPreview'),
      previewTaskTitle: at(api, 'dev.previewTaskTitle'),
      holdsNavigateRequests: listeners.has('browser:navigateRequest'),
      holdsCommandTerminalReveals: listeners.has('popOut:commandTerminalReveal'),
    },
  });
}

// The first pages of a window built ahead of its use.
const adoption: Case[] = [];
for (const [warmKind, adopted] of [
  ['browser', null],
  ['browser', { descriptor: { kind: 'browser', params: taskParams }, seed: { a: 1 } }],
  ['command-terminal', { descriptor: { kind: 'command-terminal', params: { projectId: 'project-1', projectName: 'Project' } } }],
  ['stats', { descriptor: { kind: 'command-terminal', params: { projectId: 'project-1', projectName: 'Project' } } }],
]) {
  const { api, listeners } = start({ commandLine: [`--kangentic-popout-warm=${warmKind}`], answers: adopted });
  const answer = await at(api, 'popOut.awaitAdoption')();
  adoption.push({
    input: [warmKind, adopted],
    output: {
      answer,
      popOut: at(api, 'popOut.getDescriptor')(),
      holdsNavigateRequests: listeners.has('browser:navigateRequest'),
      holdsCommandTerminalReveals: listeners.has('popOut:commandTerminalReveal'),
    },
  });
}

/** An error whose stack is the same on every computer. */
function failure(ErrorClass: ErrorConstructor, message: string, stack?: unknown): Error {
  const error = new ErrorClass(message);
  Object.defineProperty(error, 'stack', { value: stack === undefined ? `${error.name}: ${message}\n    at screen` : stack });
  return error;
}
const describe = (value: unknown) => (value instanceof Error
  ? { error: value.name, message: value.message, stack: value.stack }
  : { value, text: value === undefined ? undefined : String(value) });
const thrown: unknown[] = [
  failure(TypeError, 'x is not a function'), failure(RangeError, ''), failure(Error, 'no stack', null),
  'just text', '', 42, null, undefined, { stack: 'a stack of its own' }, { stack: 7 }, {},
];
const crashRecords: Case[] = [];
const record = (sent: Sent[]) => sent.find((message) => message.channel === 'diagnostics:crashReport')?.given[0];
for (const error of thrown) {
  for (const [message, filename] of [['Uncaught problem', 'app://window/index.js'], ['', ''], [undefined, undefined]]) {
    const { sent, windowListeners } = start();
    windowListeners.get('error')?.({ message, filename, lineno: 3, colno: 14, error });
    crashRecords.push({ input: ['error', { message, filename, line: 3, column: 14 }, describe(error)], output: record(sent) });
  }
  const rejected = start();
  rejected.windowListeners.get('unhandledrejection')?.({ reason: error });
  crashRecords.push({ input: ['rejection', null, describe(error)], output: record(rejected.sent) });
  const pushed = start();
  at(pushed.api, 'config.onChanged')(() => { throw error; });
  pushed.push('config:changed');
  crashRecords.push({ input: ['push', 'config.onChanged', describe(error)], output: record(pushed.sent) });
}
// A terminal's output comes on its own line, and its listener is guarded like any other.
const terminal = start();
const others: unknown[] = [];
const terminalError = failure(TypeError, 'no terminal');
at(terminal.api, 'sessions.onData')(() => { throw terminalError; });
at(terminal.api, 'sessions.onData')((...values: unknown[]) => { others.push(values); });
terminal.connect()({ type: 'data', sessionId: 'session-1', data: 'text' });
const dataListener: Case[] = [{
  input: [describe(terminalError)],
  output: { record: record(terminal.sent), logged: terminal.logged, others },
}];
const bareWindow = start({ versions: {}, href: '' });
bareWindow.windowListeners.get('unhandledrejection')?.({ reason: 'no versions' });
const bareWindowCase: Case[] = [{ input: [describe('no versions')], output: record(bareWindow.sent) }];

// What each method takes and gives, as `ElectronAPI` in types.ts declares it. For a push it is what its
// callback takes.
const signatures: Case[] = [];
const typesFile = 'src/shared/types.ts';
const types = ts.createSourceFile(typesFile, fs.readFileSync(path.join(root, typesFile), 'utf8'), ts.ScriptTarget.Latest, true);
/** A name, or `{ list }`, `{ maybe }`, `{ map }`, or `{ inline }` for a type written out in place. */
function shape(type: ts.TypeNode): unknown {
  if (ts.isParenthesizedTypeNode(type) || ts.isTypeOperatorNode(type)) return shape(type.type);
  if (ts.isArrayTypeNode(type)) return { list: shape(type.elementType) };
  if (ts.isUnionTypeNode(type)) {
    const rest = type.types.filter((part) => !['null', 'undefined'].includes(part.getText()));
    if (rest.length === 1) return { maybe: shape(rest[0]) };
  }
  if (ts.isTypeReferenceNode(type) && type.typeArguments) {
    const name = type.typeName.getText();
    if (name === 'Promise') return shape(type.typeArguments[0]);
    if (name === 'Record') return { map: type.typeArguments.map(shape) };
  }
  const text = type.getText().replace(/\s+/g, ' ');
  return /^\w+$/.test(text) ? text : { inline: text };
}
const takes = (parameters: readonly ts.ParameterDeclaration[]) => parameters.map((parameter) => {
  if (!parameter.type) throw new Error(`${parameter.getText()} has no type`);
  return { name: parameter.name.getText(), optional: Boolean(parameter.questionToken), type: shape(parameter.type) };
});
function declare(members: readonly ts.TypeElement[], prefix: string) {
  for (const member of members) {
    const method = `${prefix}${member.name?.getText()}`;
    let type = ts.isPropertySignature(member) ? member.type : undefined;
    if (type && ts.isParenthesizedTypeNode(type)) type = type.type;
    if (type && ts.isTypeLiteralNode(type)) { declare(type.members, `${method}.`); continue; }
    const signature = type && ts.isFunctionTypeNode(type) ? type : ts.isMethodSignature(member) ? member : null;
    if (!signature?.type) continue;
    let callback = /(^|\.)on[A-Z]/.test(method) ? signature.parameters[0].type : undefined;
    if (callback && ts.isParenthesizedTypeNode(callback)) callback = callback.type;
    signatures.push({
      input: [method],
      output: callback && ts.isFunctionTypeNode(callback)
        ? { takes: takes(callback.parameters), gives: null }
        : { takes: takes(signature.parameters), gives: shape(signature.type) },
    });
  }
}
ts.forEachChild(types, (node) => {
  if (ts.isInterfaceDeclaration(node) && node.name.text === 'ElectronAPI') declare(node.members, '');
});

/** The cases of a method that the recording of 0.74.0 does not have. */
function onlyNewer(name: string, cases: Case[]): Case[] {
  const recorded = JSON.parse(fs.readFileSync(path.join(fixtures, `${name}.json`), 'utf8')) as { cases: Case[] };
  const known = new Set(recorded.cases.map((one) => one.input[0]));
  return cases.filter((one) => !known.has(one.input[0]));
}
const recordings: Record<string, Case[]> = newer ? {
  'preload-calls': onlyNewer('preload-calls', calls),
  'preload-pushes': onlyNewer('preload-pushes', pushes),
  'preload-signatures': onlyNewer('preload-signatures', signatures),
} : {
  'preload-calls': calls,
  'preload-pushes': pushes,
  'preload-without-message': withoutMessage,
  'preload-agent-input': agentInput,
  'preload-window-start': windowStart,
  'preload-adoption': adoption,
  'preload-crash-records': crashRecords,
  'preload-crash-record-bare': bareWindowCase,
  'preload-data-listener': dataListener,
  'preload-start-order': [{ input: [], output: start().steps }],
  'preload-signatures': signatures,
};
const folder = newer ? path.join(fixtures, 'newer') : fixtures;
fs.mkdirSync(folder, { recursive: true });
for (const [name, cases] of Object.entries(recordings)) {
  const lines = cases.map((one) => `    ${JSON.stringify(plain(one))}`).join(',\n');
  const from = name === 'preload-signatures' ? [typesFile] : sources;
  const recording = `{\n  "sources": ${JSON.stringify(from)},\n  "cases": [\n${lines}\n  ]\n}\n`;
  const written = path.join(folder, `${name}.json`);
  if (!check) fs.writeFileSync(written, recording);
  else if (fs.readFileSync(written, 'utf8').replaceAll('\r\n', '\n') !== recording) throw new Error(`${name} is out of date`);
  console.log(`${name}: ${cases.length} cases`);
}
