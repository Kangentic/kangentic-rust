import * as shims from '../../../../../../src/main/agent/shared/npm-shim-target';
import * as made from '../../../../../../tests/fixtures/npm-shim-fixtures';

export type Files = Record<string, string>;
type Environment = Record<string, string>;
export type Input = [shim: string, files: Files, environment: Environment];

export const FOLDER = 'C:\\Users\\dev\\shims';
export const SHIM = `${FOLDER}\\claude.cmd`;
const INNER = `${FOLDER}\\node_modules\\.bin\\claude.cmd`;
const EXE = 'C:\\tools\\claude\\claude.exe';
const JS = 'D:\\apps\\claude\\cli.js';
const PS1 = 'C:\\tools\\claude\\claude.ps1';
const NODE = 'C:\\node\\node.exe';
const NODE_PATH = 'C:\\Users\\dev\\pnpm\\node_modules';
const WINDOWS_POWERSHELL = 'C:\\Windows\\System32\\WindowsPowerShell\\v1.0\\powershell.exe';

/** What the shims below may lead to, each there unless a case says otherwise. */
const onDisk = [
  EXE, JS, PS1, NODE, WINDOWS_POWERSHELL, 'C:\\tools\\claude.exe', 'C:\\tools\\claude.cmd', 'C:\\tools\\claude.py', 'C:\\tools\\claude', 'C:\\tools\\runner.exe', 'C:\\tools\\claude.BAT', 'D:\\apps\\claude\\cli.MJS', 'C:\\Program Files (x86)\\claude\\claude.exe',
  'C:\\Program Files\\PowerShell\\7\\pwsh.exe', 'C:\\cdtools\\claude.exe', 'C:\\été\\claude.exe', '\\\\server\\share\\claude.exe', '\\\\server\\share\\pwsh.exe', 'C:\\a\\pwsh.exe', 'C:\\b\\pwsh.exe', 'C:\\tools\\bun.exe',
  ...['claude.ps1', 'cli.js', 'cli.cjs', 'Tool.PS1', 'tool.sh', 'tool.py', 'tool', 'bin\\claude.exe', 'bin\\tool.ps1', 'pkg\\cli.js', 'pkg\\bin\\claude.exe', 'pkg\\tool.ps1'].map((name) => `${FOLDER}\\${name}`),
];
export const there = (without: string[] = [], extra: string[] = []): Files => Object.fromEntries([...onDisk, ...extra].filter((name) => !without.includes(name)).map((name) => [name, '']));
export const text = (...lines: string[]): string => ['@echo off', ...lines, ''].join('\r\n');
const input = (content: string, environment: Environment = {}, files: Files = there()): Input => [SHIM, { ...files, [SHIM]: content }, environment];
const lines = (...content: string[]): Input => input(text(...content));

export const call = (shim: string, files: Files, environment: Environment) => {
  const dependencies = {
    readFile: (candidate: string): string => {
      if (files[candidate] === undefined) throw new Error('ENOENT');
      return files[candidate];
    },
    // `existsSync` knows a folder as well.
    fileExists: (candidate: string): boolean => files[candidate] !== undefined || Object.keys(files).some((name) => name.startsWith(`${candidate}\\`)),
    environment,
  };
  return [
    shims.directLaunchOfBatchShim(shim, dependencies),
    shims.batchShimGiveUpDetailOf(shim, dependencies),
    shims.batchShimProgramsOf(shim, dependencies),
    shims.npmShimTargetPath(shim, dependencies),
    shims.missingNpmShimTarget(shim, dependencies),
  ];
};

