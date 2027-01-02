// What the desktop app at d1b1d8652 answers, which is newer than 0.74.0. Record it with `--original <clone>`.
import * as directives from '../../../../../../src/main/agent/shared/directive-builders';
import { withoutOwnProcessVariables } from '../../../../../../src/main/shared/child-env';
import * as made from '../../../../../../tests/fixtures/npm-shim-fixtures';
import { FOLDER, SHIM, call, scriptWithoutExtension, small, text, there, type Files, type Input } from '../recordings/npm-shim-target';

type Environment = Record<string, string>;

/** The shim of these lines, with only the files named. A case names what the shim may lead to. */
const shim = (content: string, environment: Environment, onDisk: string[], others: Files = {}): Input =>
  [SHIM, { ...Object.fromEntries(onDisk.map((name) => [name, ''])), ...others, [SHIM]: content }, environment];
const wrapper = (lines: string[], environment: Environment, onDisk: string[], others: Files = {}): Input => shim(text(...lines), environment, onDisk, others);

const SIBLING_NODE = `${FOLDER}\\node.exe`;
const KILO = 'node_modules\\@kilocode\\cli\\bin\\kilo';
const KILO_PATH = `${FOLDER}\\${KILO}`;
const npmKilo = made.npmCmdShim(KILO);

/** A script with no extension, by every generator and by hand, with and without the `node.exe` beside the shim. */
const withoutExtension: Input[] = [
  ...[
    npmKilo, made.npmCmdShim(KILO, { cmdShimVersion: '9.0.2' }), made.pnpmCmdShim(KILO, { nodeScript: true }), made.legacyNpmCmdShim(KILO), made.npmCmdShim(KILO, { programArguments: '--no-warnings' }), made.npmCmdShim(KILO, { programArguments: '--import=x' }),
    made.npmCmdShim(KILO, { program: '/bin/sh' }), made.npmCmdShim(KILO, { program: 'sh' }), made.npmCmdShim(KILO, { program: 'bun' }), made.npmDirectCmdShim(KILO), made.pnpmCmdShim(KILO, { nodeScript: false, nodePath: 'C:\\lib' }), made.pnpmCmdShim(KILO, { nodeScript: true, nodePath: 'C:\\lib' }),
    npmKilo.replace('CALL :find_dp0', 'CALL :find_dp0\r\n@SET NODE_NO_WARNINGS=1'),
  ].flatMap((content) => [[KILO_PATH], [KILO_PATH, SIBLING_NODE], []].map((onDisk) => shim(content, { _prog: 'C:\\old\\node.exe' }, [...onDisk, 'C:\\old\\node.exe']))),
  ...[
    ['set "FOO=1"', `node "%~dp0${KILO}" %*`], ['set /a FOO=1', `node "%~dp0${KILO}" %*`], ['set /a COUNT=1', 'set "NODE_EXE=node"', `"%NODE_EXE%" "%~dp0${KILO}" %*`], [`node "%~dp0${KILO}" run %*`], [`node "%~dp0${KILO}"`], [`node "run %~dp0${KILO}" %*`], ['cd /d C:\\work', `node "%~dp0${KILO}" %*`],
    ['goto start', ':start', 'set "FOO=1"', `"%PROGRAMS%\\node.exe" "%~dp0${KILO}" %*`],
  ].map((lines) => wrapper(lines, { PROGRAMS: 'C:\\old' }, [KILO_PATH, 'C:\\old\\node.exe'])),
  ...[
    'node "C:\\tools\\claude" %*', '"C:\\node\\node.exe" "C:\\tools\\claude" %*', '"C:\\gone\\node.exe" "C:\\tools\\claude" %*', '"C:\\tools\\claude" %*', 'node --no-warnings "C:\\tools\\claude" %*', 'set "NODE_PATH=C:\\lib"\r\nnode "C:\\tools\\claude" %*', 'cd /d "C:\\work"\r\nnode "C:\\tools\\claude" %*',
    'cd /d "C:\\work"\r\nsh "C:\\tools\\claude" %*', 'set /a FOO=1\r\nnode "C:\\tools\\claude" %*',
  ].map((line) => wrapper([line], {}, ['C:\\tools\\claude', 'C:\\node\\node.exe'])),
  ...[[], [`${FOLDER}\\global\\node_modules\\.bin\\node.exe`]].map((inner) => shim('@"%~dp0\\global\\node_modules\\.bin\\kilo.cmd"   %*\r\n', {}, [`${FOLDER}\\global\\node_modules\\@kilocode\\cli\\bin\\kilo`, SIBLING_NODE, ...inner], { [`${FOLDER}\\global\\node_modules\\.bin\\kilo.cmd`]: made.legacyNpmCmdShim('..\\@kilocode\\cli\\bin\\kilo') })),
  ...[there(), there([], [`${FOLDER}\\pwsh.exe`, SIBLING_NODE])].map((files): Input => [SHIM, { ...files, [SHIM]: scriptWithoutExtension }, {}]),
];

