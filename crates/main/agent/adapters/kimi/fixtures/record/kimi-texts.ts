import { capabilitiesFromConfig, helpTextHasModelFlag } from '../../../../../../../src/main/agent/adapters/kimi/capability-discovery';
import { kimiPermissionFlags } from '../../../../../../../src/main/agent/adapters/kimi/command-builder';
import { parseKimiCodeConfig } from '../../../../../../../src/main/agent/adapters/kimi/config-toml';
import { KimiAdapter, kimiFallbackPaths, lastAssistantText, parseKimiVersion } from '../../../../../../../src/main/agent/adapters/kimi/kimi-adapter';
import { kimiMainWirePath, kimiWorkDirCompareKey } from '../../../../../../../src/main/agent/adapters/kimi/kimi-home';
import { KIMI_WSL_HOOK_COPY_NAME } from '../../../../../../../src/main/agent/adapters/kimi/mcp-config';
import { kimiSessionIdsInFolder, parseKimiSessionIndex } from '../../../../../../../src/main/agent/adapters/kimi/session-index';
import { KIMI_SUBAGENT_TOOL } from '../../../../../../../src/main/agent/adapters/kimi/subagent-transcripts';
import { cleanKimiTranscript, KIMI_NOISE_PATTERNS } from '../../../../../../../src/main/agent/adapters/kimi/transcript-cleanup';
import { contentPartsText, parseRecordTime } from '../../../../../../../src/main/agent/adapters/kimi/wire-parser';
import { withoutUndefined } from '../../../copilot/fixtures/record/plain';
import type { PermissionMode } from '../../../../../../../src/shared/types';
import upstreamIndex from '../../../../../../../tests/fixtures/kimi-2.5.1-session-index.jsonl';
import { each, linux, on, windows } from '../../../copilot/fixtures/record/computer';