const passing = [
  '"C:\\tools\\claude\\claude.exe" %*', '"\\\\server\\share\\claude.exe" %*', `node "${JS}" %*`, '"%LOCALAPPDATA%\\Programs\\claude\\claude.exe" %*', 'node %~dp0cli.js %*', 'C:\\tools\\claude.exe %*', 'call "%APPDATA%\\npm\\claude.cmd" %*', '"C:\\tools\\claude.bat" %*',
  '"..\\lib\\claude.exe" %*', '"%dp0%\\node.exe" %*', 'cd /d "C:\\work" & call "C:\\tools\\claude.cmd" %*', 'cd /d "C:\\work" & node %~dp0cli.js %*', '@"C:\\tools\\claude.bat" %*', '@call "%APPDATA%\\npm\\claude.cmd" %*', 'CALL "C:\\tools\\claude.cmd" %*', 'node %dp0%\\cli.js %*',
  '"C:\\a\\first.exe" %*\r\n"..\\b\\second.exe" %*', `@echo off & "${EXE}" %*`, '@"C:\\Program Files (x86)\\claude\\claude.exe" %*', `"${EXE}" ^\r\n  %*`, 'set "CLAUDE_ARGS=%*"\r\n"C:\\tools\\claude.exe" %CLAUDE_ARGS%', `@rem ${EXE}\r\n@"${EXE}"  %*`,
  `"${NODE}" "${JS}" %*`, `node.exe "${JS}" %*`, `"%~dp0node.exe" "${JS}" %*`, `powershell -NoProfile -File "${PS1}" %*`, '"C:\\Windows\\System32\\cmd.exe" /c "C:\\tools\\claude.cmd" %*', '"C:\\Windows\\System32\\cmd.exe" /c "C:\\tools\\claude.BAT" %*', `"C:\\tools\\runner.exe" "${EXE}" %*`,
  `"${EXE}" --verbose %*`, `"${EXE}" %* & exit /b`, `"${EXE}" %*\r\n"C:\\other\\claude.exe" %*`, `"C:\\tools\\bun.exe" "${JS}" %*`, `cd /d "C:\\work"\r\n"${EXE}" %*`, `set "NODE_PATH=C:\\lib"\r\nnode "${JS}" %*`, 'python "C:\\tools\\claude.py" %*', 'sh "C:\\tools\\claude" %*',
  '"C:\\%TOOLS%\\claude.exe" %*', 'node "D:\\apps\\claude\\cli.MJS" %*', '"C:\\gone\\claude.exe" %*', '"C:\\été\\claude.exe" %*', `set "NODE_PATH=C:\\lib"\r\n"${EXE}" %*`,
];
const beside = [
  ['call "C:\\tools\\env.cmd"', '#'], ['if exist "C:\\work" cd /d "C:\\work"', '#'], ['pushd "C:\\work"', '#'], ['@cd /d C:\\work', '#'], ['setlocal EnableDelayedExpansion', '#'], ['"C:\\tools\\prepare.exe"', '#'], ['#', 'if errorlevel 1 pause'],
  ['@echo off & cd /d "C:\\work"', '#'], ['title Claude & call "C:\\tools\\env.cmd"', '#'], ['set "dp0=%~dp0" & cd /d C:\\work', '#'], ['#', 'echo done & call "C:\\tools\\cleanup.cmd"'], ['echo y | #'], ['echo off || #'], ['setlocal', '#', 'exit /b %ERRORLEVEL%'],
  ['title Claude', ':: a comment', '#', 'endlocal'], ['set "dp0=%~dp0"', '#'], ['setlocal EnableExtensions DisableDelayedExpansion', '#'], ['rem setup & cd /d C:\\work', '#'], ['#', 'goto :eof'], ['#', 'goto eof '], ['echo.', '#'], ['echo(x', '#'], ['echoes', '#'],
  ['set "ANTHROPIC_BASE_URL=http://localhost:8080"', '#'], ['set "PATHEXT=.EXE"', '#'], ['set "_prog=x"', '#'], ['set ANTHROPIC_API_KEY=', '#'], ['set /a COUNT=1', '#'], ['set "PATH=!PATH!;C:\\tools"', '#'], ['set "NODE_PATH=C:\\lib"', '#'],
];

