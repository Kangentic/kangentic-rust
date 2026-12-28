import { OllamaAdapter, thinkFlag } from '../../../../../../../src/main/agent/adapters/ollama/ollama-adapter';
import { parseOllamaModelList, parseOllamaThinkLevels } from '../../../../../../../src/main/agent/adapters/ollama/capability-discovery';
import { placeFromStored, targetOfPlace } from '../../../../../../../src/main/agent/shared/cli-target';
import type { SettingsChangeSpec, SpawnCommandOptions } from '../../../../../../../src/main/agent/agent-adapter';
import type { StoredCliTarget } from '../../../../../../../src/shared/types';

const ones = <Value>(values: Value[]): [Value][] => values.map((value) => [value]);
const HELP = 'Flags:\n      --hidethinking   Hide thinking output (if provided)\n';

type Options = Partial<Omit<SpawnCommandOptions, 'cliTarget'>> & { stored?: StoredCliTarget };
const launch = ({ stored, ...options }: Options, levels: string[] | null) => {
  const adapter = new OllamaAdapter();
  const known = adapter as unknown as { reportedThinkLevels: Map<string, readonly string[]>; };
  if (levels) known.reportedThinkLevels = { get: () => levels } as unknown as Map<string, readonly string[]>;
  const whole = { taskId: 'task-1', cwd: '/projects/my-app', permissionMode: 'default', ...options, cliTarget: stored && targetOfPlace(placeFromStored(stored)) } as SpawnCommandOptions;
  const command = adapter.buildCommand(whole);
  return [command, adapter.configuredModelFromCommand(command)];
};
const wsl: StoredCliTarget = { kind: 'wsl', distro: 'Ubuntu', homeLinux: '/home/dev', homeUnc: '\\\\wsl.localhost\\Ubuntu\\home\\dev', uncRoot: '\\\\wsl.localhost\\Ubuntu', linuxCliPath: '/home/dev/my bin/ollama' };
const launches = (agentPath: string): [Options, string[] | null][] => {
  const base = { agentPath, shell: 'bash' };
  return [
    ...[undefined, '', 'bash', 'fish', 'nu', 'powershell', 'cmd', 'wsl.exe -d Ubuntu'].map((shell): [Options, null] => [{ agentPath, shell, prompt: '- fix the "broken" test\nit\'s 100% $HOME é🚀', model: ' qwen3:8b ', effort: ' high ' }, null]),
    [base, null], [{ ...base, model: '  ', prompt: '', effort: '' }, null], [{ ...base, model: 'a model', effort: 'x high' }, null],
    [{ ...base, effort: ' high ' }, ['high', 'low']], [{ ...base, effort: 'HIGH' }, ['high']], [{ ...base, effort: 'xhigh' }, ['high']], [{ ...base, effort: 'high' }, []],
    [{ ...base, resume: true, sessionId: 'x', permissionMode: 'bypassPermissions', prompt: 'go' }, null],
    [{ ...base, stored: wsl, prompt: 'go', effort: 'high' }, null],
  ];
};