export const documented = `
default_model = "kimi-code/k3"
default_permission_mode = "manual"
default_plan_mode = false

[providers."managed:kimi-code"]
type = "kimi"
base_url = "https://example.invalid/v1"

[models."kimi-code/k3"]
provider = "managed:kimi-code"
model = "k3"
max_context_size = 1048576
capabilities = [ "thinking", "image_in" ]
display_name = "K3"
support_efforts = [ "low", "high", "max" ]
default_effort = "max"

[models."kimi-code/kimi-for-coding"]
provider = "managed:kimi-code"
model = "kimi-for-coding"
max_context_size = 262_144 # a comment

[models."kimi-code/kimi-for-coding".overrides]
max_context_size = 131072
display_name = "Kimi for Coding (custom)"

[models."gpt-4.1"]
provider = "openai"
model = "gpt-4.1"
max_context_size = 1047576

[thinking]
enabled = true

[[hooks]]
event = "Stop"
command = "echo # not a comment"
default_model = "from-a-hook"
`;
const multiline = (delimiter: string) => ['default_model = "real"', `note = ${delimiter}`, 'default_model = "evil"', '[models."evil"]', delimiter, '[models.a]', 'display_name = "A"'].join('\n');
const oneLine = (delimiter: string) => ['default_model = "real"', `note = ${delimiter}default_model = "evil" [models."evil"]${delimiter}`, '[models.a]', 'display_name = "A"'].join('\n');
const configs = [
  '', documented, documented.replaceAll('\n', '\r\n'),
  '[models.a]\nsupport_efforts = [\n  "low", # first\n  "high",\n]\n', "[models.k3-max]\nmodel = 'k3'\n[models.'a.b']\nmodel = \"x\"\n",
  '[[hooks]]\ndefault_model = "wrong"\n[secondary_model]\ndefault_model = "also-wrong"\n', '= broken\n[models\nnot a line\n', '[models."bare"]\n[models."nested".capabilities]\nthinking = true\n',
  '[models."only-overrides".overrides]\ndisplay_name = "Custom"\nmax_context_size = 4096\n',
  '\uFEFFdefault_model = "kimi-code/k3"\n', '\uFEFF[models."kimi-code/k3"]\ndisplay_name = "K3"\n', '\uFEFF\uFEFFdefault_model = "k"\ndefault_model = "l"',
  multiline('"""'), multiline("'''"), oneLine('"""'), oneLine("'''"), '[models.a]\nnote = """\nbody\n"""\nmax_context_size = 9000\n', '[models.a]\nnote = """never closed\nmax_context_size = 9000\n',
  'models."kimi-code/k3".display_name = "K3"\n', '[models]\n"kimi-code/k3".display_name = "K3"\n', '[models]\na.overrides.display_name = "K3"\na.b.display_name = "no"\nb = "no"\n', '[models.a]\nlimits = { max_context_size = 5 }\ndisplay_name = "A"\n',
  // Values of the wrong kind, and at the edge of what is taken.
  '[models.a]\ndisplay_name = "  "\nmax_context_size = 0\ndefault_effort = ""\nsupport_efforts = ["", "low", ""]', '[models.a]\ndisplay_name = " A\u00a0"\nmax_context_size = -5\ndefault_effort = 5\nsupport_efforts = "low"',
  '[models.a]\ndisplay_name = true\nmax_context_size = 1.5', '[models.a]\nmax_context_size = +1_0__0', '[models.a]\nmax_context_size = 99999999999999999999', '[models.a]\nmax_context_size = 0x10', '[models.a]\nmax_context_size = 007',
  '[models.a]\nsupport_efforts = [1, 2]', '[models.a]\nsupport_efforts = ["a" "b",,\'c\\n\']', '[models.a]\nsupport_efforts = ["a", ["b"]]', '[models.a]\nsupport_efforts = ["]", "#", "a\\"b"]', '[models.a]\nsupport_efforts = [\n"a"\n', '[models.a]\nsupport_efforts = ["a\n"]\ndisplay_name = "A"',
  '[models.a]\ndisplay_name = "tab\\t new\\n quote\\" back\\\\ slash\\/ \\b\\f\\r \\u0041 \\x"', "[models.a]\ndisplay_name = 'C:\\new' # 'x'", '[models.a]\ndisplay_name = "unclosed\ndefault_effort = "x"', '[models.a]\ndisplay_name = "closed" rest', '[models.a]\ndisplay_name =', '[models.a]\ndisplay_name = false\n[models.a.overrides]\ndisplay_name = "B"\nmax_context_size = false',
  // Headers and keys that are hard to read.
  ' [ models . "a" ] # x\n display_name = "A"', '[models.a] extra ]\ndisplay_name = "A"', '[]\ndefault_model = "x"', '[models.]\ndisplay_name = "A"', '[models..a]\ndisplay_name = "A"', '[models."a]\ndisplay_name = "A"', '[models."a\\"b"]\ndisplay_name = "A"', '[models."a"b]\ndisplay_name = "A"', '[models.\u00e9]\ndisplay_name = "A"', '[models."\u6f22\u{1f600}"]\ndisplay_name = "\u6f22\u{1f600}"', '[models.a]\n"display_name" = "A"\n\'default_effort\'\t=\t"x"', '[models.a]\ndisplay_name extra = "A"', '[models."a=b"]\n"x=y" = "z"\ndisplay_name = "A"',
  '[models.a]\ndisplay_name = "1"\n[models.b]\n[models.a]\ndisplay_name = "2"', '[models.a.overrides.more]\ndisplay_name = "A"', '[models]\ndisplay_name = "A"', '[[models]]\ndisplay_name = "A"\n[models.a]\n', 'default_model = 5\ndefault_model = ""', 'default_model = "a"\ndefault_model = ""', '#default_model = "a"\n default_model = "b" # c', 'default_model = "a"\rdefault_effort = "b"', '[models.2]\n[models.1]\n[models.a]\n[models.0]',
];