const LOCALAPPDATA = 'C:\\Users\\dev\\AppData\\Local';
const EXE = `${LOCALAPPDATA}\\Programs\\codex\\codex.exe`;
const EXE_LINE = '"%LOCALAPPDATA%\\Programs\\codex\\codex.exe" %*';
const APPDATA = 'C:\\Users\\dev\\AppData\\Roaming';
const SCRIPT = `${APPDATA}\\npm\\codex.js`;
const SCRIPT_WORD = '"%APPDATA%\\npm\\codex.js"';
const NODE = 'C:\\Program Files\\nodejs\\node.exe';
const PS1 = 'C:\\tools\\codex.ps1';
const INNER = 'C:\\npm\\codex.cmd';

const startsUnderVariable: Array<[line: string, environment: Environment, program: string]> = [
  [EXE_LINE, { LOCALAPPDATA }, EXE], [EXE_LINE.replace('LOCALAPPDATA', 'LocalAppData'), { LOCALAPPDATA }, EXE], ['"%CODEX_BIN%" %*', { CODEX_BIN: EXE }, EXE], ['"C:\\Users\\%USERNAME%\\codex.exe" %*', { USERNAME: 'dev' }, 'C:\\Users\\dev\\codex.exe'],
  ['"%ROOT%\\%EDITION%\\codex.exe" %*', { ROOT: 'D:\\tools', EDITION: 'stable' }, 'D:\\tools\\stable\\codex.exe'], ['"%ProgramFiles(x86)%\\Open AI\\codex.exe" %*', { 'ProgramFiles(x86)': 'C:\\Program Files (x86)' }, 'C:\\Program Files (x86)\\Open AI\\codex.exe'],
  ['@"%TOOLS%\\codex.exe" %*', { TOOLS: '\\\\server\\share' }, '\\\\server\\share\\codex.exe'], ['"%TOOLS%\\codex.exe" %*', { TOOLS: 'C:\\été 日本' }, 'C:\\été 日本\\codex.exe'], ['"C:\\100%%\\codex.exe" %*', {}, 'C:\\100%\\codex.exe'], ['"C:\\a^b!\\codex.exe" %*', {}, 'C:\\a^b!\\codex.exe'], ['"%TOOLS%^x\\codex.exe" %*', { TOOLS: 'C:\\a' }, 'C:\\a^x\\codex.exe'],
];

/** What a start may not guess at. Every path these could mean is there. */
const refused: Array<[lines: string[], environment: Environment]> = [
  [[EXE_LINE], {}], [['"C:\\%EMPTY%\\codex.exe" %*'], { EMPTY: '' }], [['set LOCALAPPDATA=', EXE_LINE], { LOCALAPPDATA }], [['"%ROOT:~0,3%codex.exe" %*'], { ROOT: 'C:\\tools' }], [['"%ROOT:a=b%\\codex.exe" %*'], { ROOT: 'C:\\tools' }], [['"!ROOT!\\codex.exe" %*'], { ROOT: 'C:\\tools' }],
  [['"%ROOT%\\!EDITION!\\codex.exe" %*'], { ROOT: 'C:\\tools', EDITION: 'stable' }], [['"%ROOT%\\codex.exe" %*'], { ROOT: '%DRIVE%\\tools', DRIVE: 'C:' }], [['"%ROOT%\\codex.exe" %*'], { ROOT: 'C:\\%NAME%', NAME: 'tools' }], [['"C:\\%ROOT%\\codex.exe" %*'], { ROOT: 'to"ols' }], [['"%ROOT%\\codex.exe" %*'], { ROOT: '\\tools' }],
  [['"%ROOT%\\codex.exe" %*'], { ROOT: '..\\tools' }], [['"%NODE_PATH%\\codex.exe" %*'], { NODE_PATH: 'C:\\tools' }], [['if not defined ROOT set "ROOT=C:\\tools"', '"%ROOT%\\codex.exe" %*'], { ROOT: 'C:\\tools' }], [['if not defined ROOT set "ROOT=C:\\tools"', '"C:\\tools\\codex.exe" %*'], {}], [['cd /d C:\\work', EXE_LINE], { LOCALAPPDATA }],
  [[EXE_LINE.replace('%*', 'exec %*')], { LOCALAPPDATA }], [['%NPM%\\codex.cmd %*'], { NPM: 'C:\\npm' }], [['"%NPM%\\codex.cmd" exec %*'], { NPM: 'C:\\npm' }], [['call "%NPM%\\codex.cmd" %*'], { NPM: 'C:\\npm' }], [['"%dp0%codex.exe" %*'], {}], [['"%1%\\codex.exe" %*'], {}], [[`"%NODE_HOME%\\node.exe" ${SCRIPT_WORD} %*`], { APPDATA }], [[`%NODE_EXE% ${SCRIPT_WORD} %*`], { APPDATA, NODE_EXE: NODE }],
];

