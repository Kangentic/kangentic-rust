import type { AgentParser, AgentStartupScreen } from '../../../../../../src/shared/types';
import type { UserSetupMatch } from '../../../../../../src/shared/error-reporting/user-configuration-error';
import {
  classifyLaunchOutput, launchOutputDetailTags, lineTooLongSentence, missingProgramOf, newestLineOf, otherFromOf, shellAtBarePrompt, unrecognizedTermOf, type TypedInput,
} from '../../../../../../src/main/pty/launch-output-class';
// What the original's own tests hand to the classifier, most of it captured from real shells.
import captured from './launch-outputs.json';
import * as launchOutput from '../../../../../../src/main/pty/launch-output-class';
import shellLines from './shell-lines.json';

export type Typed = Partial<Omit<TypedInput, 'shimPrograms'>> & { shimPrograms?: string[] };

const typedOf = ({ shimPrograms, ...typed }: Typed): TypedInput => ({ ...typed, ...(shimPrograms ? { shimPrograms: () => shimPrograms } : {}) });

const outputs = (text: string, inputs: Typed[]) => [
  otherFromOf(text), shellAtBarePrompt(text), newestLineOf(text), lineTooLongSentence(text),
  inputs.map((input) => {
    const typed = typedOf(input);
    const outputClass = classifyLaunchOutput(text, undefined, null, typed);
    return [outputClass, launchOutputDetailTags(text, outputClass, undefined, typed), unrecognizedTermOf(text, typed.typedLine, typed), missingProgramOf(text, typed.typedLine, typed)];
  }),
];

/** What an agent finds in its own output. */
export interface Agent { setup?: UserSetupMatch; missing?: string; screen?: AgentStartupScreen; waits?: boolean; recordsTurns?: boolean }

export const agentOf = (agent: Agent | undefined): AgentParser | undefined => agent && {
  identifyUserSetupFailure: () => agent.setup ?? null,
  namesMissingConversation: (_text: string, id: string) => id === agent.missing,
  namesStartupScreen: () => agent.screen ?? null,
  startupScreenWaitsOnUser: () => agent.waits === true,
  runtime: { streamOutput: { recordsEveryTurn: () => agent.recordsTurns === true } },
} as unknown as AgentParser;

