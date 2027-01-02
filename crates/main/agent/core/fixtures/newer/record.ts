// What the desktop app at d1b1d8652 does, which is newer than 0.74.0. Record it with `--original <clone>`.
import '../../../mcp-http/fixtures/record/no-builtin-modules';
import '../http-listener';
import { takeAwayDisk } from '../../../mcp-http/fixtures/record/empty-disk';
import { PLACE_TOOLS } from '../../../mcp-http/fixtures/record/newer-tools';
import { claudeEvents, context, directive, hookEvent, long, one } from '../recordings/hooks';
import { HELLO, LIST, SCENES, served, type Scene } from '../recordings/server';

takeAwayDisk();

const greetings = SCENES.map((scene): Scene => ({ ...scene, posts: scene.posts.filter(([, message]) => message === HELLO) }));

/** The tools that 0.74.0 does not have, for each caller that asks for the list. */
async function placeTools(scene: Scene): Promise<unknown> {
  const { answers } = await served(scene, () => 'told') as { answers: { names: string[] }[] };
  return answers.map(({ names }) => names.filter((name) => PLACE_TOOLS.includes(name)));
}
/** What each caller's calls tell their commands: an agent's own task says which board is meant. */
const calls = SCENES.filter((scene) => scene.posts.some(([, { params }]) => (params as { name?: string } | undefined)?.name === 'kangentic_run_automation'));
const lists = SCENES.slice(0, 1).map((scene): Scene => ({ ...scene, posts: scene.posts.filter(([, message]) => message === LIST) }));

const before = [
  directive('extractDetail', { fields: ['shell_id', 'command'], nested: 'tool_input' }),
  directive('setTypeWhen', { whenTool: 'Bash', nested: ['tool_input', 'run_in_background'], equals: 'true', to: 'background_shell_start' }),
];
const rule = { whenTool: 'Bash', nested: ['tool_input', 'command'] };
const mark = (tool_input: unknown, payload: object = rule, tool_name: unknown = 'Bash', directives = before) => (
  one('markCommandDetail', payload, context({ tool_name, tool_input }), directives));
const start = { run_in_background: true };
const output = (tool_response: unknown, payload: object = { field: 'path', nested: 'tool_response' }) => one('extractShellOutputPath', payload, context({ tool_response, path: '/beside.output' }));

// What Claude Code 2.1.358 sent as it started a command in the background, with the names and ids replaced: the desktop
// repo's `claude-posttooluse-background-output-path.jsonl`. The folder below `claude` is no name of the project.
const sent = (backgroundOutputPath: string): [string, unknown] => ['PostToolUse', {
  session_id: '00000000-0000-4000-8000-000000000001', cwd: 'C:\\Users\\dev\\probe\\project', permission_mode: 'auto', hook_event_name: 'PostToolUse', tool_name: 'Bash',
  tool_input: { command: 'echo start; sleep 3; echo done', description: 'Run echo start, sleep 3, echo done in background', run_in_background: true },
  tool_response: { stdout: '', stderr: '', interrupted: false, isImage: false, noOutputExpected: false, backgroundTaskId: 'be9prqggh', backgroundOutputPath },
  tool_use_id: 'toolu_01HhkMi4vkjy2TFcpY95ABJc', duration_ms: 124,
}];
const realPath = 'C:\\Users\\dev\\AppData\\Local\\Temp\\claude\\d2de7f4d8522912b\\00000000-0000-4000-8000-000000000001\\tasks\\be9prqggh.output';

export default {
  'server-instructions-of-callers': {
    call: (scene: Scene) => served(scene, (text) => text),
    now: '2026-08-04T12:00:00.000Z',
    inputs: greetings.filter((scene) => scene.posts.length > 0).map((scene): [Scene] => [scene]),
  },
  'calls-of-callers': { call: (scene: Scene) => served(scene, () => 'told'), now: '2026-08-04T12:00:00.000Z', inputs: calls.map((scene): [Scene] => [scene]) },
  'place-tools-of-callers': { call: placeTools, now: '2026-08-04T12:00:00.000Z', inputs: lists.map((scene): [Scene] => [scene]) },
  'hook-event': {
    call: hookEvent,
    inputs: [
      mark({ ...start, command: 'make' }), mark({ ...start, command: 'npm run dev' }), mark({ ...start, command: '' }), mark({ ...start, command: `${long(1999)}\u{1F600}x` }), mark({ ...start, command: long(3000) }),
      // No start, no detail, or the detail is something else.
      mark({ command: 'make' }), mark(start), mark({ ...start, command: 'make', shell_id: 'b1' }), mark({ ...start, command: 'b1', shell_id: 'b1' }), mark({ ...start, command: 7 }), mark({ ...start, command: null }),
      mark({ ...start, command: 'make' }, rule, 'PowerShell', [before[0], directive('setTypeWhen', { field: 'tool_name', equals: 'PowerShell', to: 'background_shell_start' })]),
      // Listed too early, so there is nothing to read yet.
      mark({ ...start, command: 'make' }, rule, 'Bash', []), mark({ ...start, command: 'make' }, rule, 'Bash', [before[1]]),
      ...['command', [], ['tool_input'], ['gone', 'command'], [0, 1], undefined].map((nested) => mark({ ...start, command: 'make' }, { ...rule, nested })),
      mark({ ...start, command: 'make' }, { nested: rule.nested }),
      one('markCommandDetail', { nested: ['a', 'b'] }, context({ a: { b: 'x' } }), [directive('setDetail', { value: 'x' }), directive('setTypeWhen', { field: 'gone', equals: 'undefined', to: 'background_shell_start' })]),
      one('markCommandDetail', { nested: ['a', '1'] }, context({ a: 'xy' }), [directive('setDetail', { value: 'y' }), directive('setTypeWhen', { field: 'gone', equals: 'undefined', to: 'background_shell_start' })]),
      one('markCommandDetail', { nested: ['a', '1'] }, context({ a: ['x', 'y'] }), [directive('setDetail', { value: 'y' }), directive('setTypeWhen', { field: 'gone', equals: 'undefined', to: 'background_shell_start' })]),
      ['background_shell_start', [directive('setDetail', { value: 'x' }), directive('markCommandDetail', rule)], 'broken'],
      ['background_shell_start', [directive('setDetail', { value: 'x' }), directive('markCommandDetail', rule)], ''],
      // A path is taken whole or not at all.
      ...['/tmp/b1.output', 'C:\\Temp\\\u{1F600} b1.output', long(1999), long(2000), long(2001), `${long(1999)}\u{1F600}`, `${long(1998)}\u{1F600}`, '', 7, null, true, ['/a'], undefined].map((path) => output({ path })),
      ...[undefined, null, 'text', 7, ['/first'], {}].map((response) => output(response)),
      output({ path: '/a' }, { field: 'path' }), output({ path: '/a' }, { field: 'path', nested: '' }), output({ path: '/a' }, { field: 'path', nested: 'gone' }), output({ path: '/a' }, { nested: 'tool_response' }), output(['/first'], { field: '0', nested: 'tool_response' }),
      output(['/first'], { field: 0, nested: 'tool_response' }), output({ path: '/a' }, {}), ['background_shell_start', [directive('extractShellOutputPath', { field: 'path' })], 'broken'], ['background_shell_start', [directive('extractShellOutputPath', { field: 'path' })], ''],
      ...claudeEvents([sent(realPath), sent(`C:\\${long(2000)}\\tasks\\be9prqggh.output`)]),
    ],
  },
};
