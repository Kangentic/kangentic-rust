import { PLAUSIBLE_AGENT_SESSION_ID } from '../../../../../../src/main/agent/shared/agent-session-id';
import { appendedSystemPrompt } from '../../../../../../src/main/agent/shared/appended-system-prompt';
import { inUploadGroups } from '../../../../../../src/main/agent/shared/artifact-publishing';
import * as hint from '../../../../../../src/main/agent/shared/background-shell-hint-hook';
import * as policy from '../../../../../../src/main/agent/shared/browser-policy-hook';
import type { CliPlace } from '../../../../../../src/main/agent/shared/cli-target';
import { buildDesignEditCommand, designEditDenyText } from '../../../../../../src/main/agent/shared/design-edit-hook';
import * as directives from '../../../../../../src/main/agent/shared/directive-builders';
import * as hooks from '../../../../../../src/main/agent/shared/hook-utils';
import * as relay from '../../../../../../src/main/agent/shared/mcp-relay-env';
import { buildPlanApprovalCommand } from '../../../../../../src/main/agent/shared/plan-approval-hook';
import * as wsl from '../../../../../../src/main/agent/shared/wsl-hook-transport';

const each = <Value>(values: Value[]): [Value][] => values.map((value) => [value]);
const base64 = (text: string) => Buffer.from(text, 'utf8').toString('base64');

const shells: hooks.HookShell[] = ['sh-or-powershell', 'cmd', 'bare-tokens'];
const paths = [
  'C:/work/.kangentic/x.js', 'C:/My Work/x.js', 'C:/work/$client/x.js', 'C:/work/$$/a`b/x.js', 'C:\\work\\x.js', 'C:/a"b', 'C:/a\u201cb\u201d\u201ec', "C:/it's/x", 'C:/100%/x', 'C:/a\\%b\\$c', '//server/share/$x', '//server/share/x', '.kangentic/copy.cjs', 'env:KANGENTIC_EVENTS_PATH', '/home/dev/$x/y', '$x', 'relative/$x', '', 'C:/caf\u00e9',
];
const bridge = 'C:/app/event-bridge.js';
const commands: [hooks.HookShell, string, string, string, ...string[]][] = [
  ...shells.map((shell): [hooks.HookShell, string, string, string] => [shell, bridge, 'env:KANGENTIC_EVENTS_PATH', 'tool_start']),
  ['sh-or-powershell', bridge, 'C:/My $Work/events.jsonl', 'tool_end', 'extractTool:e30=', 'setDetail:e30='],
  ['cmd', bridge, 'C:/My $Work/100%/events.jsonl', 'idle', 'x:y'],
  ['bare-tokens', bridge, 'C:/My Work/events.jsonl', 'idle'],
  ['sh-or-powershell', bridge, 'no-drive/$x', 'idle'],
];

const hintSpec: hint.BackgroundShellHintSpec = { toolField: 'tool_name', tools: ['Bash'], inputField: 'tool_input', commandField: 'command', responseField: 'tool_response', idFields: ['shellId', 'id'], optOutFlag: '--x', reply: { text: [hint.BACKGROUND_SHELL_HINT_TEXT, 1, null, true] } };
const launch: directives.BackgroundLaunchDirective = { toolField: 'toolName', tools: ['bash'], when: [{ path: ['toolArgs', 'mode'], equals: 'async' }], unless: [{ path: ['toolArgs', 'detach'], equals: true }], idSources: [{ path: ['r', 'id'] }, { path: ['r', 'text'], before: 'shellId: ', after: '>', atStart: true }], commandPath: ['toolArgs', 'command'], optOutFlag: '--x' };
const { commandPath: _commandPath, optOutFlag: _optOutFlag, ...stop } = launch;
const policyInput = { toolField: 'tool_name', servers: ['claude-in-chrome', 'old browser', 'old_browser', 'caf\u00e9 \u{1f600}'], configPath: 'C:/Users/dev/config.json', reply: { deny: policy.BROWSER_POLICY_DENY_TEXT } };
const policySpec = policy.browserPolicySpec(policyInput);

