import { claudeBrowserServerNames, configuredMcpServers } from '../../../../../../../../src/main/agent/adapters/claude/browser-servers';
import {
  buildHooks, CLAUDE_BACKGROUND_SHELL_HINT_SPEC, CLAUDE_PLAN_APPROVAL_SPEC, claudeBrowserPolicySpec, claudeDesignEditSpec, claudeSessionStartContextReply, removeHooks, type ClaudeHookEntry,
} from '../../../../../../../../src/main/agent/adapters/claude/hook-manager';
import { CLAUDE_PLAN_INPUT_JUDGED_TOOLS, CLAUDE_PLAN_TOOL_APPROVAL_MATCHER, claudePlanToolApprovalSpec, mayApproveClaudePlanTool, planToolApprovalRules, type ClaudePermissionLists } from '../../../../../../../../src/main/agent/adapters/claude/plan-tool-approval';
import type { CliPlace } from '../../../../../../../../src/main/agent/shared/cli-target';
import claudeJson from '../../../../../../../../tests/fixtures/claude-json-realistic.json';
import { apply, each, HOME, onDisk, type Step } from './disk';

type Files = Record<string, string>;
type Hooks = Record<string, ClaudeHookEntry[]>;
const wsl: CliPlace = { kind: 'wsl', distro: 'Ubuntu', facts: { distro: 'Ubuntu', homeLinux: '/home/dev', homeUnc: '\\\\wsl.localhost\\Ubuntu\\home\\dev', uncRoot: '\\\\wsl.localhost\\Ubuntu', interactivePath: '/usr/bin', env: {}, networkingMode: 'nat' } };

// The hooks of a session, each command as the event and its directives.
const entry = (command: string, matcher = ''): ClaudeHookEntry => ({ matcher, hooks: [{ type: 'command', command }] });
const matched = (command: string) => ({ matcher: `${command}-tools`, command });
const all = {
  capturePromptText: true, planApprovalCommand: 'approve-plan', planToolApprovalCommand: 'approve-tool', backgroundShellHintCommand: 'hint', browserPolicy: matched('browser'), designEdit: matched('design'), sessionStartContext: 'Say "hi" é', sessionStartContextCommand: 'context',
};
const options: [Hooks, object][] = [
  [{}, {}], [{}, all], [{ Stop: [entry('mine')], Custom: [entry('other')], PreToolUse: [entry('check', 'Bash'), entry('/x/.kangentic/event-bridge.js')] }, all],
  [{}, { planApprovalCommand: '', planToolApprovalCommand: '', backgroundShellHintCommand: '', sessionStartContext: '', sessionStartContextCommand: '' }],
];

// Settings with the app's hooks in them.
const OURS = 'node "/repo/.kangentic/worktrees/1/event-bridge.js" "/e.jsonl" idle';
const settings = (hooks: unknown, more = {}) => JSON.stringify({ ...more, hooks });
const settingsTexts = [
  settings({ Stop: [entry(OURS)] }), settings({ Stop: [entry(OURS)] }, { permissions: { allow: ['Read'] } }), settings({ Stop: [entry(OURS), entry('mine')], PreToolUse: [entry(OURS)], Custom: 'text' }),
  // An empty list goes only when something else changes too.
  settings({ Stop: [entry('mine')], PreToolUse: [] }), settings({ Stop: [entry(OURS)], PreToolUse: [] }),
  settings({ Stop: [{ matcher: '' }, { hooks: null }, 'text', 7, { hooks: [{}, { command: 7 }, { command: OURS }] }] }),
  settings({ Stop: [entry(OURS), null] }), settings({ Stop: [entry(OURS)], PreToolUse: [{ hooks: 'text' }] }), settings({ Stop: [entry(OURS), { hooks: [null] }] }),
  settings({ Stop: [entry('node /repo/event-bridge.js x')] }), '{}', '[]', 'null', '{"hooks":[]}', '{"hooks":7}', '{"hooks": ', null,
];