/** A PowerShell in a variable: the lines before the start, the environment, and the word that starts it. */
const powerShells: Array<[lines: string[], environment: Environment, word?: string]> = [
  [['set "PS=%ROOT%\\pwsh.exe"', 'set "ROOT=D:\\new"'], { ROOT: 'C:\\old' }], [['set "PS=%PS%\\pwsh.exe"'], { PS: 'C:\\old' }], [['set "PS=D:\\new\\pwsh.exe"'], { PS: 'C:\\old\\pwsh.exe' }], [[], { PS: 'C:\\Power Shell\\pwsh.exe' }], [['set "PS=pwsh"'], {}], [['set "_prog=%ROOT%\\pwsh.exe"', 'set "ROOT=D:\\new"'], { ROOT: 'C:\\old' }, '"%_prog%"'],
  [['set "PS=%~dp0pwsh.exe"'], {}], [[], {}, 'set "PS=pwsh" & "%PS%"'], [[], { PS: '%ROOT%\\pwsh.exe', ROOT: 'C:\\old' }], [[], { PS: 'C:\\Power Shell\\pwsh.exe' }, '%PS%'], [['set PS='], { PS: 'C:\\old\\pwsh.exe' }], [[], { PS: '' }], [[], { PS: 'pwsh' }, '%PS%'], [[], { PS: '..\\pwsh.exe' }], [[], { PS: 'C:\\gone\\pwsh.exe' }], [[], { PS: 'C:\\old\\cmd.exe' }],
  [[], { ROOT: 'C:\\old' }, '"%ROOT%\\pwsh.exe"'], [[], {}, '"%ROOT%\\pwsh.exe"'], [['if defined CI set "PS=pwsh"'], {}],
];
const powerShellsOnDisk = [PS1, 'C:\\old\\pwsh.exe', 'D:\\new\\pwsh.exe', 'C:\\Power Shell\\pwsh.exe', `${FOLDER}\\pwsh.exe`];

const innerShim = '@echo off\r\n"C:\\codex\\codex.exe" %*\r\n';
const chained: Array<[lines: string[], inner: string]> = [
  [['set "FOO=1"', '"%NPM%\\codex.cmd" %*'], innerShim], [['set "FOO=1"', '"%CODEX_BIN%" %*'], innerShim], [['"%NPM%\\gone.cmd" %*'], innerShim], [['cmd /c "%NPM%\\codex.cmd" %*'], innerShim], [['"%NPM%\\codex.cmd" %*'], '"%NPM%\\codex.cmd" %*\r\n'], [['cd /d C:\\work', '"%NPM%\\codex.cmd" %*'], innerShim], [['"%NPM%\\codex.cmd" %* --full-auto'], innerShim],
  [['"C:\\other\\codex.exe" %*', '"%NPM%\\codex.cmd" %*'], innerShim], [['set "NODE_PATH=C:\\lib"', '"%NPM%\\codex.cmd" %*'], '@echo off\r\nnode "C:\\codex\\cli.js" %*\r\n'], [['set "ROOT=D:\\new"', '"%NPM%\\codex.cmd" %*'], '"%ROOT%\\codex.exe" %*\r\n'], [['set /a X=1', '"%NPM%\\codex.cmd" %*'], innerShim], [['"%NPM%\\codex.cmd" %*'], ''],
  ...(['codex.ps1', 'codex'] as const).map((file): [string[], string] => [['set "PROGRAMS=D:\\new"', '"%NPM%\\codex.cmd" %*'], `"%PROGRAMS%\\${file === 'codex' ? 'node' : 'pwsh'}.exe" "%~dp0${file}" %*\r\n`]),
  ...['rem', 'set "_prog=D:\\new\\pwsh.exe"'].map((line): [string[], string] => [[line, '"%NPM%\\codex.cmd" %*'], made.npmCmdShim('codex.ps1', { program: 'pwsh' })]), [['"%NPM%\\codex.cmd" %*'], 'goto start\r\n:start\r\nset "FOO=1"\r\n"%PROGRAMS%\\node.exe" "%~dp0codex" %*\r\n'],
];
const chainDisk = ['C:\\codex\\codex.exe', 'C:\\codex\\cli.js', 'C:\\npm\\codex.ps1', 'C:\\npm\\codex', ...['C:\\old', 'D:\\new'].flatMap((folder) => ['pwsh.exe', 'node.exe', 'codex.exe'].map((name) => `${folder}\\${name}`))];