/** Lines a shim runs before it starts its script. */
const sets = [
  ['SET dp0=%~dp0', 'SET "FOO=bar"'], ['SET "PATH=%~dp0bin;%PATH%"'], ['set "ROOT=%dp0%tools"', 'set "CFG=%ROOT%\\cfg 100%%"'], ['echo x & set FOO=1 & echo y'], ['@set "FOO=1"'], ['SET foo=1'], ['set "MY-VAR=1"'], ['setlocal', 'set "FOO=1"', 'endlocal', 'set "BAR=2"'],
  ['set /p FOO=x'], ['if defined CI (set FOO=1)'], ['if defined CI (', '  set "FOO=1"', ')'], ['if defined CI set "FOO=1"'], ['if defined CI echo x & set "FOO=1"'], ['ver >nul ||set FOO=1'], ['goto start', ':start', 'set "FOO=1"'], [':start', 'set "FOO=1"'], ['call :setup', 'set "FOO=1"'],
  ['if not exist "%~dp0claude.ps1" exit /b 1', 'set "FOO=1"'], ['set "FOO=!BAR!"'], ['set "FOO=%NOT_SET%"'], ['set "FOO=%1"'], ['set "PATH=%PATH:;C:\\old=%"'], ['set PATH='], ['set "ComSpec="'], ['set SystemRoot='], ['set "windir="'], ['set comspec='], ['set %X%=a>b'], ['if defined CI (set FOO=)'],
  ['set FOO=a^&b'], ['if exist "%~dp0bin" (', '  set "PATH=%~dp0bin;%PATH%"', ')'], ['ver >nul && set FOO=1'], ['for %%f in (a) do set "FOO=%%f"'], ['set FOO=1 | more'], ['set FOO= | more'], ['set FOO=a"b'], ['set FOO=1>nul'], ['set FOO=1 2>nul'], ['set "%X%=1"'], ['set "A!B=1"'], ['set "%X%="'],
  ['call set "FOO=1"'], ['set/a FOO=1'], ['set "dp0=D:\\other\\"'], ['goto start', 'set "FOO=1"', ':start'], ['if defined CI goto start', 'set "FOO=1"', ':start'], ['set PATH=C:\\Program Files (x86)\\tools'], ['set "X=%PATHEXT%"'], ['set "FOO=a>b"'], ['title "Claude (work"', 'set "TOOLS=C:\\Program Files (x86)\\R&D"'],
  ['if not exist "%~dp0logs" (', '  mkdir "%~dp0logs"', ')', 'set "FOO=1"'], ['rem set "FOO=old"', ':: set /a COUNT=1', 'echo ready & rem set BAR=1', 'set "FOO=1"'], ['set FOO=1 & set BAR=%FOO%'], ['set INHERITED=1 & set BAR=%inherited%'], ['set "INHERITED=new"', 'set "BAR=%INHERITED%"'], ['set "FOO=1"', 'set "foo=2"'],
  ['SET INHERITED='], ['set "inherited="'], ['set "FOO=1"', 'set foo='], ['set FOO=', 'set "foo=2"'], ['set INHERITED=', 'set "BAR=%INHERITED%"'], ['setlocal', 'set FOO=', 'endlocal'], ['set FOO=', 'setlocal', 'set FOO=1', 'endlocal'], ['set "X=1" & powershell -File "%~dp0nothing.ps1"'], ['endlocal'],
  ['set "FOO'], ['set "FOO=a'], ['set FOO'], ['set =a'], ['set "FO"O=1'], ['set "FOO=été 😀"'], ['set "FOO=%~DP0x"'], ['set "FOO=50%"'], ['set "FOO=%a:b%"'], ['set\u00a0FOO=1'], ['@@ set "FOO=1"'], ['else set FOO=1'], ['REM\tset /a X=1'], [':'], ['set FOO=(1)'],
];
const START = 'powershell -NoProfile -File "%~dp0claude.ps1" %*';

