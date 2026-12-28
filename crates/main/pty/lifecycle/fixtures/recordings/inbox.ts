import fs from 'node:fs';
import { VirtualTime, settle } from '../../../../activity-engine/tracking/fixtures/record/virtual-time';
import backgroundShellHint from '../../../../../../src/main/agent/background-shell-hint-bridge';
import browserPolicy from '../../../../../../src/main/agent/browser-policy-bridge';
import designEdit from '../../../../../../src/main/agent/design-edit-bridge';
import eventBridge from '../../../../../../src/main/agent/event-bridge';
import planApproval from '../../../../../../src/main/agent/plan-approval-bridge';
import { FileWatcher } from '../../../../../../src/main/pty/readers/file-watcher';
import { WslHookInbox, fixedReplyOf } from '../../../../../../src/main/pty/readers/wsl-hook-inbox';
import { setWslTransportFailureSink } from '../../../../../../src/main/pty/readers/wsl-transport-report';

const START = 1_700_000_000_000;
const SESSION = '/project/sessions/one';
const HOOKS = `${SESSION}/wsl-hooks`;
const EVENTS = `${SESSION}/events.jsonl`;

/** A path counts from the session's folder. */
type Step =
  | ['start' | 'close' | 'drain' | 'signal'] | ['wait', number] | ['publish', string, string] | ['delete', string]
  /** The oldest relay that waits gets this answer. */
  | ['answer', string]
  /** Every call on the file fails with this from now on, or works again. */
  | ['break', string, 'ENOENT' | 'EACCES' | null];

const WORDS = { ENOENT: 'entity not found', EACCES: 'permission denied' };