// The browsers of others.
const server = (name: string, value: unknown = { command: 'npx', args: ['@playwright/mcp@latest'] }) => ({ mcpServers: { [name]: value } });
const put = (file: string, value: unknown, seconds = 0): Step => ['put', file, typeof value === 'string' ? value : JSON.stringify(value), seconds];
const odd = { mcpServers: { 2: { url: 'http://x/playwright' }, text: 'npx', none: null, list: ['x'], a: { command: 7, args: 'no', url: null }, 1: { command: 'chrome-devtools-mcp' } } };
const HERE = '/home/dev/site';
const json = `${HOME}/.claude.json`;
type ServerWalk = (Step | 'ask')[];
const linuxServers: [ServerWalk, string][] = [
  [[put(json, claudeJson), 'ask'], 'C:/Users/dev/Documents/GitHub/site'], [['ask'], HERE],
  [[put(`${HERE}/.mcp.json`, server('local')), put(json, { ...server('user'), projects: { [HERE]: server('project'), '/home/dev/Site': server('other-case'), '/home/dev/none': {}, '/home/dev/null': null } }), 'ask'], HERE],
  [[put(`${HERE}/.mcp.json`, odd), put(json, odd), 'ask'], HERE], [[put(`${HERE}/.mcp.json`, server('same')), put(json, server('same')), 'ask'], HERE],
  ...['[]', 'null', '{"mcpServers":[1]}', '{"mcpServers":"x","projects":[1]}', '{'].map((text): [ServerWalk, string] => [[put(`${HERE}/.mcp.json`, text), put(json, text), 'ask'], HERE]),
  // A file is read again when its size or its time changes.
  [[put(json, server('alpha')), 'ask', put(json, server('longer-name')), 'ask', put(json, server('longer-nick')), 'ask', put(json, server('longer-nick'), 60), 'ask', ['remove', json], 'ask', put(json, server('alpha')), 'ask'], HERE],
];
const windowsServers: [ServerWalk, string, CliPlace | null][] = [
  [[put('C:/Users/dev/.claude.json', claudeJson), 'ask'], 'c:\\Users\\dev\\Documents\\GitHub\\site', null],
  [[put('C:/Users/dev/.claude.json', { projects: { 'C:\\Users\\DEV\\Site': server('mine') } }), 'ask'], 'C:\\Users\\dev\\site', null],
  [[put('C:/Users/dev/.claude.json', server('windows-browser')), put('//wsl.localhost/Ubuntu/home/dev/.claude.json', { projects: { '/mnt/c/Users/dev/site': server('wsl-browser'), '/mnt/C/Users/dev/site': server('wrong-case') } }), 'ask'], 'C:\\Users\\dev\\site', wsl],
];
const ask = (steps: ServerWalk, cwd: string, place: CliPlace | null = null) => {
  const sources = { cwd, place };
  // Takes what the case before left behind out of the original's cache.
  configuredMcpServers(sources);
  const answers: unknown[] = [];
  for (const step of steps) {
    if (step === 'ask') answers.push([configuredMcpServers(sources), claudeBrowserServerNames(sources)]);
    else apply(step);
  }
  return answers;
};