const trampolines = [
  ['@powershell -NoProfile -ExecutionPolicy Bypass -File', 'claude.ps1'], ['@"C:\\Program Files\\PowerShell\\7\\pwsh.exe" -NoProfile -File', 'claude.ps1'], ['"%SystemRoot%\\System32\\WindowsPowerShell\\v1.0\\powershell.exe" -NoProfile -File', 'claude.ps1'], ['"tools\\pwsh.exe" -File', 'claude.ps1'],
  ['"\\tools\\pwsh.exe" -File', 'claude.ps1'], ['"\\\\server\\share\\pwsh.exe" -File', 'claude.ps1'], ['@powershell -Version 5.1 -ExecutionPolicy:Bypass -File', 'claude.ps1'], ['@"%~dp0pwsh.exe" -NoProfile -File', 'claude.ps1'], ['@powershell -WindowStyle "Hidden" -File', 'claude.ps1'],
  ['@powershell /NoProfile -File', 'claude.ps1'], ['@powershell -Command "echo', 'claude.ps1'], ['cmd', 'claude.ps1'], ['', 'claude.ps1'], ['@', 'claude.ps1'], ['"%~dp0\\"', 'claude.ps1'], ['"C:\\gone\\pwsh.exe"', 'claude.ps1'], ['"PowerShell.EXE"', 'claude.ps1'],
];
const ps1Shims = [
  ['if not exist "%~dp0claude.ps1" exit /b 1', START], ['if exist "%~dp0pwsh.exe" ( "%~dp0pwsh.exe" -File "%~dp0claude.ps1" %*', ') else ( pwsh -File "%~dp0claude.ps1" %*', ')'], ['if %errorlevel% equ 0 (', '    pwsh -noprofile -file "%~dp0claude.ps1" %*', ') else (', '    powershell -noprofile -file "%~dp0claude.ps1" %*', ')'],
  ['powershell -NoProfile -File "%~dp0claude.ps1" --verbose %*'], ['if defined CI (', '  pwsh -NoProfile -File "%~dp0claude.ps1" %*', ') else (', '  pwsh -File "%~dp0claude.ps1" %*', ')'], ['if exist "C:\\a\\pwsh.exe" (', '  "C:\\a\\pwsh.exe" -File "%~dp0claude.ps1" %*', ') else (', '  "C:\\b\\pwsh.exe" -File "%~dp0claude.ps1" %*', ')'],
  ['powershell -NoProfile -File "%~dp0claude.ps1"'], ['if defined CI (', `  ${START}`, ') else (', `  ${START} & echo done`, ')'], ['if defined PWSH (', '  "%PWSH%" -File "%~dp0claude.ps1" %*', ') else (', '  pwsh -File "%~dp0claude.ps1" %*', ')'], ['set "MY=pwsh"', 'set "MY=C:\\a\\pwsh.exe"', '"%MY%" -File "%~dp0claude.ps1" %*'],
  ['SET "_PNPM_X=1"', START, 'set /a CODE=%ERRORLEVEL%'], ['call :setenv', START, 'exit /b', ':setenv', 'set "URL=http://proxy.invalid"'], [START, 'exit /b', ':later', 'set "FOO=1"'], ['goto start', ':start', START, '@SET "_PNPM_EXIT_CODE=%ERRORLEVEL%"'], ['goto start', ':start', START, 'set "FOO=1"'], ['set "X=1" & ' + START],
];

const launchers = [
  ['codex.exe %1 %2 %3'], ['codex.exe "%~1" "%~2"'], ['set "ARGUMENTS=%1 %2"', 'codex.exe %ARGUMENTS%'], ['set ARGUMENTS=', ':next', 'if "%~1"=="" goto run', 'set ARGUMENTS=%ARGUMENTS% %1', 'shift', 'goto next', ':run', 'codex.exe %ARGUMENTS%'], [':next', 'set ARGUMENTS=%ARGUMENTS% %1& shift', 'codex.exe %ARGUMENTS%'],
  ['codex.exe %VERSION%1'], ['codex.exe %VERSION% %1'], ['codex.exe %VERSION%%1'], ['node %~dp0cli.js'], ['if "%1"=="" echo no arguments', 'codex.exe'], ['rem codex.exe %1 %2', ':: shift', 'codex.exe'], ['powershell.exe -NoProfile -File %~dp0codex.ps1 %1 %2'], ['"C:\\Program Files\\PowerShell\\7\\pwsh.exe" -Command codex %1'],
  ['set "PS=pwsh"', '"%PS%" -File "C:\\tools\\codex.ps1" %1'], ['node --version >nul 2>&1', 'powershell -File codex.ps1 %1'], ['@node "C:\\tools\\cli.js" %1 %2'], ['%~dp0node.exe %~dp0cli.js %1'], ['"%_prog%" "C:\\tools\\cli.mjs" %1'], ['if exist "C:\\tools\\codex.exe" (', '  set FOUND=1', ') else (', '  node cli.js %1', ')'],
  ['cmd /d /c node cli.js %1'], ['"%COMSPEC%" /s /c "node cli.js %1"'], ['"C:\\tools\\codex\\codex.exe" %1 %2'], ['start "" /b /wait codex.exe %1'], ['if "%1"=="" codex.exe'], ['if ""%1""=="""" codex.exe'], ['start /b "" codex.exe %1'], ['path\\to\\codex.exe %1'], ['copy.exe %1'], ['@@node cli.js %1'], ['cd..'], ['exit/b 1'],
  ['goto:eof'], ['where.exe codex'], ['if ""%1""=="""" goto doneStart', 'if ""%1""==""-flag"" goto next', 'shift', ':doneStart'], ['call "%APPDATA%\\npm\\codex.cmd" %1 %2'], ['codex %1 %2'], ['setlocal', 'cd /d "%~dp0"', 'set NODE_PATH=C:\\node\\node.exe', 'if exist "C:\\a\\codex.exe" goto done', 'call :done', ':done', 'exit /b 1'],
  ['if "%1"=="" (', '  set FOUND=1', ') else (', '  set FOUND=2', ')'], ['echo Install node.js (v18) first', 'for %%p in (node.exe pwsh.exe) do set FOUND=%%p'], ['if not defined X if /i "%1" equ "y" codex.exe %~f2'], ['if errorlevel 1 (echo a (b) c) else node x.js'], ['rem %*', ':: %*', 'echo %*', 'echo(%*', '@echo off & rem %*'],
  Array.from({ length: 8 }, () => 'rem a line'), Array.from({ length: 9 }, () => 'rem a line'), [...Array.from({ length: 48 }, () => 'rem a line'), '', '  '], Array.from({ length: 49 }, () => 'rem a line'),
];