const clear = '\x1b[2J\x1b[H';
const everyWay: Typed[] = [
  {}, { typedLine: 'clear; claude --resume x' }, { commandHead: 'claude' }, { typedLine: 'clear; claude', userTyped: true }, { typedLine: 'clear; claude', onHost: true }, { typedLine: 'cls & "C:\\Users\\dev\\claude.cmd" --x', shimPrograms: ['C:/Users/dev/node modules/claude.exe'] },
];
const made = [
  '', ' ', '\x1b[2J', 'bash: claude: command not found', 'zsh: command not found: claude', 'zsh: command not found:', '-bash: line 3: /opt/bin/node: not found', 'sh: 1: claude: not found',
  `dev@host:~$ clear; claude\r\n${clear}sh: claude: not found\r\ndev@host:~$ `, `dev@host:~$ clear; claude\r\n${clear}done\r\ndev@host:~$ `, `dev@host:~$ clear; claude\r\n${clear}dev@host:~$ `, `dev@host:~$ clear; claude\r\n${clear}welcome`,
  `$ clear; claude\r\n${clear}$ `, `$\x08$ c\x08clear; claude\r\n${clear}`, `ab\x08\x08\x08~/p % clear; claude\r\n${clear}~/p % `, `\u{1F600}\x08~/p % clear; claude\r\n${clear}~/p % `, `\u{1F600}\u{1F600}\x08\x08\x08~/p % clear; claude\r\n${clear}~/p % `,
  `PS C:\\dev> Clear-Host; & claude\r\n${clear}PS C:\\dev>`, `PS C:\\dev> Clear-Host; & claude\r\n${clear}+ ~~~~\r\nPS C:\\dev>`, `PS C:\\dev> Clear-Host; & claude\r\n${clear}  | ~~~~\r\nPS C:\\dev>`, `x> y Clear-Host; claude\r\n${clear}x`, `> Clear-Host; claude\r\n${clear}>`,
  `C:\\dev>cls & claude\r\n${clear}Access is denied.\r\n\r\nC:\\dev>`, `Microsoft Windows [Version 10.0.26300.1]\r\nC:\\dev>\r\n${clear}hello\r\nC:\\dev>`, `Microsoft Windows [Version 10.0.26300.1]\r\nwelcome\r\n${clear}hello\r\nC:\\dev>`, `Microsoft Windows [Version 10.0.26300.1]\r\nwelcome\r\n${clear}hello`,
  `Microsoft Windows [Version 10.0.26300.1]\r\ncls & claude\r\n${clear}hello`, `welcome\r\n${clear}hello`, 'ParserError:\r\nLine |\r\n   1 |  x', '    + CategoryInfo          : ObjectNotFound: (claude:String)', '+ FullyQualifiedErrorId : CommandNotFoundException',
  'Continue? [y/N]', 'Continue (yes/no)', 'Password:', 'Password:\r\n', 'Password: ', 'Loading 40%', 'Loading 40 %', '~ %', '~ %\x1b[7m%\x1b[27m', 'x\x1b[7m%\x1b[m \r', 'C:\\dev>cls & claude', 'Ready? clear; claude', 'really?', 'dev@host:~$ clear; claude', '\x1b(Bplain',
  'The command line is too long.', 'The input line is too long.\r\n\r\nC:\\dev>', 'Killed', 'zsh: killed     claude', 'fish: Job 1, \'claude\' terminated by signal SIGKILL (Forced quit)', '   ╰── terminated by SIGKILL (9)', '╰── core dumped with SIGSEGV (11)', 'Error: nu::shell::core_dumped',
  'Segmentation fault (core dumped)', 'zsh: segmentation fault  claude', 'fish: Job 1, \'claude\' terminated by signal SIGABRT (Abort)', 'error: Unknown option \'--x\'', 'ERROR: UNEXPECTED ARGUMENT', 'claude: invalid flag', 'zsh: bad CPU type in executable: claude',
  'zsh: exec format error: claude', '/bin/sh: 1: /x: Exec format error', 'bash: /x: cannot execute binary file: Exec format error', 'exec: Failed to execute process: \'/x\' the file could not be run by the operating system.', 'bash: /x: /bin/nope: bad interpreter: No such file or directory', 'zsh: permission denied: /x',
  'bash: /x: Permission denied', 'fish: The file \'/x\' is not executable by this user', 'fish: Unknown command: claude', 'Error: nu::shell::external_command', 'cat: \'/tmp/a/launch.sh\': No such file or directory', 'source: Error encountered while sourcing file \'/tmp/launch.fish\':', 'Error: nu::parser::sourced_file_not_found',
  '. : The term \'C:\\t\\launch.ps1\' is not recognized', 'claude : The term \'claude\' is not recognized as the name of a cmdlet,\r\nfunction\r\nAt line:1 char:1\r\n+ claude\r\n+ ~~~~~~\r\n    + CategoryInfo : x\r\n    + FullyQualifiedErrorId : CommandNotFoundException\r\nPS C:\\dev>',
  'profile.ps1: C:\\dev\\profile.ps1:12\r\nLine |\r\n  12 |  starship init\r\n     |  ~~~~~~~~\r\n     | The term \'starship\' is not recognized as a name of a cmdlet\r\n     | , function\r\nPS C:\\dev>', 'profile.ps1: C:\\dev\\profile.ps1:12\r\nLine |\r\n  12 |  starship init\r\n     |  ~~~~~~~~',
  '\'claude\' is not recognized as an internal or external command,\r\noperable program or batch file.', '\'"C:\\Users\\dev\\claude.cmd"\' is not recognized as an internal or external command', '\'C:\\Users\\dev\\node modules\\claude.exe\' is not recognized as an internal or external command', '\'ls &\' is not recognized as an internal or external command',
  'This version of C:\\x.exe is not compatible with the version of Windows you\'re running. Check', 'The process cannot access the file because it is being used by another process.', 'Program \'x.exe\' failed to run: The specified executable is not a valid application for this OS platform.',
  'ResourceUnavailable: Program \'x.exe\' failed to run: a: The process cannot access the file because it is being used by another process', 'The system cannot find the path specified.', `The system cannot find the path specified.\r\nC:\\dev>cls & claude\r\n${clear}hi`, `The system cannot find the path specified.\r\nC:\\dev>cls & claude\r\n${clear}The system cannot find the file specified.`,
  `'starship' is not recognized as an internal or external command,\r\nC:\\dev>cls & claude\r\n${clear}hi`, `sh: claude: not found\r\n${'line\r\n'.repeat(12)}`, `sh: claude: not found\r\n${'line\r\n'.repeat(11)}`, `sh: claude: not found\r\n${'sh: ls: not found\r\n'.repeat(12)}`,
  // An error of a script that lacks one of its rows.
  `x.ps1: C:\\dev\\x.ps1:12\r\nnothing\r\n  12 |  claude\r\n     | The term 'claude' is not recognized as a name of a cmdlet\r\n     | , function\r\nPS C:\\dev>`, `x.ps1: C:\\dev\\x.ps1:12\r\nLine |\r\nnothing\r\n     | The term 'claude' is not recognized as a name of a cmdlet\r\n     | , function\r\nPS C:\\dev>`,
  // The last line before the screen was cleared, and the first after it.
  `C:\\dev>cls & claude\r\nThe system cannot find the path specified.\r\n${clear}hi`, `C:\\dev>cls & claude\r\n${clear}The system cannot find the path specified.\r\nhi`, `sh: claude: not found\r\n${clear}hi`, `sh: claude: not found\r\n${clear}hi\r\n`,
  // A prompt of two characters.
  `~$ clear; claude\r\n${clear}~$ `, `~$ clear; claude\r\n${clear}hi\r\n~$ `,
  // Only the last 20,000 characters are read.
  `sh: claude: not found\r\n${' '.repeat(19_990)}`, `sh: claude: not found\r\n${' '.repeat(20_000)}`, `dev@host:~$ clear; claude\r\n${clear}dev@host:~$ \r\n${' '.repeat(20_000)}`, `dev@host:~$ clear; claude\r\n${clear}x${'\u{1F600}'.repeat(10_000)}\r\ndev@host:~$ `,
];