const id = 'session_01234567-89ab-cdef-0123-456789abcdef';
const ulid = '01J8ZQ4M5N6P7R8S9T0V1W2X3Y';
const outputs = [
  '', `Session: ${id}`, `Session:   ${id}\r\nDirectory: x`, `To resume this session: kimi -r ${id}`, `kimi  -r\t${ulid}`, `Session: ${ulid}`, `Session: ${ulid}Z`, `Session: ${ulid} kimi -r ${id}`, `kimi -r ${ulid} Session: ${id}`, 'Session: session_x', `session: ${id}`, `Session:${id}`, `Session: ${id.toUpperCase()}`, 'Session: 01J8ZQ4M5N6P7R8S9T0V1W2XIL', `Session: ${id}ff`, `\x1b[1mSession:\x1b[0m ${id}`,
];
const screens = ['', '>', '\n> ', 'x>', 'x\n\u276f \n', 'x\n  \u276f\r\n', '\x1b[2K\x1b[1;32m> \x1b[0m\x1b[?25h', '> typed', 'a\n>\nb', '\u276f\u00a0', '\x1b]0;t\x07>', '\x1b[?25l', 'a\x1b[?25lb', '\x1b[?25'];
const versions = ['2.4.1\n', 'kimi 2.4.1', 'kimi-code v2.4.1', 'Kimi-Code 2.4.1-beta.1+x more', 'v2.4.1', 'kimi, version 0.5', 'kimi-cli, version 1.2.3', 'KIMI-CLI,VERSION 1.2.3', 'kimi, versions 1.2.3', '2.4', '', 'x 2.4.1', ' \u00a02.4.1 ', 'kimi 2.4.1\nmore', 'kimi-cli 1.2.3', '1.2.3, version', '0.5.0', 'kimi 0.9.1'];
const said = (content: unknown, role = 'assistant') => JSON.stringify({ role, content });
const printed = [
  '', said('one'), `${said('one')}\n${said('two')}\n${said('user', 'user')}`, `${said([{ type: 'text', text: 'a' }, { type: 'think', text: 'no' }, { type: 'text', text: 'b' }])}\r\n`, `${said('one')}\n${said('  ')}\n${said([])}\n${said(null)}\n${said([{ type: 'text', text: ' ' }])}`,
  `${said('one')}\nnot json\n[1]\n"x"\n{broken\nnull\n{"role":"assistant"}`, `  ${said('spaced')}  `, `\u00a0${said('nbsp')}`, `\t${said('tab')}`, said(' keeps its spaces '),
];
const kinds: unknown[] = ['a', '', '  ', ' a ', null, undefined, 5, true, {}, { type: 'text', text: 'a' }, [], ['a'], [{ type: 'text', text: 'a' }, { type: 'text', text: '' }, { type: 'text', text: '\u00a0' }, { type: 'text', text: ' b ' }], [{ type: 'image', text: 'a' }], [{ type: 'text' }, null, [1], { type: 'text', text: 5 }], [{ text: 'a' }]];
const times: unknown[] = [1_792_000_000_000, 1_792_000_000, 1_792_000_000.1234, 1_792_000_000_000.5, 1, 0.0004, 0.0005, 1e12, 1e12 + 1, 0, -5, null, undefined, '5', true, Number.NaN, Number.POSITIVE_INFINITY];

const entry = (sessionId: unknown, more: Record<string, unknown> = {}) => JSON.stringify({ sessionId, ...more });
const indexes = [
  '', upstreamIndex, `${entry('a', { sessionDir: '/s/a', workDir: '/w' })}\n${entry('a', { deleted: true })}`,
  [entry('', { sessionDir: 'x' }), entry(5), entry('a', { sessionDir: '', workDir: '' }), entry('b', { sessionDir: 5, workDir: null, deleted: 1 }), entry('c', { deleted: 'true' }), '{}', 'null', '[1]', 'no json', '', entry('d', { workDir: '/w' })].join('\n'),
  `${entry('a', { workDir: '/w' })}\r\n${entry('b', { workDir: '/w' })}`,
];
const folderIndex = [
  entry('a', { workDir: '/home/dev/shop' }), entry('b', { workDir: '/home/dev/shop/' }), entry('c', { workDir: '/home/dev/Shop' }), entry('d', { workDir: 'C:\\Shop' }), entry('e', { workDir: 'c:/shop//' }), entry('f', {}), entry('a', { deleted: true }), entry('a', { workDir: '/home/dev/shop' }), entry('b', { workDir: '/elsewhere' }), entry('g', { workDir: '\\\\server\\Share' }), entry('d', { deleted: true, workDir: 'C:\\Shop' }),
].join('\n');

const cleanups = [
  'Welcome to Kimi Code!\nSend /help for help information.\n\nhello\n\n\n\nworld\nBye!', 'Welcome to Kimi Code\nSession: abc\nSession: abc def\nModel: k3\nDirectory: ~/x\nVersion: 2.4.1-x\nMCP: 2\nNo session yet', '  To resume this session: kimi -r abc\n  Bye!\nBye! x', 'a\n\nBye!\n\nb', '',
];
const noise = ['welcome to kimi code!', 'Welcome to Kimi Code!!', 'Send /help for help information', 'Run /login or /provider to get started.', 'Directory:x', 'Directory: x', 'Session:', 'Session: a b', 'Model:', 'model: x', 'Version: 2.4', 'Version: 2.4.1 x', 'MCP: x', 'no session yet, x', 'No session yetx', 'To resume this session: kimi -r a b', '\tBye!', 'Bye!\r', 'bye!'];

const helps = ['', '  --model TEXT', '--model', '-m,--model x', '  --models', 'x\n--model=x', '--model-name x', '-m, --model\u00a0x'];
const modes: PermissionMode[] = ['default', 'plan', 'acceptEdits', 'dontAsk', 'bypassPermissions', 'auto'];
const commands = ['kimi --model k3', 'kimi --model "kimi-code/k3" --yolo', "kimi --model 'a b'", 'kimi --model " a "', 'kimi --model "  "', 'kimi --model ""', 'kimi --models x', 'kimi x--model y', '--model  z', 'kimi', 'kimi --model', "kimi --model 'open"];
const adapter = new KimiAdapter();
const { sessionId, activity } = adapter.runtime;