const known = 'C:/p/.kangentic/sessions/s/events.jsonl';
// What an installed 0.74.0 wrote, from folders with no other mark. The recorder runs from another folder, so
// the original finds these without its own path, as the port has to. Goose's variable has no mark, and the
// original never looks for its hooks this way.
const installed = ['/Applications/Kangentic.app/Contents/Resources/app.asar.unpacked/.vite/build', '/opt/Kangentic/resources/app.asar.unpacked/.vite/build'].flatMap((folder) => [
  ...[known, 'env:KANGENTIC_EVENTS_PATH', 'env:KANGENTIC_EVENTS_PATH_INTERACTIVE', 'env:KANGENTIC_GOOSE_EVENTS_PATH'].map((events) => hooks.buildBridgeCommand('sh-or-powershell', `${folder}/event-bridge.js`, events, 'tool_start', directives.extractTool('tool_name'))),
  buildPlanApprovalCommand('sh-or-powershell', `${folder}/plan-approval-bridge.js`, '/p/.kangentic/sessions/s/plan-approval.json', '/p/.kangentic/sessions/s/events.jsonl', { toolField: 'tool_name', tool: 'ExitPlanMode', inputField: 'tool_input', reply: {} }),
  hint.buildBackgroundShellHintCommand('sh-or-powershell', `${folder}/background-shell-hint-bridge.js`, hintSpec),
  policy.buildBrowserPolicyCommand('sh-or-powershell', `${folder}/browser-policy-bridge.js`, policySpec),
  buildDesignEditCommand('sh-or-powershell', `${folder}/design-edit-bridge.js`, { toolField: 'tool_name', inputField: 'tool_input', cwdField: 'cwd', tools: { Write: 'file_path' }, folders: ['/p/drawings'], pathStyle: 'posix', reply: { reason: designEditDenyText('/p/drawings') } }),
]);
const recognized = [
  ...installed,
  '', 'node guard.js', `node "/opt/x/event-bridge.js" "${known}" idle`, `node "/opt/x/activity-bridge.js" "${known}" idle`, `node "/opt/x/status-bridge.js" "${known}"`, `node "/opt/x/mcp-relay-bridge.js" "${known}"`, 'node C:/kangentic/event-bridge.js /tmp/x idle', 'node /opt/Kangentic/event-bridge.js /tmp/x idle', 'node /opt/x/event-bridge.js env:KANGENTIC_EVENTS_PATH idle', `node "/opt/x/plan-approval-bridge.js" "${known}"`, 'node /opt/x/plan-approval-bridge.js /tmp/decision.json',
  ...([['background-shell-hint-bridge', 'kangentic_mark_background_service'], ['browser-policy-bridge', 'kangentic_browser_open_pane'], ['design-edit-bridge', 'kangentic_artifact_save']]).flatMap(([name, marker]) => [
    `node '/opt/Other/${name}.js' ${base64(`{"reply":"call ${marker}"}`)}`, `node '/opt/Other/${name}.js' ${base64(`caf\u00e9 ${marker}`).replace(/=+$/, '')} \n`, `node '/opt/Other/${name}.js' ${base64(`${marker}`)}A`, `node '/opt/Other/${name}.js' ${base64(`{"${marker}":1}`)}===`, `node '/opt/Other/${name}.js' ${base64(`x ${marker}`)} last`, `node '/opt/Other/${name}.js' 'call ${marker}'`, `node '/opt/Other/${name}.js'`, `node '/opt/Other/${name}.js' ${base64('{"reply":"other"}')}`,
  ]),
  `node '/opt/Other/event-bridge.js' ${base64('kangentic_mark_background_service')}`, 'sh "/mnt/c/p/.kangentic/sessions/s/wsl-hooks/wsl-hook.sh" event tool_start', 'sh .kangentic/gemini-wsl-hook.sh event x', 'sh /home/dev/scripts/wsl-hook.sh event x', 'sh "/mnt/c/p/.kangentic/sessions/s/wsl-hooks/other.sh" event x',
];

const settings = '/p/.agent/settings.json';
const settingsTexts = [undefined, '{"hooks":{"a":[1]},"z":1.0,"b":"\u00e9","2":[],"1":{}}', '{"hooks":{}}', '[1,2]', '"text"', '{"broken":', '', '{\n  // mine\n  "z": 1,\n  "hooks": {"a": [1]}\n}\n'];
const transforms: Record<string, (parsed: unknown) => unknown> = {
  keep: (parsed) => parsed,
  unchanged: () => null,
  emptied: () => ({}),
  'no-items': () => [],
  'without-hooks': (parsed) => Object.fromEntries(Object.entries(parsed as object).filter(([key]) => key !== 'hooks')),
};
const updates = [
  ...settingsTexts.flatMap((text) => Object.keys(transforms).map((transform) => [transform, text, null, false])),
  ...['write', 'copy'].flatMap((refused) => ['keep', 'emptied'].map((transform) => [transform, '{"hooks":{"a":[1]}}', refused, false])),
  ['emptied', '{}', null, true], ['keep', 'null', null, false],
] as [string, string | undefined, 'write' | 'copy' | null, boolean][];

