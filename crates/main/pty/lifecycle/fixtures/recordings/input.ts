import { VirtualScreen } from '../../../../../../src/main/pty/virtual-screen';
import { createWriteQueue, type PtyWriteTarget } from '../../../../../../src/main/pty/write-queue';
import { writeCarriesUserContent } from '../../../../../../src/main/pty/terminal-input-content';
import { writeToExitedConsole } from '../../../../../../src/main/pty/spawn/exited-console-input';
import { resolveShellLaunch, type ShellLaunchTarget } from '../../../../../../src/main/pty/spawn/shell-launch';
import { ShellResolver, resetShellResolverCacheForTests } from '../../../../../../src/main/pty/spawn/shell-resolver';
import { setOffMainExecutor } from '../../../../../../src/main/utility-process/off-main-exec';
import type { ExitSequenceStep } from '../../../../../../src/shared/types';
import { expand, foldAll } from './long-text';

const ESC = '\x1b';

const typedInputs = [
  '', `${ESC}[?1;2c`, `${ESC}[>0;276;0c`, `${ESC}[24;80R`, `${ESC}[0n`, `${ESC}[?2004;2$y`, `${ESC}[8;24;80t`, `${ESC}[I`, `${ESC}[O`,
  `${ESC}[<0;10;5M`, `${ESC}[<0;10;5m`, `${ESC}[<64;10;5M`, `${ESC}[M !!`, `${ESC}[M !!a`, `${ESC}[M \u{1F600}`, `${ESC}[M \u{1F600}a`,
  `${ESC}[M\u{1F600}\u{1F600}`, `${ESC}[M`, `${ESC}[Mab`, `${ESC}[1M`, `${ESC}[<0;1m${ESC}[<0;1M`, `${ESC}[m`,
  `${ESC}]11;rgb:0000/0000/0000${ESC}\\`, `${ESC}]10;rgb:ffff/ffff/ffff\x07`, `${ESC}P>|xterm.js(5.5.0)${ESC}\\`, `${ESC}_x${ESC}\\`, `${ESC}^x\x07`, `${ESC}X\u{1F600}\x07`,
  `${ESC}[?1;2c${ESC}[24;80R${ESC}[I`, 'a', '\r', '\x7f', '\x03', `${ESC}[A`, `${ESC}OA`, `${ESC}[3~`, `${ESC}[1;5C`,
  `${ESC}[200~hello${ESC}[201~`, ESC, `${ESC}${ESC}`, `${ESC}[`, `${ESC}[1;`, `${ESC}[Ix`, '/model\r', `${ESC}]`, `${ESC}P`, `${ESC}X`, `${ESC}]x${ESC}`,
  `${ESC}]11;rgb:0000/0000/0000\x07a`, `${ESC}[\u{65E5}c`, '\u{65E5}', `a${ESC}[I`,
];

type QueueStep = ['enqueue', string] | ['turn'] | ['gone'] | ['back'] | ['break'] | ['dispose'] | ['wait'];

async function writeQueueStory(chunkSize: number | null, steps: QueueStep[]) {
  const turns: Array<() => void> = [];
  const realSetImmediate = globalThis.setImmediate;
  const realError = console.error;
  globalThis.setImmediate = ((callback: () => void) => { turns.push(callback); }) as unknown as typeof setImmediate;
  console.error = () => undefined;
  try {
    let there = true;
    let broken = false;
    let writes: string[] = [];
    let ended = 0;
    let drained = 0;
    const target: PtyWriteTarget = {
      write(data) {
        if (broken) throw new Error('gone');
        writes.push(data);
      },
    };
    const queue = createWriteQueue(() => (there ? target : null), chunkSize ?? undefined, { onAutoDispose: () => { ended += 1; } });
    const log = [];
    for (const step of steps) {
      if (step[0] === 'enqueue') queue.enqueue(expand(step[1]));
      else if (step[0] === 'turn') turns.shift()?.();
      else if (step[0] === 'gone') there = false;
      else if (step[0] === 'back') there = true;
      else if (step[0] === 'break') broken = true;
      else if (step[0] === 'dispose') queue.dispose();
      else void queue.drained().then(() => { drained += 1; });
      await Promise.resolve();
      await Promise.resolve();
      log.push({ writes: foldAll(writes), drained, ended, more: turns.length > 0 });
      writes = [];
    }
    return log;
  } finally {
    globalThis.setImmediate = realSetImmediate;
    console.error = realError;
  }
}

const PASTE = `${ESC}[200~`;
const PASTE_END = `${ESC}[201~`;
const turns = (count: number): QueueStep[] => Array.from({ length: count }, () => ['turn']);