const underVariable: Input[] = [
  ...startsUnderVariable.flatMap(([line, environment, program]) => [[program], []].map((onDisk) => wrapper([line], environment, onDisk))),
  wrapper(['setlocal', 'set "ROOT=D:\\shim"', '"%root%\\codex.exe" %*', 'exit /b %ERRORLEVEL%'], { Root: 'C:\\inherited' }, ['D:\\shim\\codex.exe', 'C:\\inherited\\codex.exe']),
  ...[{ ROOT: 'C:\\old' }, {}].map((environment) => wrapper(['set "ROOT=D:\\new" & "%ROOT%\\codex.exe" %*'], environment as Environment, ['C:\\old\\codex.exe', 'D:\\new\\codex.exe'])),
  ...refused.map(([lines, environment]) => wrapper(lines, environment, [EXE, SCRIPT, NODE, 'C:\\tools\\codex.exe', 'C:\\codex.exe', '\\tools\\codex.exe', INNER])),
  ...['node', '"%ProgramFiles%\\nodejs\\node.exe"', '"%NODE_EXE%"', '@"%NODE_EXE%"', '"%APPDATA%\\other.exe"'].map((word) => wrapper([`${word} ${SCRIPT_WORD} %*`], { APPDATA, ProgramFiles: 'C:\\Program Files', NODE_EXE: NODE }, [SCRIPT, NODE, `${APPDATA}\\other.exe`])),
  wrapper(['set "ROOT=D:\\shim"', '"%ROOT%\\pwsh.exe" -NoProfile -File "%ROOT%\\codex.ps1" %*'], { ROOT: 'C:\\inherited' }, ['D:\\shim\\pwsh.exe', 'D:\\shim\\codex.ps1', 'C:\\inherited\\pwsh.exe']),
  ...powerShells.map(([lines, environment, word]) => wrapper([...lines, `${word ?? '"%PS%"'} -File "${PS1}" %*`], environment, powerShellsOnDisk)),
  ...chained.map(([lines, inner]) => wrapper(lines, { NPM: 'C:\\npm', CODEX_BIN: INNER, ROOT: 'C:\\old', PROGRAMS: 'C:\\old', _prog: 'C:\\old\\pwsh.exe' }, chainDisk, { [INNER]: inner })),
  wrapper(['set "_prog=C:\\tools"', '"%_prog%\\claude.exe" %*'], {}, []),
  wrapper(['set "TOOLS=D:\\shim"', '"%~dp0node_modules\\.bin\\claude.cmd" %*'], { TOOLS: 'C:\\tools' }, [], { [`${FOLDER}\\node_modules\\.bin\\claude.cmd`]: '"%TOOLS%\\claude.exe" %*\r\n' }),
];