const chain = (outer: string, inner: string, environment: Environment = {}, extra: string[] = []): Input => [SHIM, { ...there([], extra), [SHIM]: outer, [INNER]: inner }, environment];
const innerJs = made.npmCmdShim('..\\..\\cli.js');
const innerPs1 = made.pnpmPs1CmdShim('..\\..\\bin\\tool.ps1');
const toInner = made.npmDirectCmdShim('node_modules\\.bin\\claude.cmd');
const hops = (count: number): Files => Object.fromEntries(Array.from({ length: count }, (_, hop) => [hop === 0 ? SHIM : `${FOLDER}\\next${hop}.cmd`, hop === count - 1 ? made.npmCmdShim('cli.js') : made.npmDirectCmdShim(`next${hop + 1}.cmd`)]));

/** Started since 0.74.0, so its answer is recorded in `fixtures/newer`. */
export const scriptWithoutExtension = made.npmCmdShim('tool');
const sibling = there([], [`${FOLDER}\\pwsh.exe`, `${FOLDER}\\node.exe`]);
const shimTexts = [
  ...['cli.js', 'bin\\claude.exe', 'bin\\tool.ps1', 'tool', 'tool.sh', 'tool.py', 'gone.js', 'cli.cjs', '\\\\', 'cli.js'].map((target) => made.npmCmdShim(target)),
  ...['', '-NoProfile'].flatMap((programArguments) => (['8.0.0', '9.0.2'] as const).map((cmdShimVersion) => made.npmCmdShim('bin\\tool.ps1', { program: 'pwsh', programArguments, cmdShimVersion }))),
  made.legacyNpmCmdShim('cli.js'), made.minimalCmdShim('cli.js'), made.npmPs1Shim('pkg/cli.js'), made.npmShShim('../vitest/vitest.mjs'), 'exec "$PROG_EXE"  "$basedir_win/cli.js" "$@"\n', made.pnpmCmdShim('cli.js', { nodeScript: true }), made.pnpmCmdShim('cli.js', { nodeScript: true, nodePath: NODE_PATH }),
  made.pnpmCmdShim('bin\\claude.exe', { nodeScript: false, nodePath: NODE_PATH }), made.pnpmPs1CmdShim('bin\\tool.ps1'), made.pnpmPs1CmdShim('Tool.PS1'), made.pnpmPs1CmdShim('bin\\tool.ps1', { programArguments: '-NoProfile' }), made.pnpmPs1CmdShim('bin\\tool.ps1', { nodePath: NODE_PATH }), made.pnpm12NonAsciiPs1CmdShim('bin\\tool.ps1'),
  made.scoopPs1CmdShim(PS1), made.npmDirectCmdShim('bin\\tool.ps1'), `@SET "NODE_PATH=C:\\x"\r\n${made.npmDirectCmdShim('bin\\tool.ps1')}`, `${made.npmCmdShim('bin\\claude.exe')}\r\nREM SET "NODE_PATH=C:\\x"\r\n`, '', '@echo off\nnode %~DP0cli.js %*\n', '@IF EXIST "%~dp0\\node.exe" (\r\n  "%~dp0\\node.exe" %*\r\n)\r\n',
  made.pnpmPs1CmdShim('bin\\tool.ps1').replace('@SETLOCAL', '@SETLOCAL\r\n@SET "URL=https://proxy.invalid"'), made.npmCmdShim('bin\\tool.ps1', { program: 'pwsh' }).replace('CALL :find_dp0', 'CALL :find_dp0\r\nSET "URL=https://proxy.invalid"'),
];