export default {
  'kimi-config': { call: parseKimiCodeConfig, inputs: each(configs) },
  'kimi-capabilities': { call: (text: string, overrides: boolean) => withoutUndefined(capabilitiesFromConfig(parseKimiCodeConfig(text), overrides)), inputs: [documented, '', '[models.2]\ndisplay_name = "two"\n[models.1]\nsupport_efforts = ["b", "a"]\n[models.x]\nsupport_efforts = ["a", "c"]'].flatMap((text): [string, boolean][] => [[text, true], [text, false]]) },
  'kimi-help-model-flag': { call: helpTextHasModelFlag, inputs: each(helps) },
  'kimi-permission-flags': { call: kimiPermissionFlags, inputs: each(modes) },
  'kimi-version': { call: parseKimiVersion, inputs: each(versions) },
  'kimi-last-assistant-text': { call: lastAssistantText, inputs: each(printed) },
  'kimi-content-text': { call: contentPartsText, inputs: each(kinds) },
  'kimi-record-time': { now: '2026-01-01T00:00:00.000Z', call: parseRecordTime, inputs: each(times) },
  'kimi-id-from-output': { call: (data: string) => sessionId?.fromOutput?.(data) ?? null, inputs: each(outputs) },
  'kimi-screens': { call: (data: string) => [activity.kind === 'hooks_and_pty' && activity.detectIdle(data), adapter.detectFirstOutput(data)], inputs: each(screens) },
  'kimi-command-model': { platform: linux, files: { '/home/dev/.kimi-code/config.toml': documented }, call: on((command: string) => adapter.configuredModelFromCommand(command)), inputs: each(commands) },
  'kimi-session-index': { call: parseKimiSessionIndex, inputs: each(indexes) },
  'kimi-ids-in-folder': { call: kimiSessionIdsInFolder, inputs: ['/home/dev/shop', '/home/dev/shop///', 'C:/SHOP', '//server/share/', '/elsewhere', ''].map((folder): [string, string] => [folderIndex, folder]) },
  'kimi-compare-key': { call: kimiWorkDirCompareKey, inputs: each(['/A/b/', 'C:\\A\\B\\', 'c:', 'C:x', '\\\\Server\\Share\\', '//Server/x', '/', '', 'Rel\\A', '\u00c9:/x', 'C:/\u00c9/\u0130', '/a//']) },
  'kimi-wire-path-linux': { platform: linux, call: kimiMainWirePath, inputs: each(['/s/a', '/s/a/', 's']) },
  'kimi-wire-path-win32': { platform: windows, call: kimiMainWirePath, inputs: each(['C:\\s\\a', 'C:/s/a', '\\\\wsl.localhost\\Ubuntu\\s']) },
  'kimi-noise': { call: (line: string) => KIMI_NOISE_PATTERNS.some((pattern: RegExp) => pattern.test(line)), inputs: each(noise) },
  'kimi-cleanup': { call: cleanKimiTranscript, inputs: each(cleanups) },
  'kimi-fallback-paths-linux': { platform: linux, files: { '/home/dev/.nvm/versions/node/v24/x': '' }, call: on(kimiFallbackPaths), inputs: [[]] as [][] },
  'kimi-fallback-paths-win32': { platform: windows, files: { 'C:/x': '' }, call: on(kimiFallbackPaths), inputs: [[]] as [][] },
  'kimi-facts': {
    call: () => ({
      name: adapter.name, displayName: adapter.displayName, reportsCompaction: adapter.reportsCompaction, sessionType: adapter.sessionType, processNames: adapter.processNames, supportsCallerSessionId: adapter.supportsCallerSessionId, capturesInteractiveSessionId: adapter.capturesInteractiveSessionId,
      promptDelivery: [adapter.resumePromptDelivery, adapter.freshPromptDelivery], supportsWslCli: adapter.supportsWslCli, remoteCliName: adapter.remoteCliName, remoteFiles: adapter.remoteFiles(), permissions: adapter.permissions, defaultPermission: adapter.defaultPermission, scopesTranscriptReadsByTime: adapter.scopesTranscriptReadsByTime,
      subagentSpawnToolName: adapter.subagentSpawnToolName, fileChangeTools: adapter.fileChangeTools, exitSequence: adapter.getExitSequence(), reportsTurnEnd: adapter.runtime.reportsTurnEnd, activity: activity.kind, startsAtFirstPrompt: sessionId?.conversationStartsAtFirstPrompt, isFullRewrite: adapter.runtime.sessionHistory?.isFullRewrite, subagentTool: KIMI_SUBAGENT_TOOL, hookCopy: KIMI_WSL_HOOK_COPY_NAME,
    }),
    inputs: [[]] as [][],
  },
};