export default {
  'ollama-facts': {
    call: () => {
      const adapter = new OllamaAdapter();
      return {
        name: adapter.name, displayName: adapter.displayName, sessionType: adapter.sessionType, supportsCallerSessionId: adapter.supportsCallerSessionId, resumePromptDelivery: adapter.resumePromptDelivery,
        permissions: adapter.permissions, defaultPermission: adapter.defaultPermission, supportsWslCli: adapter.supportsWslCli, remoteCliName: adapter.remoteCliName, liveTelemetryUnsupported: adapter.liveTelemetryUnsupported,
        reportsTurnEnd: adapter.runtime.reportsTurnEnd, activity: adapter.runtime.activity.kind, exitSequence: adapter.getExitSequence(), answerCapabilities: adapter.answerCapabilities,
        firstOutput: ['', ' '].map((data) => adapter.detectFirstOutput(data)), thinkFlag: thinkFlag('high'),
      };
    },
    inputs: [[]] as [][],
  },
  'ollama-versions': {
    call: (raw: string) => (new OllamaAdapter() as unknown as { detector: { config: { parseVersion(text: string): string | null } } }).detector.config.parseVersion(raw),
    inputs: ones(['ollama version is 0.40.14', 'Ollama Version Is\u00a00.9.0\n', '0.40.14', '', 'ollama version is ', 'Warning: could not connect\nollama version is 0.9', ' ollama version is 1']),
  },
  'ollama-think-levels': {
    call: parseOllamaThinkLevels,
    inputs: ones([
      '', HELP, `${HELP}      --think string[="true"]   Enable thinking mode: true/false or high/medium/low for supported models\n`, '--think string   true/false or max/high/low/off', '--think   HIGH/Medium or medium/low/HIGH', '\t--think=x a/b\r\n', '  --thinking a/b\n  --think-budget c/d\n',
      '--think_x a/b', '--think a/b/ /c d/e1/f', 'x --think a/b', '--think none', '--think é/a/b', '--think a/b\n--think c/d',
    ]),
  },
  'ollama-models': {
    call: parseOllamaModelList,
    inputs: ones([
      '', 'NAME    ID    SIZE    MODIFIED\n', 'NAME                ID              SIZE      MODIFIED\nllama3.2:latest     a80c4f17acd5    2.0 GB    2 days ago\ngemma2:2b           8ccf136fdd52    1.6 GB    1 week ago\n', 'b x\r\na y\r\n\r\nb z\r\n', '  \u00a0NAME x\n\ufeffa b\n', 'name x\nB\na\né\n🚀\n\uffee', 'a',
    ]),
  },
  'ollama-launch-linux': { platform: 'linux', files: { '/kept': '' }, call: launch, inputs: launches('/opt/my apps/ollama') },
  'ollama-launch-win32': { platform: 'win32', call: launch, inputs: launches('C:\\Program Files\\ollama.exe') },
  'ollama-configured-models': {
    call: (command: string) => new OllamaAdapter().configuredModelFromCommand(command),
    inputs: ones([
      '', 'ollama', 'ollama run', 'ollama run ', 'ollama run llama3.2', '  ollama  run  "my model" -- \'x\'', "ollama run 'my model'", 'ollama run ""', '"C:\\Program Files\\ollama.exe" run a:b', "'/opt/it'\\''s here/ollama' run m", "'C:/it\\'s here/ollama' run m", '/opt/my\\ apps/ollama run m', '& "C:\\x\\ollama.exe" run m',
      'ollama run --think=high llama3.2', 'ollama list', 'ollama -- run x', 'ollama run "open', "ollama run it's", 'my ollama run m', 'run run m', 'ollama\nrun\nm',
    ]),
  },
  'ollama-idle': {
    call: (data: string) => { const { activity } = new OllamaAdapter().runtime; return activity.kind === 'pty' && activity.detectIdle(data); },
    inputs: ones(['', '>>>', '>>> ', 'text\n>>> \r\n', 'text >>> ', '\x1b[?25l\x1b[2K>>> ', '\x1b[1m>>>\x1b[0m \x1b[0m', '>>> hello', '>>> Send a message (/? for help)', '\r>>> ', 'a\r\n>>>\n>>>', '>>>\n...']),
  },
  'ollama-injections': {
    call: (spec: Partial<SettingsChangeSpec>) => new OllamaAdapter().getInjectionSequence(spec as SettingsChangeSpec),
    inputs: ones<Partial<SettingsChangeSpec>>([{}, { model: 'a', modelChanged: true, effort: 'high', effortChanged: true }, { model: 'a', modelChanged: false, effort: 'high', effortChanged: true }, { model: 'a', modelChanged: true }, { model: '', modelChanged: true, effort: '', effortChanged: true }, { model: null, modelChanged: true, effort: null, effortChanged: true }] as Partial<SettingsChangeSpec>[]),
  },
};