const queueStories: Array<[number | null, QueueStep[]]> = [
  [null, [['enqueue', '<x*4096>'], ['turn']]],
  [null, [['enqueue', '<x*10000>'], ['wait'], ...turns(3), ['wait']]],
  [null, [['enqueue', 'a<x*5000>b'], ['enqueue', 'c<x*5000>d'], ['enqueue', ''], ...turns(4)]],
  [null, [['enqueue', `${PASTE}<x*30000>${PASTE_END}`], ...turns(9)]],
  [null, [['enqueue', `${PASTE}<x*6000>${PASTE_END}`], ...turns(1)]],
  [null, [['enqueue', `${PASTE}<x*16372>${PASTE_END}after`], ...turns(2)]],
  [null, [['enqueue', `${PASTE}<x*16373>${PASTE_END}after`], ...turns(6)]],
  [null, [['enqueue', `${PASTE}<\u65E5*6000>${PASTE_END}`], ...turns(2)]],
  [null, [['enqueue', `<x*3000>${PASTE}<x*2000>${PASTE_END}`], ...turns(2)]],
  [null, [['enqueue', `<x*3000>${PASTE}<x*20000>${PASTE_END}`], ...turns(8)]],
  [null, [['enqueue', `<x*4095>${PASTE}<x*2000>${PASTE_END}`], ...turns(2)]],
  [null, [['enqueue', `<x*4096>${PASTE}<x*2000>${PASTE_END}`], ...turns(2)]],
  [null, [['enqueue', `${PASTE}<x*100>${PASTE_END}`]]],
  [null, [['enqueue', `${PASTE}<x*100>${PASTE_END}<x*5000>`], ...turns(2)]],
  [null, [['enqueue', `${PASTE}ab${PASTE_END}<x*4000>${PASTE}<x*5000>${PASTE_END}`], ...turns(4)]],
  [null, [['enqueue', `<x*100>${PASTE}<x*4500>`], ...turns(3)]],
  [null, [['enqueue', `${PASTE}<x*4500>`], ['enqueue', PASTE_END], ...turns(3)]],
  [null, [['enqueue', '<x*50000>'], ['gone'], ['wait'], ['turn'], ['enqueue', 'lost'], ['back'], ['enqueue', 'kept']]],
  [null, [['enqueue', '<x*50000>'], ['wait'], ['dispose'], ['turn'], ['enqueue', 'more'], ['wait'], ['turn']]],
  [null, [['dispose'], ['enqueue', 'x'], ['wait']]],
  [null, [['wait'], ['enqueue', ''], ['wait']]],
  [null, [['enqueue', '<x*20000>'], ['wait'], ['break'], ['turn'], ['turn'], ['enqueue', 'after'], ['wait'], ['dispose']]],
  [null, [['break'], ['enqueue', 'x']]],
  [null, [['gone'], ['enqueue', 'hello'], ['wait']]],
  [null, [['enqueue', '<x*4095>\u{1F600}<x*200>'], ...turns(2)]],
  [null, [['enqueue', '<\u00E9*5000>'], ...turns(2)]],
  [4, [['enqueue', 'AAA\u{1F600}BBB'], ...turns(4)]],
  [10, [['enqueue', '0123456789ABCDEFGHIJ'], ...turns(2)]],
  [10, [['enqueue', `0123456${PASTE}ab${PASTE_END}`], ...turns(3)]],
  [1, [['enqueue', 'ABC'], ...turns(3)]],
];

const draw = (columns: number, rows: number, writes: string[]) => {
  const screen = new VirtualScreen(columns, rows);
  for (const data of writes) screen.write(data);
  return screen.text();
};