const typedLines: Array<[string, Typed]> = [
  ['node', { typedLine: 'clear; node x' }], ['NODE.EXE', { typedLine: 'clear; claude' }], ['/usr/bin/claude', { typedLine: 'clear; export A=\'b; c\'; export B="d\\"e"; export C=f; claude -p x' }], ['claude', { typedLine: 'clear; "claude" x' }], ['claude', { typedLine: 'clear; "claude x' }], ['it\'s', { typedLine: 'clear; \'it\'\'s\' x' }],
  ['claude', { typedLine: 'clear; ' }], ['x', { commandHead: '/opt/x' }], ['y', { commandHead: '/opt/x' }], ['y', {}], ['y', { typedLine: 'clear; claude y' }], ['Clear-Host', { typedLine: 'Clear-Host; & \'C:\\it\'\'s\\claude.ps1\' -p' }], ['C:\\it\'s\\claude.ps1', { typedLine: 'Clear-Host; & \'C:\\it\'\'s\\claude.ps1\' -p' }],
  ['claude.ps1', { typedLine: 'Clear-Host; & \'C:\\claude.ps1\' -p' }], ['cls', { typedLine: 'cls & claude' }], ['a b', { typedLine: 'cls & claude ab' }], ['C:\\\\Node\\claude.exe', { typedLine: 'cls & claude', shimPrograms: ['c:/node/Claude.EXE'] }], ['ls', { typedLine: 'cls & claude', userTyped: true }],
].map(([term, typed]) => [term as string, typed as Typed]);

const typedCases = typedLines.flatMap(([term, typed]) => [`sh: ${term}: not found`, `zsh: command not found: ${term}`, `'${term}' is not recognized as an internal or external command,`, `${term} : The term '${term}' is not recognized as the name`].map((text): [string, Typed[]] => [text, [typed]]));

const agents: Agent[] = [{}, { setup: { failure: 'login_required', line: 'Log in' }, screen: 'sign_in' }, { setup: { failure: 'bad_configuration', line: 'Bad' } }, { missing: 'one', screen: 'trust_prompt' }, { missing: 'two', screen: 'trust_prompt' }, { missing: '' }];

/** The output of a shell beside the line that was typed to it, most of it captured from real shells by the original's tests. 0.74.0 asks neither. */
const lineState = (text: string, typedLine: string | null) => {
  const { newestLineOf: newestLine, shellLineStateOf } = launchOutput as unknown as Record<string, (text: string, typedLine?: string) => string>;
  return [newestLine(text, typedLine ?? undefined), shellLineStateOf(text, typedLine ?? undefined)];
};
const LONG_LINE = `clear; eval "$(cat '/tmp/session/launch.sh')" '${'fix the export button '.repeat(1_100)}'`;
const shellLineCases: Array<[string, string | null]> = [
  ...(shellLines as Array<[string, string | null]>),
  // A line longer than the end that is read of any other output.
  ...['Update the theme now? [Y/n] ', 'dev@host:~$ '].map((before): [string, string] => [`${before}${LONG_LINE}`, LONG_LINE]),
  // The words of every other recorded output, against no line and against one they do not hold.
  ...made.flatMap((text): Array<[string, string | null]> => [[text, null], [text, 'clear; claude']]),
];

export const shellLineStates = { 'shell-line-states': { call: lineState, inputs: shellLineCases } };

export const recordings = {
  'launch-output': { call: outputs, inputs: [...(captured as Array<[string, Typed[]]>), ...made.map((text): [string, Typed[]] => [text, everyWay]), ...typedCases] },
  'launch-output-of-agent': {
    call: (agent: Agent, resumed: string | null) => {
      const outputClass = classifyLaunchOutput('Killed', agentOf(agent), resumed);
      return [outputClass, launchOutputDetailTags('Killed', outputClass, agentOf(agent))];
    },
    inputs: agents.flatMap((agent) => ['one', '', null].map((resumed) => [agent, resumed] as const)).map(([agent, resumed]): [Agent, string | null] => [agent, resumed]),
  },
};