type Directives = Record<string, (...values: unknown[]) => string>;
const directiveCalls: [string, ...unknown[]][] = [
  ['extractTool', 'tool_name'], ['extractTool', 'caf\u00e9 "x"'], ['extractToolPath', ['toolCall', 'name']], ['extractToolPath', []], ['extractDetailPath', ['toolCall', 'args'], ['TargetFile', 'CommandLine']], ['extractDetailPath', [], ['f']], ['extractDetailPath', ['p'], []], ['captureHookContext'], ['captureHookContextFields', ['conversation_id']], ['captureHookContextFields', []],
  ['extractToolId', ['tool_use_id']], ['extractToolId', ['tool_use_id'], { nested: 'tool_response' }], ['extractToolId', ['tool_use_id'], { nested: '' }], ['extractToolId', []], ['extractSubagentId', ['agent_id']], ['extractSubagentId', []], ['extractPlanMode', 'permission_mode', ['plan']], ['extractPlanMode', 'permission_mode', ['plan'], { unlessField: 'agent_id' }], ['extractPlanMode', 'permission_mode', []],
  ['extractDetail', ['message', 'notification']], ['extractDetail', ['model'], { nested: 'llm_request' }], ['extractDetail', ['taskId'], { whenTool: 'Monitor' }], ['extractDetail', ['taskId'], { nested: 'tool_response', whenTool: 'Monitor' }], ['extractDetail', ['taskId'], { nested: '', whenTool: '' }], ['extractDetail', []],
  ['extractHolderTimeout', 'timeout_ms', { whenTool: 'Monitor' }], ['extractHolderTimeout', 'timeout_ms', { whenTool: 'Monitor', nested: 'tool_input', unlessField: 'persistent' }], ['extractHolderTimeout', 'timeout_ms', { whenTool: '', nested: '', unlessField: '' }],
  ['extractToolUrls', { toolField: 'tool_name', tools: ['Artifact'], responsePath: ['tool_response', 'url'] }], ['extractToolUrls', { toolField: 'tool_name', tools: ['Artifact'], responsePath: ['r'], actionPath: ['i', 'action'], actions: ['publish'], allowNoAction: true, titlePath: ['i', 'title'], limit: 3 }], ['extractToolUrls', { toolField: 't', tools: [], responsePath: ['r'] }], ['extractToolUrls', { toolField: 't', tools: ['a'], responsePath: [] }],
  ['setDetail', 'permission'], ['setTypeWhen', { whenTool: 'Bash', nested: ['tool_input', 'run_in_background'], equals: 'true', to: 'background_shell_start' }], ['setTypeWhen', { field: 'is_interrupt', equals: 'true', to: 'interrupted' }], ['setTypeWhen', { nested: ['a', 'b'], field: 'c', equals: 'true', to: 'idle' }], ['setTypeWhen', { equals: 'true', to: 'idle' }],
  ['setToolWhen', { whenTool: 'exit_plan_mode', toolField: 'toolName', nested: ['toolResult', 'text'], startsWith: 'Plan approved', to: 'ExitPlanMode' }], ['setToolWhen', { whenTool: 'exit_plan_mode', nested: ['toolResult', 'text'], startsWith: 'Plan approved', to: 'ExitPlanMode' }], ['markSubagentLaunch', ['Agent', 'Task']], ['markSubagentLaunch', []],
  ['setTypeWhenDetailContains', 'a: "b" c\td', 'idle_hint'], ['setTypeWhenDetailMatches', '^[\\w-]{1,64}$', 'background_shell_start'], ['extractDetailPattern', 'prompt', '<task-id>([\\w-]+)</task-id>'], ['emitOnlyWhenDetailMatches', '^[\\w-]{1,64}$'], ['appendBackgroundLaunch', launch], ['appendBackgroundStop', stop],
  ['appendBackgroundHold', { path: ['fullyIdle'], expiresAfterMs: 1000 }], ['appendBackgroundHold', { path: ['fullyIdle'], expiresAfterMs: 0.5 }], ['appendBackgroundHold', { path: [], expiresAfterMs: 1000 }], ['appendBackgroundHold', { path: ['a'], expiresAfterMs: 0 }], ['appendBackgroundHold', { path: ['a'], expiresAfterMs: -1 }], ['dropWhenFieldsDiffer', 'conversationId', 'rootConversationId'],
  ['setWaitKind', 'question'], ['setWaitKindWhen', { path: ['tool_name'], equals: 'AskUserQuestion', to: 'question' }], ['setWaitKindWhen', { path: [], equals: 'x', to: 'question' }], ['appendPermissionWaitForTool', { toolPath: ['toolCall', 'name'], tool: 'ask', waitKind: 'approval' }], ['appendPermissionWaitForTool', { toolPath: [], tool: 'ask', waitKind: 'approval' }], ['replyJson', { decision: 'allow', b: { 2: 1.5, 1: null } }],
];