const story = async (steps: Step[]) => {
  const disk = (globalThis as unknown as { portRecordFiles: { files: Map<string, Buffer>; folders: Set<string> } }).portRecordFiles;
  const broken = new Map<string, 'ENOENT' | 'EACCES'>();
  const check = (path: string): void => {
    const code = broken.get(path);
    if (code) throw Object.assign(new Error(WORDS[code]), { code });
  };
  const checked = (target: Map<string, unknown> | Set<string>, names: string[]) => {
    for (const name of names) {
      const real = (target as unknown as Record<string, (...values: unknown[]) => unknown>)[name].bind(target);
      Object.assign(target, { [name]: (path: string, ...rest: unknown[]) => { check(path); return real(path, ...rest); } });
    }
  };
  checked(disk.files, ['get', 'set', 'delete']);
  checked(disk.folders, ['has']);
  for (const folder of ['inbox', 'requests', 'responses']) fs.mkdirSync(`${HOOKS}/${folder}`, { recursive: true });

  const time = new VirtualTime();
  const restore = time.install();
  const bridges = { backgroundShellHint: { ...backgroundShellHint }, browserPolicy: { ...browserPolicy }, designEdit: { ...designEdit }, eventBridge: { ...eventBridge }, planApproval: { ...planApproval } };
  const watching = FileWatcher.prototype as unknown as { setupWatcher: () => void };
  const { setupWatcher } = watching;
  const realWarn = console.warn;
  let calls: unknown[] = [];
  const log = (...entry: unknown[]) => { calls.push(entry); };
  const answers: Array<(answer: string) => void> = [];
  const reply = (kind: string) => (spec: string, input: string) => {
    log(kind, spec, input);
    return input === 'none' ? null : `${kind} for ${input}`;
  };
  const texts = () => new Map([...disk.files.keys()].filter((path) => !broken.has(path)).map((path) => [path, String(disk.files.get(path))]));
  /** A drain can wait on more than `settle` runs. */
  const quiet = async () => { for (let turn = 0; turn < 20; turn += 1) await settle(); };
  try {
    time.now = START;
    time.advance(0);
    console.warn = (...parts: unknown[]) => { calls.push(parts.map(String).join(' ')); };
    watching.setupWatcher = function setup(this: { watcher: unknown }) { this.watcher = { close: () => undefined }; };
    const reported = new Set<string>();
    setWslTransportFailureSink({
      report: (error, options) => {
        const entry = `report ${options?.tags?.stage} ${(error as Error).name}`;
        if (!reported.has(entry)) calls.push(entry);
        reported.add(entry);
        return true;
      },
    });
    Object.assign(eventBridge, {
      transformHookEvent: ({ eventType, directives, input, now, logError }: { eventType: string; directives: string[]; input: string; now: number; logError: (message: string) => void }) => {
        log('event', eventType, directives, input, now);
        if (input === 'bad') logError('malformed directive: x');
        const line = JSON.stringify({ ts: now, type: eventType });
        return { none: [], two: [line, '{"second":true}'] }[input] ?? [line];
      },
    });
    Object.assign(backgroundShellHint, { backgroundShellHintReply: reply('hint') });
    Object.assign(browserPolicy, { browserPolicyReply: reply('policy') });
    Object.assign(designEdit, { designEditReply: reply('edit') });
    Object.assign(planApproval, {
      planApprovalAnswer: ({ encodedSpec, input, readDecision, now }: { encodedSpec: string; input: string; readDecision: () => unknown; now: number }) => {
        log('plan', encodedSpec, input, readDecision(), now);
        if (input === 'throws') throw new Error('malformed spec');
        return input === 'none' ? null : { marker: { ts: now, type: 'plan_approval_sent', detail: 'to\u00e9' }, reply: 'approved' };
      },
    });
    const inbox = new WslHookInbox({
      sessionDirectory: SESSION,
      eventsOutputPath: EVENTS,
      onAppended: () => log('appended'),
      relayMcp: ({ argument, body, signal }) => new Promise((resolve) => {
        log('relay', argument, body);
        const place = answers.push(resolve) - 1;
        signal?.addEventListener('abort', () => {
          if (!answers[place]) return;
          log('relay ends');
          resolve('');
        });
      }),
    });
    const told: unknown[] = [];
    let before = texts();
    for (const step of steps) {
      if (step[0] === 'start') inbox.start();
      else if (step[0] === 'close') inbox.close();
      else if (step[0] === 'drain') inbox.drainSync();
      else if (step[0] === 'signal') (inbox as unknown as { watcher: { onWatcherEvent: () => void } | null }).watcher?.onWatcherEvent();
      else if (step[0] === 'publish') fs.writeFileSync(`${SESSION}/${step[1]}`, step[2]);
      else if (step[0] === 'delete') fs.rmSync(`${SESSION}/${step[1]}`);
      else if (step[0] === 'answer') {
        const place = answers.findIndex(Boolean);
        const answer = answers[place];
        delete answers[place];
        answer(step[1]);
      } else if (step[0] === 'break') {
        if (step[2]) broken.set(`${SESSION}/${step[1]}`, step[2]);
        else broken.delete(`${SESSION}/${step[1]}`);
      }
      await quiet();
      for (let passed = 0; step[0] === 'wait' && passed < step[1]; passed += 1) {
        await time.advanceAsync(1);
        await quiet();
      }
      const after = texts();
      const paths = [...new Set([...before.keys(), ...after.keys()])].filter((path) => before.get(path) !== after.get(path)).sort();
      told.push({ calls, files: paths.map((path) => [path.slice(SESSION.length + 1), after.get(path) ?? null]) });
      calls = [];
      before = after;
    }
    return told;
  } finally {
    inboxCleanup();
  }

  function inboxCleanup(): void {
    watching.setupWatcher = setupWatcher;
    console.warn = realWarn;
    setWslTransportFailureSink(null);
    Object.assign(backgroundShellHint, bridges.backgroundShellHint);
    Object.assign(browserPolicy, bridges.browserPolicy);
    Object.assign(designEdit, bridges.designEdit);
    Object.assign(eventBridge, bridges.eventBridge);
    Object.assign(planApproval, bridges.planApproval);
    restore();
    delete (disk.files as unknown as Record<string, unknown>).get;
    delete (disk.files as unknown as Record<string, unknown>).set;
    delete (disk.files as unknown as Record<string, unknown>).delete;
    delete (disk.folders as unknown as Record<string, unknown>).has;
  }
};