// What the hook may answer while a plan is made.
type Layers = (ClaudePermissionLists | undefined)[];
const allow = (...rules: unknown[]): ClaudePermissionLists => ({ allow: rules });
const layers: [Layers, string[]][] = [
  [[], []], [[{}], []], [[allow('mcp__docs__search', 'mcp__context7', 'mcp__github__*', 'mcp__docs__search')], []], [[allow('mcp__claude_ai_Docs', 'mcp__claude_ai_Docs__batch')], []],
  [[allow('Edit', 'Read', 'Bash(npm test)', 'mcp__srv__get_*', 'mcp__*', 'mcp__srv__tool(x)', 'mcp__', 'mcp____tool', 'mcp__srv__', 'mcp__s*__tool', 'mcp__s__*x', 'mcp__a__b__c', 42, null, 'Artifact')], []],
  ...['Artifact', 'Artifact(read)', 'Artifacts', 'Artifact*'].flatMap((rule): [Layers, string[]][] => [[[{ ask: [rule] }], []], [[{ ...allow('mcp__docs'), deny: [rule] }], []]]),
  [[allow('mcp__kangentic', 'mcp__kangentic__kangentic_move_task')], []], [[{ ...allow('mcp__kangentic', 'mcp__docs'), deny: 'mcp__docs' }], []],
  [[{ ...allow('mcp__docs', 'mcp__docs__search', 'mcp__github__create_issue'), ask: ['mcp__docs__fetch'], deny: ['mcp__github'] }], []], [[allow('mcp__docs'), { deny: ['mcp__docs__*'] }], []],
  [[{ ...allow('mcp__docs__get_page', 'mcp__docs__put', 'mcp__other'), ask: ['mcp__docs__get_*', 'mcp__x(y*', 'mcp__*', 7] }], []], [[{ allow: 'mcp__docs' }, allow('mcp__a__b')], []],
  [[{ ...allow('mcp__docs__get_page', 'mcp__docs__put'), deny: ['mcp__docs__get_*'], ask: ['Artifact', 'mcp__docs__put(x)', 'Bash'] }], []],
  [[allow('mcp__playwright', 'mcp__playwright__click', 'mcp__docs')], ['mcp__playwright__', 'mcp__claude-in-chrome__']],
];

const designFiles: Files = { '/home/dev/app/.kangentic/drawings/1/a': 'x', '/tmp/a': 'x' };

/** They changed after 0.74.0, so `newer/record.ts` has them. */
export const newer = {
  'build-hooks': { call: (existing: Hooks, more: object) => buildHooks('', '', existing, { ...more, eventCommand: (event, ...directives) => [event, ...directives].join(' ') }), inputs: options },
};

export default {
  'event-command-arguments': { platform: 'linux', call: (events: string) => buildHooks('/app/event-bridge.js', events, {}).SubagentStop[0].hooks[0].command.replace(/^.*?\.js" /, ''), inputs: each(['/s/events.jsonl', '/a b/$x/e.jsonl']) },
  'hook-specs': { call: () => [CLAUDE_PLAN_APPROVAL_SPEC, CLAUDE_BACKGROUND_SHELL_HINT_SPEC, claudeSessionStartContextReply('Hello'), CLAUDE_PLAN_TOOL_APPROVAL_MATCHER, CLAUDE_PLAN_INPUT_JUDGED_TOOLS], inputs: [[]] },
  'browser-policy-spec': { call: claudeBrowserPolicySpec, inputs: [[['claude-in-chrome', 'e2e-browser'], '/config/browser.json'], [[], 'C:\\x']] as [string[], string][] },
  'design-edit-spec': { platform: 'linux', files: () => designFiles, call: onDisk((folders: string[]) => claudeDesignEditSpec(folders, null)), inputs: each([['/home/dev/app/.kangentic/drawings/1'], ['/home/dev/app/.kangentic/drawings/1', '/gone/2'], []]) },
  'remove-hooks': { platform: 'linux', files: (text: string | null): Files => (text === null ? {} : { '/repo/.claude/settings.local.json': text }), call: (_text: string | null) => removeHooks('/repo'), inputs: each(settingsTexts) },
  'browser-servers-linux': { platform: 'linux', files: () => ({}), call: onDisk(ask), inputs: linuxServers },
  'browser-servers-win32': { platform: 'win32', files: () => ({}), call: onDisk(ask), inputs: windowsServers },
  'plan-tool-rules': {
    call: (given: Layers, prefixes: string[]) => {
      const rules = planToolApprovalRules(given, prefixes);
      return [rules, rules && claudePlanToolApprovalSpec(rules)];
    },
    inputs: layers,
  },
  'may-approve-plan-tool': { call: mayApproveClaudePlanTool, inputs: each(['Artifact', 'Artifacts', 'Bash', 'mcp__docs__a', 'mcp__kangentic__a', 'mcp__kangentic', 'mcp__', 'mcp_']) },
};