/** Shims that name what they start through variables, put together from a fixed seed. */
const mixed = (count: number): Input[] => {
  let seed = 20270101;
  const pick = <Item>(items: readonly Item[]): Item => {
    seed = (Math.imul(seed, 1103515245) + 12345) & 0x7fffffff;
    return items[(seed >> 8) % items.length];
  };
  const before = [
    'set "ROOT=D:\\new"', 'set "ROOT=%ROOT%"', 'set ROOT=', 'set "PS=%ROOT%\\pwsh.exe"', 'set "PS=pwsh"', 'set "_prog=node"', 'set "_prog=%~dp0node.exe"', 'set "N=%ROOT%\\node.exe"', 'set /a X=1', 'if defined CI set "ROOT=D:\\new"', 'setlocal', 'endlocal', 'goto start\r\n:start', 'rem x', 'set "NODE_PATH=C:\\lib"', 'cd /d C:\\work',
    'if exist "%~dp0node.exe" (\r\n  set "_prog=%~dp0node.exe"\r\n) else (\r\n  set "_prog=node"\r\n)', 'set "ROOT=%UNKNOWN%"',
  ];
  const programs = ['node', '@node', '"%N%"', '%N%', '"%_prog%"', '"%ROOT%\\node.exe"', '%ROOT%\\node.exe', '"%~dp0node.exe"', '"%PS%" -File', '%PS% -NoProfile -File', 'pwsh -File', '"%ROOT%\\pwsh.exe" -File', 'sh', '', '', ''];
  const targets = ['"%ROOT%\\codex.exe"', '"%ROOT%\\cli.js"', '"%ROOT%\\cli"', '"%ROOT%\\codex.ps1"', '"%ROOT%\\codex.cmd"', '"%WHOLE%"', '"%~dp0cli.js"', '"%~dp0cli"', '"%dp0%\\codex.ps1"', '"%~dp0inner.cmd"', '"C:\\old\\cli"', '"C:\\%SUB%\\cli"', '"%ROOT:~0,2%\\cli"', '"%PS%"'];
  const tails = [' %*', ' %*', ' %*', ' %*', ' %*', ' run %*', ' %* & exit /b', ''];
  const environments: Environment[] = [{}, { ROOT: 'C:\\old', PS: 'C:\\old\\pwsh.exe', N: 'C:\\old\\node.exe', WHOLE: 'C:\\old\\codex.exe', SUB: 'old' }, { Root: 'C:\\old', ps: 'powershell', WHOLE: 'C:\\old\\codex.cmd', _prog: 'C:\\old\\node.exe' }, { ROOT: '%SUB%\\x', SUB: 'C:', N: 'C:\\with space\\node.exe', WHOLE: 'codex.exe' }];
  const names = ['codex.exe', 'cli.js', 'cli', 'codex.ps1', 'node.exe', 'pwsh.exe'];
  const disk = ['C:\\old', 'D:\\new', FOLDER].flatMap((folder) => names.map((name) => `${folder}\\${name}`)).concat('C:\\with space\\node.exe');
  const content = (): string => [...Array.from({ length: pick([0, 1, 1, 2, 2, 3]) }, () => pick(before)), ...Array.from({ length: pick([1, 1, 1, 1, 2]) }, () => `${pick(programs)} ${pick(targets)}${pick(tails)}`.trimStart())].join(pick(['\r\n', '\r\n', '\r\n', ' & ']));
  return Array.from({ length: count }, () => {
    const gone = pick([[], [], [`${FOLDER}\\node.exe`, `${FOLDER}\\pwsh.exe`], ['D:\\new\\pwsh.exe', 'C:\\old\\node.exe'], ['C:\\old\\codex.exe', 'D:\\new\\cli']]);
    const inner = content();
    return shim(content(), pick(environments), disk.filter((name) => !gone.includes(name)), { [`${FOLDER}\\inner.cmd`]: inner, 'C:\\old\\codex.cmd': inner, 'D:\\new\\codex.cmd': inner });
  });
};

const HELPERS = ['/opt/Kangentic/chrome-sandbox', '/usr/lib/chromium/chrome-sandbox', '/home/dev/Kangentic/chrome-sandbox', '/opt/Kangentic/chrome-sandbox ', '/opt/kangentic/chrome-sandbox', ''];

export default {
  'without-own-process-variables': {
    call: withoutOwnProcessVariables,
    inputs: [
      [{ PATH: '/bin', CHROME_CRASHPAD_PIPE_NAME: 'x' }], [{ Chrome_Crashpad_Pipe_Name: 'x', OTHER: 'kept' }], [{ SET: 'value', UNSET: undefined }],
      ...HELPERS.map((helper) => [{ CHROME_DEVEL_SANDBOX: helper, OTHER: 'kept' }]), [{ chrome_devel_sandbox: '/opt/Kangentic/chrome-sandbox' }],
    ],
  },
  directives: {
    call: (name: string, ...values: unknown[]) => (directives as unknown as Record<string, (...values: unknown[]) => string>)[name](...values),
    inputs: [
      ['markCommandDetail', { whenTool: 'Bash', nested: ['tool_input', 'command'] }], ['extractShellOutputPath', 'path'], ['extractShellOutputPath', 'path', { nested: 'tool_response' }], ['extractShellOutputPath', 'path', { nested: '' }],
    ] as [string, ...unknown[]][],
  },
  'npm-shims-without-extension': { platform: 'win32', call, inputs: withoutExtension.map(small) },
  'npm-shims-variables': { platform: 'win32', call, inputs: underVariable.map(small) },
  'npm-shims-variables-mixed': { platform: 'win32', call, inputs: mixed(900).map(small) },
};