const name = (number: number) => `176722560012345678${number}-7`;
const record = (head: string, argument = '', stdin = '{}') => `K1\n${head}\n${argument}\n${stdin}`;
const event = (number: number, head: string, argument = '', stdin = '{}'): Step => ['publish', `wsl-hooks/inbox/${name(number)}.rec`, record(head, argument, stdin)];
const request = (number: number, head: string, argument = '', stdin = '{}'): Step => ['publish', `wsl-hooks/requests/${name(number)}.req`, record(head, argument, stdin)];
const inbox = (file: string, text = record('prompt')): Step => ['publish', `wsl-hooks/inbox/${file}`, text];
const decision = (text: string): Step => ['publish', 'plan-approval.json', text];
const start: Step = ['start'];
const poll: Step = ['wait', 251];
const later: Step = ['wait', 750];
const RELAY = 'secret http://127.0.0.1:4100/mcp/p/s';
const ANSWER = '{"jsonrpc":"2.0","id":3,"result":{}}\n';
const RESPONSE = (number: number) => `wsl-hooks/responses/.${name(number)}.res.tmp`;

const stories: Step[][] = [
  // Started, stopped, and what is not started.
  [event(1, 'prompt'), ['delete', 'wsl-hooks/signal'], start, poll, ['drain'], ['close']],
  [event(1, 'prompt'), ['drain'], poll, start, start, ['close'], event(2, 'idle'), start, ['drain'], ['signal'], poll],
  [start, poll, ['signal'], ['wait', 1], ['close'], ['close']],
  // Events: their time, order and directives.
  [event(2, 'prompt', 'a:b  c:d '), event(1, 'tool_start', '', 'line one\nline two'), start],
  [event(1, ''), event(2, 'x', '', 'none'), event(3, 'x', '', 'two'), event(4, 'x', '', 'bad'), start],
  [event(1, 'x', '', 'none'), start, poll],
  [inbox('.hidden.rec'), inbox('other.txt'), inbox('123-1.rec'), inbox('B.rec'), inbox('a.rec'), inbox('\u00e9.rec'), start, poll],
  [inbox(`${name(1)}.rec`, 'this is not a hook record'), inbox(`${name(2)}.rec`, 'K1\nprompt\n'), inbox(`${name(3)}.rec`, 'K2\nprompt\n\n{}'), inbox(`${name(4)}.rec`, ''), inbox(`${name(5)}.rec`, 'K1\nprompt\n\n'), start],
  // Told by the watch, or found by the poll.
  [start, event(1, 'prompt'), ['signal'], ['wait', 1], event(2, 'idle'), poll, later],
  [start, event(1, 'session_end'), ['drain'], poll], [start, ['drain'], event(1, 'x', '', 'none'), ['drain']],
  // The events file or a record refuses.
  [['break', 'events.jsonl', 'EACCES'], event(1, 'prompt'), event(2, 'session_end'), start, poll, ['drain'], ['drain'], ['break', 'events.jsonl', null], poll, event(3, 'idle'), poll],
  [['break', 'events.jsonl', 'ENOENT'], event(1, 'prompt'), start, poll, ['break', 'events.jsonl', 'EACCES'], poll, ['break', 'events.jsonl', 'ENOENT'], poll, ['break', 'events.jsonl', null], poll, event(2, 'prompt'), ['break', 'events.jsonl', 'ENOENT'], poll],
  [event(1, 'prompt'), event(2, 'idle'), ['break', `wsl-hooks/inbox/${name(1)}.rec`, 'EACCES'], start, poll, ['drain'], ['break', `wsl-hooks/inbox/${name(1)}.rec`, null], poll],
  [event(1, 'prompt'), ['break', 'events-bridge.error.log', 'EACCES'], inbox(`${name(2)}.rec`, 'junk'), start],
  [event(1, 'prompt'), ['break', 'wsl-hooks/inbox', 'EACCES'], start, ['drain'], poll, ['break', 'wsl-hooks/inbox', null], poll],
  // Requests.
  [request(1, 'background-shell-hint', 'spec', 'one'), request(2, 'background-shell-hint', 'spec', 'none'), request(3, 'browser-policy', 'spec', 'two'), request(4, 'design-edit', 'spec', 'three'), start],
  [request(4, 'browser-policy', 'a b', 'none'), request(3, 'design-edit', '', 'none'), start, poll],
  [request(1, 'session-start-context', Buffer.from('{"reply":{"b":1,"a":[2]}}').toString('base64'), ''), request(2, 'session-start-context', 'e30='), start],
  [request(1, 'no-such-kind'), request(2, ''), ['publish', `wsl-hooks/requests/${name(3)}.req`, 'this is not a hook request'], start],
  [['publish', 'wsl-hooks/requests/plain.req', record('browser-policy', 's', 'x')], ['publish', 'wsl-hooks/requests/.dot.req', record('browser-policy')], ['publish', 'wsl-hooks/requests/a.rec', record('browser-policy')], start, poll],
  [request(1, 'design-edit', 's', 'x'), event(2, 'prompt'), start], [start, request(1, 'design-edit', 's', 'x'), ['drain'], ['signal'], ['wait', 1]],
  // The plan.
  [request(1, 'plan-approval', 'spec', 'plan'), start], [decision('{"approve":true,"mode":"acceptEdits"}'), request(1, 'plan-approval', 'spec', 'plan'), event(2, 'idle'), start],
  [decision('{not json'), request(1, 'plan-approval', 'spec', 'none'), start], [decision('[1.0,null]'), request(1, 'plan-approval', 'spec', 'throws'), start],
  [decision('true'), ['break', 'events.jsonl', 'EACCES'], request(1, 'plan-approval', 'spec', 'plan'), start], [['break', 'events.jsonl', 'ENOENT'], request(1, 'plan-approval', 'spec', 'plan'), start],
  [['break', 'plan-approval.json', 'EACCES'], request(1, 'plan-approval', 'spec', 'plan'), start],
  // An answer that cannot be written.
  [['break', RESPONSE(1), 'EACCES'], request(1, 'browser-policy', 's', 'x'), start, poll], [['break', RESPONSE(1), 'ENOENT'], request(1, 'browser-policy', 's', 'x'), start],
  [['break', `wsl-hooks/requests/${name(1)}.req`, 'EACCES'], request(2, 'browser-policy', 's', 'x'), start, poll],
  // Messages for the MCP server.
  [request(1, 'mcp', RELAY, '{"id":3}'), request(2, 'browser-policy', 's', 'x'), event(3, 'prompt'), start, poll, ['signal'], ['wait', 1], ['answer', ANSWER], poll],
  [request(1, 'mcp', RELAY, 'a'), request(2, 'mcp', RELAY, 'b'), start, ['answer', ''], ['answer', ANSWER], request(1, 'mcp', RELAY, 'c'), poll, ['answer', ANSWER]],
  [request(1, 'mcp', RELAY, 'a'), start, request(1, 'mcp', RELAY, 'again'), poll, ['answer', ANSWER], poll],
  [request(1, 'mcp', RELAY, 'a'), start, ['close'], request(2, 'mcp', RELAY, 'b'), poll],
  [request(1, 'mcp', RELAY, 'a'), ['break', RESPONSE(1), 'EACCES'], start, ['answer', ANSWER]],
];