const wslPlace: CliPlace = { kind: 'wsl', distro: 'Ubuntu', facts: { distro: 'Ubuntu', homeLinux: '/home/dev', homeUnc: '\\\\wsl.localhost\\Ubuntu\\home\\dev', uncRoot: '\\\\wsl.localhost\\Ubuntu', interactivePath: '/usr/bin', env: {}, networkingMode: 'nat' } };
const kinds: wsl.WslHookReplyKind[] = ['plan-approval', 'background-shell-hint', 'browser-policy', 'design-edit', 'session-start-context'];
const sessionFolders = ['C:\\Users\\dev\\proj\\.kangentic\\sessions\\s1', 'D:\\My $work\\s1', '\\\\wsl.localhost\\Ubuntu\\home\\dev\\s 1'];

export const recordings = {
  'agent-session-id': { call: (id: string) => PLAUSIBLE_AGENT_SESSION_ID.test(id), inputs: each(['abcdefgh', 'abcdefg', '-bcdefgh', 'a.b_c-d9', 'a'.repeat(128), 'a'.repeat(129), 'abcdefgh\n', 'abcdefg/', 'abcdefg\u00e9', '']) },
  'appended-system-prompt': {
    call: (systemPrompt: string | undefined, browserAutomationEnabled: boolean | undefined) => appendedSystemPrompt({ systemPrompt, browserAutomationEnabled }),
    inputs: [undefined, '', '  one\r\n\n  two \n\u00a0three', ' \n '].flatMap((text) => [undefined, false, true].map((enabled) => [text, enabled])) as [string | undefined, boolean | undefined][],
  },
  'upload-groups': {
    call: (sizes: number[], maxBytes: number, maxFiles: number) => inUploadGroups(sizes.map((bytes, index) => ({ index, bytes })), maxBytes, maxFiles).map((group) => group.map((file) => file.index)),
    inputs: [[[], 10, 2], [[1, 2, 3], 10, 2], [[5, 5, 1], 10, 9], [[11, 1, 11, 11], 10, 9], [[0, 0, 0], 0, 1], [[1, 1], 10, 0]] as [number[], number, number][],
  },
  'bridge-event-line': {
    call: hooks.parseBridgeEventLine,
    inputs: each(['', '  ', '{"ts":1,"type":"idle"}', ' {"ts":1767225600000,"type":"tool_start","tool":"Bash","detail":"ls","toolId":"t1"}\r', '{"ts":1,"type":"brand_new"}', '{"ts":1}', '{"ts":1,"type":5}', '[{"type":"idle"}]', 'null', '"idle"', '{"type":']),
  },
  'hook-path': { call: hooks.quoteBridgePath, inputs: (['win32', 'linux'] as const).flatMap((platform) => shells.flatMap((shell) => paths.map((path): [string, hooks.HookShell, NodeJS.Platform] => [path, shell, platform]))) },
  'hook-spec': { call: hooks.encodeHookSpec, inputs: each<unknown>([{}, { b: 1, a: [null, 1.5, 'caf\u00e9 \u{1f600}'], 2: 'x', 1: 'y' }, 'text', null, [true]]) },
  'hook-command-win32': { platform: 'win32' as const, call: hooks.buildBridgeCommand, inputs: commands },
  'hook-command-linux': { platform: 'linux' as const, call: hooks.buildBridgeCommand, inputs: commands },
  'hook-recognition': { files: { '/p/a': '' }, call: hooks.isKangenticHookCommand, inputs: each(recognized) },
  'settings-update': {
    files: (_transform: string, text: string | undefined, _refused: unknown, hasNeighbor: boolean) => ({ ...(text === undefined ? {} : { [settings]: text }), ...(hasNeighbor ? { '/p/.agent/other.json': '{}' } : {}) }),
    call: (transform: string, _text: string | undefined, refused: 'write' | 'copy' | null) => {
      // The recorder's disk. Its first write to one file ends as on a full disk: an error, and an empty file.
      const { files } = (globalThis as unknown as { portRecordFiles: { files: Map<string, Buffer> } }).portRecordFiles;
      let full = { write: settings, copy: `${settings}.kangentic-bak`, none: '' }[refused ?? 'none'];
      const { set } = files;
      files.set = (file, bytes) => {
        if (file !== full) return set.call(files, file, bytes);
        full = '';
        set.call(files, file, Buffer.alloc(0));
        throw new Error('no space left');
      };
      hooks.safelyUpdateSettingsFile(settings, transforms[transform], 'test');
    },
    inputs: updates,
  },
  'hook-texts': {
    call: () => ({
      replacementTool: hooks.BROWSER_POLICY_REPLACEMENT_TOOL, saveTool: hooks.DESIGN_EDIT_SAVE_TOOL, eventsVariable: hooks.EVENTS_PATH_ENVIRONMENT_VARIABLE, eventsFromEnvironment: hooks.EVENTS_PATH_FROM_ENVIRONMENT, urlVariable: relay.KANGENTIC_MCP_URL_ENV, tokenVariable: relay.KANGENTIC_MCP_TOKEN_ENV,
      hintShellId: hint.BACKGROUND_SHELL_HINT_SHELL_ID, hintText: hint.BACKGROUND_SHELL_HINT_TEXT, toolPlaceholder: policy.BROWSER_POLICY_TOOL_PLACEHOLDER, denyText: policy.BROWSER_POLICY_DENY_TEXT, prompt: policy.BROWSER_POLICY_PROMPT, serverTokens: policy.BROWSER_SERVER_NAME_TOKENS, enabledPath: policy.BROWSER_AUTOMATION_ENABLED_PATH, enabledDefault: policy.BROWSER_AUTOMATION_ENABLED_DEFAULT,
      hookFolder: wsl.WSL_HOOK_DIRECTORY_NAME, hookFolderVariable: wsl.WSL_HOOK_DIRECTORY_ENV, recordVersion: wsl.WSL_HOOK_RECORD_VERSION, requestHead: wsl.WSL_MCP_REQUEST_HEAD, wslTokenVariable: wsl.WSL_MCP_TOKEN_ENV, refused: wsl.WSL_REPLY_REFUSED_MESSAGE, takeWaitSeconds: wsl.WSL_MCP_TAKE_WAIT_SECONDS, answerWaitSeconds: wsl.WSL_MCP_ANSWER_WAIT_SECONDS, requestMaxBytes: wsl.WSL_MCP_REQUEST_MAX_BYTES, notTaken: wsl.WSL_MCP_NOT_TAKEN_MESSAGE, noAnswer: wsl.WSL_MCP_NO_ANSWER_MESSAGE,
    }),
    inputs: [[]] as [][],
  },
  'background-hint-command': { platform: 'win32' as const, call: hint.buildBackgroundShellHintCommand, inputs: [['sh-or-powershell', 'C:/app/background-shell-hint-bridge.js', hintSpec], ['cmd', 'C:/app/background-shell-hint-bridge.js', { launch, reply: 'ok' }]] as Parameters<typeof hint.buildBackgroundShellHintCommand>[] },
  'browser-server': {
    call: policy.isBrowserAutomationServer,
    inputs: each<policy.McpServerDescription>([{ name: 'kangentic', command: 'npx', args: ['@playwright/mcp'] }, { name: 'site-checker', command: 'npx', args: ['@Playwright/MCP@latest'] }, { name: 'My-Playwright' }, { name: 'context7', command: 'npx', args: ['-y', '@upstash/context7-mcp'] }, { name: 'x', url: 'https://browserbase.example.com' }, { name: 'x', command: 5, args: [null, 'puppeteer'] }, { name: 'x', args: 'puppeteer' }, { name: 'x', command: 'mcp-server', args: ['-playwright'] }, { name: 'BrowserMCP' }, { name: '' }]),
  },
  'browser-server-prefix': { call: policy.browserServerToolPrefix, inputs: each(['old browser', 'a_b-C9', 'caf\u00e9', '\u{1f600}', '']) },
  'browser-policy-spec': { call: policy.browserPolicySpec, inputs: each<Parameters<typeof policy.browserPolicySpec>[0]>([policyInput, { ...policyInput, toolPrefix: '', serverSeparator: '.', servers: [], reply: null }]) },
  'browser-policy-matcher': {
    call: policy.browserPolicyMatcher,
    inputs: each<Parameters<typeof policy.browserPolicyMatcher>[0]>([policySpec, { toolPrefix: 'a.b*', serverSeparator: '(', servers: ['x+y', 'x+y', '[z]'], serverTokens: ['a1-\u00df', 'a1-\u00df', '$^|{}\\?', '\u0130'] }, { toolPrefix: '', serverSeparator: '', servers: [], serverTokens: [] }]),
  },
  'browser-policy-command': { platform: 'win32' as const, call: policy.buildBrowserPolicyCommand, inputs: [['sh-or-powershell', 'C:/app/browser-policy-bridge.js', policySpec]] as Parameters<typeof policy.buildBrowserPolicyCommand>[] },
  directives: { call: (name: string, ...values: unknown[]) => (directives as unknown as Directives)[name](...values), inputs: directiveCalls },
  'wsl-hook-script': { call: () => wsl.WSL_HOOK_SCRIPT, inputs: [[]] as [][] },
  'wsl-hook-commands': {
    platform: 'win32' as const,
    call: (folder: string) => {
      const paths = wsl.wslHookPaths(folder);
      return {
        paths, event: wsl.wslHookEventCommand(paths, wslPlace, 'tool_start', 'extractTool:eyJ9', 'x:y'), bareEvent: wsl.wslHookEventCommand(paths, wslPlace, 'idle'), replies: kinds.map((kind) => wsl.wslHookReplyCommand(paths, wslPlace, kind, 'c3BlYw==')),
        server: wsl.wslMcpServerLaunch(paths, wslPlace, 'http://127.0.0.1:4100/mcp/p/s'), status: wsl.wslStatusLineCommand(paths, wslPlace, `${folder}\\status.json`),
      };
    },
    inputs: each(sessionFolders),
  },
  'wsl-hook-loopback': { call: (mode: string) => wsl.wslReachesLoopback({ ...wslPlace, facts: { ...wslPlace.facts, networkingMode: mode as 'nat' } }), inputs: each(['nat', 'mirrored', 'unknown']) },
  'wsl-hook-prepare': { platform: 'linux' as const, files: () => ({ '/s/wsl-hooks/signal': 'xxx', '/s/wsl-hooks/wsl-hook.sh': 'old' }), call: wsl.prepareWslHookTransport, inputs: each(['/s']) },
  'wsl-hook-copy': {
    platform: 'linux' as const,
    files: (_directory: string, _name: string, existing: string | null) => (existing === null ? { '/p/a': '' } : { '/p/.kangentic/x-wsl-hook.sh': existing === 'same' ? wsl.WSL_HOOK_SCRIPT : existing }),
    call: (directory: string, name: string) => wsl.copyWslHookScriptInto(directory, name),
    inputs: [['/p', 'x-wsl-hook.sh', null], ['/p', 'x-wsl-hook.sh', 'old'], ['/p', 'x-wsl-hook.sh', 'same'], ['/p', 'x.sh', null]] as [string, string, string | null][],
  },
  'wsl-hook-record': { call: wsl.parseWslHookRecord, inputs: each(['K1\nmcp\ntoken url\n{"a":1}\nmore\n', 'K1\n\n\n', 'K1\na\nb', 'K1\na', 'K1', '', 'K2\na\nb\nc', 'K1\r\na\nb\nc', 'K1\n\u00e9\n\u{1f600}\n\u00e9']) },
  'wsl-hook-record-time': { call: wsl.wslHookRecordTime, inputs: each(['1767225600000000001-7.req', '1767225600000000001-7', '176722560000000000-7.req', '17672256000000000011-7.req', '1767225600000000001-.req', 'x1767225600000000001-7.req', '1767225600000000001-77.rec.tmp', '0000000000001999999-1.x']) },
};