/** The same pieces in every kind of order, from a fixed seed. */
const mixed = (count: number): Input[] => {
  let seed = 20261224;
  const pick = <Item>(items: readonly Item[]): Item => {
    seed = (Math.imul(seed, 1103515245) + 12345) & 0x7fffffff;
    return items[(seed >> 8) % items.length];
  };
  const pieces = [...sets.flat(), ...launchers.slice(0, 45).flat(), ...passing, ...beside.flat().filter((line) => line !== '#'), ...ps1Shims.flat(), START, `"${EXE}" %*`, `"${PS1}" %*`, 'node "%~dp0cli.js" %*', '"%~dp0bin\\claude.exe" %*'];
  const joints = ['\r\n', '\r\n', '\r\n', '\r\n', '\n', ' & ', ' && ', ' || ', ' | ', ' (', ')\r\n', ' ^\r\n', '^', '"', '%'];
  const environments: Environment[] = [{}, { Path: 'C:\\Windows', INHERITED: 'old' }, { FOO: 'x', SystemRoot: 'C:\\Windows' }];
  return Array.from({ length: count }, () => {
    const length = pick([1, 2, 2, 3, 3, 4, 5]);
    const content = Array.from({ length }, () => pick(pieces) + pick(joints)).join('') + pick([START, `"${EXE}" %*`, 'node "%~dp0cli.js" %*', '', '%*']);
    return [SHIM, { ...Object.fromEntries([EXE, JS, PS1, NODE, `${FOLDER}\\claude.ps1`, `${FOLDER}\\cli.js`, `${FOLDER}\\bin\\claude.exe`].map((name) => [name, ''])), [SHIM]: content }, pick(environments)];
  });
};

const inherited = { Path: 'C:\\Windows', INHERITED: 'old', PATHEXT: '.COM;.EXE', SYSTEMROOT: 'C:\\Windows' };

/** Without the files no shim of the case names, which are never looked for. */
export const small = ([shim, files, environment]: Input): Input => {
  const contents = Object.values(files).join('\n').toLowerCase();
  const isNamed = ([name, content]: [string, string]): boolean => content !== '' || /\\(?:node|pwsh)\.exe$/.test(name) || contents.includes(name.toLowerCase().split('\\').at(-1) ?? '');
  return [shim, Object.fromEntries(Object.entries(files).filter(isNamed)), environment];
};