const csi = (rest: string) => `${ESC}[${rest}`;
const page = 'one\r\ntwo\r\nthree\r\nfour';
const screenInputs: Array<[number, number, string[]]> = [
  [10, 3, []], [10, 3, ['']], [10, 3, ['hello']], [10, 3, ['hello\r\nworld']], [10, 3, ['a\nb\nc\nd\ne']], [5, 3, ['abcdefgh']], [5, 2, ['abcdefghijklmn']],
  [5, 2, ['abcde\r\nf']], [5, 2, ['abcde', csi('K')]], [5, 2, ['abcde\bX']], [5, 2, ['\b\bX']], [10, 2, ['a\tb\x07c\x00d\x7fe\x85f']],
  [10, 2, ['\u65E5\u672C\u8A9Ex']], [5, 2, ['\u65E5\u672C\u8A9E']], [10, 2, ['\u65E5\bX']], [10, 2, [`\u65E5${csi('1G')}a${csi('3G')}\u0301`]], [10, 2, [`\u65E5\u0301`]],
  [10, 2, ['e\u0301x', '\u0301']], [10, 2, ['\u0301a']], [10, 2, ['\u{1F600}!\u{1F468}\u200D\u{1F469}']], [10, 2, ['\u00A0a\u00A0\u3000\u2028']], [10, 2, ['a\uFEFF b\uFEFF']],
  [1, 2, ['ab\u65E5c']], [10, 4, [page, csi('H'), 'X']], [10, 4, [page, csi('2;3H'), 'X']], [10, 4, [page, csi('2;3f'), 'X']], [10, 4, [page, csi('99;99H'), 'X']],
  [10, 4, [page, csi('0;0H'), 'X']], [10, 4, [page, csi(';3H'), 'X']], [10, 4, [page, csi('2H'), 'X']], [10, 4, [page, csi('2;H'), 'X']], [10, 4, [page, csi('-1;-1H'), 'X']], [10, 4, [page, csi('+2; 3H'), 'X']],
  [10, 4, [page, csi('2:9;3xH'), 'X']], [10, 4, [page, csi('99999999999999999999999;2H'), 'X']],
  // Past the range of a number.
  ...['H', 'A', 'J', 'X'].map((last): [number, number, string[]] => [10, 4, [page, csi('2;3H'), csi(`${'9'.repeat(400)}${last}`), 'X']]),
  [10, 4, [page, csi('A'), 'X']], [10, 4, [page, csi('2A'), 'X']], [10, 4, [page, csi('0A'), 'X']], [10, 4, [page, csi('-3A'), 'X']], [10, 4, [page, csi('99A'), 'X']],
  [10, 4, [csi('B'), 'X', csi('9B'), 'Y']], [10, 4, [csi('C'), 'X', csi('2C'), 'Y', csi('99C'), 'Z']], [10, 4, ['abcdef', csi('D'), 'X', csi('3D'), 'Y', csi('99D'), 'Z']],
  [10, 4, ['abcdef', csi('G'), 'X', csi('4G'), 'Y', csi('0G'), 'Z']], [10, 4, [page, csi('d'), 'X', csi('3d'), 'Y', csi('99d'), 'Z']],
  [10, 4, [page, csi('2;3H'), csi('J')]], [10, 4, [page, csi('2;3H'), csi('0J')]], [10, 4, [page, csi('2;3H'), csi('1J')]], [10, 4, [page, csi('2;3H'), csi('2J'), 'X']], [10, 4, [page, csi('3J')]], [10, 4, [page, csi('4J')]], [10, 4, [page, csi('?2J')]],
  [10, 4, [page, csi('3;3H'), csi('K')]], [10, 4, [page, csi('3;3H'), csi('1K')]], [10, 4, [page, csi('3;3H'), csi('2K')]], [10, 4, [page, csi('3;3H'), csi('3K')]], [5, 2, ['abcde', csi('1K')]],
  [10, 4, [page, csi('3;2H'), csi('X')]], [10, 4, [page, csi('3;2H'), csi('2X')]], [10, 4, [page, csi('3;2H'), csi('99X')]], [10, 4, [page, csi('3;2H'), csi('0X')]],
  [10, 2, [csi('31m'), 'red', csi('0m'), csi('?25l'), csi('>1u'), csi('!p'), csi('=1c'), csi('<<2J')]], [10, 2, ['a', csi('12'), 'b']], [10, 2, ['a', `${ESC}[`, 'b']], [10, 2, ['a', ESC, 'b']],
  [10, 2, [`a${csi('1\nm')}b`]], [10, 2, [`a${csi('\u65E5')}b`]], [10, 2, [`a${ESC}]0;title\x07b`]], [10, 2, [`a${ESC}]0;title${ESC}\\b`]], [10, 2, [`a${ESC}]0;title`, 'b']], [10, 2, [`a${ESC}]0;t${ESC}xb\x07c`]],
  [10, 2, [`a${ESC}(Bb${ESC})0c${ESC}#8d`]], [10, 2, [`a${ESC}(`, 'b']], [10, 2, [`a${ESC}=b${ESC}>c${ESC}7d${ESC}Me`]], [10, 2, [`a${ESC}\u{1F600}b`]], [10, 2, [`a${ESC}(\u{1F600}b`]],
  [10, 2, [`a${ESC}P1;2x${ESC}\\b`]],
];