const encode = (text: string): string => Buffer.from(text).toString('base64');
const reply = encode('{"reply":{"hookSpecificOutput":{"hookEventName":"SessionStart","additionalContext":"caf\u00e9 \u{1F600}"}}}');
const specs = [
  reply, reply.replace(/=+$/, ''), reply.replaceAll('+', '-').replaceAll('/', '_'), `${reply.slice(0, 20)}\n ${reply.slice(20)}`, `${reply}====junk`, reply.slice(0, -5), `*${reply}`,
  '!!!not base64 or json!!!', '', ...['{not json', '{}', '{"reply":"text"}', '{"reply":null}', '{"reply":7}', '{"reply":true}', '{"reply":[]}', '{"reply":[1,{"a":null}]}', '{"reply":{}}', 'null', '42', '"reply"', '[{"reply":{}}]',
    '{"reply":{"b":1.0,"10":1e21,"2":12345678901234567890,"a":-0,"c":"\\u2028\\u00e9\\/"}}', '{"reply":{"a":1},"reply":{"a":2}}', '\ufeff{"reply":{}}', ' {"reply" : { } }\n'].map(encode),
  Buffer.from([0x7b, 0x22, 0x72, 0x65, 0x70, 0x6c, 0x79, 0x22, 0x3a, 0x7b, 0x22, 0x61, 0x22, 0x3a, 0x22, 0xff, 0xe2, 0x82, 0x22, 0x7d, 0x7d]).toString('base64'),
];

export const recordings = {
  'wsl-fixed-reply': { call: fixedReplyOf, inputs: specs.map((spec) => [spec] as [string]) },
  'wsl-hook-inbox': {
    call: story, inputs: stories.map((steps) => [steps] as [Step[]]), platform: 'win32',
    files: { [EVENTS]: '', [`${HOOKS}/signal`]: '' },
  },
};