export const recordings = {
  'npm-shims': {
    platform: 'win32',
    call,
    inputs: ([
      ...passing.map((line) => lines(line)),
      input(text(`"${NODE}" "${JS}" %*`), {}, there([NODE])), input(text(`"%~dp0node.exe" "${JS}" %*`), {}, sibling),
      ...beside.flatMap((around) => [`"${EXE}" %*`, `node "${JS}" %*`, `powershell -NoProfile -File "${PS1}" %*`].map((start) => lines(...around.map((line) => line.replace('#', start))))),
      ...sets.flatMap((before) => [{}, inherited].map((environment) => input(text(...before, START), environment))),
      ...sets.flatMap((before) => ['"%~dp0\\bin\\claude.exe" %*', 'node "%~dp0\\cli.js" %*'].map((start) => input(text(...before, start), inherited))),
      ...trampolines.flatMap(([start, target]) => [{}, inherited, { SystemRoot: '' }].map((environment) => input(made.powerShellTrampolineCmdShim(start, target), environment))),
      input(made.powerShellTrampolineCmdShim('@"%~dp0pwsh.exe" -NoProfile -File', 'claude.ps1'), {}, sibling),
      ...ps1Shims.flatMap((content) => [there(), sibling].map((files) => input(text(...content), {}, files))),
      ...launchers.map((content) => lines(...content)), input(Array.from({ length: 3 }, () => 'rem x').join('\n')),
      ...shimTexts.filter((content) => content !== scriptWithoutExtension).flatMap((content) => [there(), sibling].map((files) => input(content, {}, files))),
      chain(toInner, innerJs), chain(made.pnpmCmdShim('node_modules\\.bin\\claude.cmd', { nodeScript: false }), innerJs), chain(toInner, innerJs, {}, [`${FOLDER}\\node_modules\\.bin\\node.exe`]), chain(toInner.replace('@ECHO off', '@ECHO off\r\nSET FOO='), innerJs), chain(toInner, made.npmCmdShim('..\\..\\bin\\claude.exe')),
      chain(made.pnpmCmdShim('node_modules\\.bin\\claude.cmd', { nodeScript: false, nodePath: NODE_PATH }), innerJs), chain(made.pnpmCmdShim('node_modules\\.bin\\claude.cmd', { nodeScript: false, nodePath: NODE_PATH }), made.npmCmdShim('..\\..\\bin\\claude.exe')), chain(made.pnpmCmdShim('node_modules\\.bin\\claude.cmd', { nodeScript: false, nodePath: NODE_PATH }), innerPs1),
      chain(toInner, innerPs1), chain(toInner, innerPs1, {}, [`${FOLDER}\\node_modules\\.bin\\pwsh.exe`]), chain(text('set URL=https://proxy.invalid', '"%~dp0node_modules\\.bin\\claude.cmd" %*'), innerPs1), chain(text('set /p URL=Endpoint: ', '"%~dp0node_modules\\.bin\\claude.cmd" %*'), innerPs1),
      chain(toInner, text('"%LOCALAPPDATA%\\claude.exe" %*')), chain(toInner, text('"C:\\gone\\claude.exe" %*')), chain(text('set "DIR=C:\\cfg"', '"%~dp0node_modules\\.bin\\claude.cmd" %*'), text(`"${EXE}" %*`)), chain(text('if defined CI set "DIR=C:\\cfg"', '"%~dp0node_modules\\.bin\\claude.cmd" %*'), text(`"${EXE}" %*`)),
      ...[1, 2, 3, 4].map((count): Input => [SHIM, { ...there(), ...hops(count) }, {}]), input(made.npmDirectCmdShim('claude.cmd')), [SHIM, there(), {}],
      ['C:\\claude.cmd', { 'C:\\claude.cmd': text('set "PATH=%~dp0bin;%PATH%"', START), 'C:\\claude.ps1': '' }, { Path: 'C:\\Windows' }], ['C:/tools/claude.cmd', { 'C:/tools/claude.cmd': text('set "HERE=%~dp0"', START), 'C:\\tools\\claude.ps1': '' }, {}],
    ] as Input[]).map(small),
  },
  'npm-shims-mixed': { platform: 'win32', call, inputs: mixed(700).map(small) },
  'npm-shims-linux': { platform: 'linux', call, inputs: [['/shims/a.cmd', { '/shims/a.cmd': made.npmCmdShim('pkg\\cli.js'), '/shims/pkg/cli.js': '' }, {}], ['/shims/a.cmd', { '/shims/a.cmd': text('set "HERE=%~dp0"', START), '/shims/claude.ps1': '' }, {}], ['/shims/a.cmd', { '/shims/a.cmd': '\r\n  \r\n' }, {}]] as Input[] },
  'npm-shim-names': {
    call: (name: string) => [shims.isWindowsBatchShim(name), shims.isNpmShimCandidate(name)],
    inputs: ['gemini.CMD', 'gemini.cmd', 'tool.bat', 'gemini.ps1', 'claude.EXE', 'gemini', 'gemini.js', 'gemini.cmd.bak', 'a.cmd\n'].map((name) => [name]),
  },
  'npm-shim-parse': {
    call: (content: string) => [shims.parseNpmShimTarget(content), shims.batchShimShapeOf(content)],
    inputs: [...shimTexts, '@rem shim\r\n@"C:\\tool.exe" %*\r\n', '"$basedir/a.js" "%~dp0b.js"', '"$basedir/node" "%~dp0b.js"', '"%~dp0node$exe"'].map((content) => [content]),
  },
};