const consoleInput = (state: { writable?: boolean; destroyed?: boolean; failsAt?: number } | null, steps: ExitSequenceStep[]) => {
  const written: string[] = [];
  const pending: Array<[() => void, number]> = [];
  const realSetTimeout = globalThis.setTimeout;
  const inSocket = state === null ? undefined : {
    writable: state.writable ?? true,
    destroyed: state.destroyed ?? false,
    write(data: string) {
      if (written.length === state.failsAt) throw new Error('EPIPE');
      written.push(data);
      return true;
    },
  };
  globalThis.setTimeout = ((callback: () => void, delay: number) => { pending.push([callback, delay]); }) as unknown as typeof setTimeout;
  try {
    // The default schedule of writeExitSteps is read when it is called.
    const asked = writeToExitedConsole({ _agent: { inSocket } }, steps);
    const atOnce = [...written];
    const later: Array<string | number> = [];
    for (let next = pending.shift(); next; next = pending.shift()) {
      const before = written.length;
      next[0]();
      later.push(next[1], ...written.slice(before));
    }
    return { asked, atOnce, later };
  } finally {
    globalThis.setTimeout = realSetTimeout;
  }
};

const pause = (delayMs: number) => ({ delayMs });
const consoleInputs: Array<Parameters<typeof consoleInput>> = [
  [{}, ['\x03', '/exit\r']], [{}, []], [{}, ['\x03', pause(150), '\x03']], [{}, [pause(50), 'q', 'r', pause(20), pause(30), '\r']], [{}, ['a', pause(50)]],
  [null, ['/exit\r']], [{ destroyed: true }, ['/exit\r']], [{ writable: false }, ['/exit\r', pause(5), 'x']], [{ failsAt: 0 }, ['/exit\r']], [{ failsAt: 1 }, ['\x03', '/exit\r', pause(10), 'x']], [{ failsAt: 0 }, [pause(10)]],
];

const launchInputs: Array<[ShellLaunchTarget, string | null]> = ['/app/spawn-helper', null].flatMap((helper): Array<[ShellLaunchTarget, string | null]> => [
  [{ command: 'npm run dev' }, helper], [{ command: '' }, helper], [{ file: '/bin/zsh', args: ['-ilc', 'echo hi'] }, helper], [{ file: 'cmd.exe', args: [] }, helper],
]);
const launch = (target: ShellLaunchTarget, helper: string | null) => {
  let looked = false;
  const found = resolveShellLaunch(target, () => { looked = true; return helper; });
  return { found, looked };
};

async function shells(there: string[], wsl: string | null) {
  void there;
  const realPath = process.env.PATH;
  const realExtensions = process.env.PATHEXT;
  process.env.PATH = 'C:\\bin;C:\\more';
  process.env.PATHEXT = '.EXE;.CMD';
  const asked: unknown[] = [];
  setOffMainExecutor(async (request) => {
    const { options, caller, ...what } = request as unknown as { caller?: string; options: { timeout?: number; windowsHide?: boolean } };
    void caller;
    asked.push({ ...what, timeout: options.timeout, windowsHide: options.windowsHide });
    if (wsl === null) return { ok: false, error: { message: 'no wsl' } };
    return { ok: true, stdout: wsl, stderr: '' };
  });
  resetShellResolverCacheForTests();
  try {
    const resolver = new ShellResolver();
    const available = await resolver.getAvailableShells();
    await new ShellResolver().getAvailableShells();
    return { available, asked, fallback: await resolver.getDefaultShell() };
  } finally {
    setOffMainExecutor(null);
    process.env.PATH = realPath;
    process.env.PATHEXT = realExtensions;
  }
}

const wide = (text: string) => [...text].map((character) => `${character}\0`).join('');

export const recordings = {
  'user-content': { call: writeCarriesUserContent, inputs: typedInputs.map((data) => [data]) },
  'write-queue': { call: writeQueueStory, inputs: queueStories },
  'virtual-screen': { call: draw, inputs: screenInputs },
  'exited-console-input': { call: consoleInput, inputs: consoleInputs },
  'shell-launch-darwin': { call: launch, inputs: launchInputs, platform: 'darwin' },
  'shell-launch-linux': { call: launch, inputs: launchInputs, platform: 'linux' },
  'shell-launch-win32': { call: launch, inputs: launchInputs, platform: 'win32' },
  'shells-win32': {
    call: shells,
    inputs: [
      [['C:/bin/pwsh.exe', 'C:/more/powershell.EXE', 'C:/more/bash.exe', 'C:/bin/cmd.exe'], 'Ubuntu\n'],
      [['C:/more/powershell.exe', 'C:/bin/cmd.exe'], wide('Ubuntu\r\ndocker-desktop\r\nDocker-Data\r\n\r\nmy distro\r\n')],
      [['C:/more/bash.cmd'], null], [[], ''], [['C:/bin/zsh.exe'], '\uFFFD\uFFFDUbuntu'], [['C:/bin/cmd.exe'], null],
    ] as Array<[string[], string | null]>,
    files: (there: string[]) => Object.fromEntries(there.map((file) => [file, ''])),
    platform: 'win32',
  },
};
