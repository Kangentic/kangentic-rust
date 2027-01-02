// The list of processes and the watcher that compares it with what the engine tracks.
import {
  _buildReadLoopScript, _parsePosixPs, _parseWindowsCsv, filterTopmostShellLikeDescendants, hasNoNonConsoleDescendants,
  isConsoleHost, isShellLike, walkDescendants, type ProcessInfo,
} from '../../../../../../src/main/activity-engine/background-shell/process-tree';
import { BgShellWatcher, type OutputFileSample } from '../../../../../../src/main/activity-engine/background-shell/watcher';
import { rolled, type Dice, type Step } from './helpers';
import { settle, VirtualTime } from './virtual-time';

const HEADER = '"ProcessId","ParentProcessId","Name"';
const NAMES = [
  'bash', 'sh', 'zsh', 'fish', 'cmd', 'pwsh', 'powershell', 'cmd.exe', 'BASH', 'Cmd.Exe', 'bash.exe.exe', 'conhost', 'conhost.exe',
  'OpenConsole.exe', 'openconsole2', 'myconhost', 'node', 'node.exe', 'npm.cmd', 'python3', 'claude', 'mcp-server', 'dash', '', '.exe', ' bash',
];

const tree = (dice: Dice): ProcessInfo[] => Array.from({ length: dice.below(14) }, () => ({
  pid: dice.below(12), ppid: dice.below(12), comm: dice.pick(['bash', 'cmd', 'node', 'claude', 'conhost', 'pwsh']),
}));

interface World {
  /** `null` is a terminal on a host, which 0.74.0 does not know. */
  roots: Record<string, number | null>;
  alive: number[];
  processes: ProcessInfo[];
  fails: boolean;
  shells: Record<string, { named: string[]; unnamed: number }>;
  tools: Record<string, number>;
  candidates: string[];
  files: Record<string, OutputFileSample>;
  terminated: string[];
  ledger: string[];
  /** Sessions whose agent reports the end of each shell. */
  reportsEnds: string[];
  /** A list of processes waits for the step `release`. */
  held: boolean;
}

/** One session's facts, changed the way they change in the app: a shell starts, its process shows a little
 *  later, it ends, and its end is reported or lost. */
class Story {
  private nextPid = 100;
  private nextShell = 1;
  readonly world: World = {
    roots: {}, alive: [], processes: [], fails: false, shells: {}, tools: {}, candidates: [], files: {}, terminated: [], ledger: [], reportsEnds: [], held: false,
  };
  readonly steps: Step[] = [];

  constructor(private readonly dice: Dice) {}

  /** Writes down the facts that changed. */
  private set(...names: Array<keyof World>): void {
    for (const name of names) this.steps.push(['set', name, structuredClone(this.world[name])]);
  }

  private start(ppid: number, comm: string): number {
    const pid = (this.nextPid += 1);
    this.world.processes.push({ pid, ppid, comm });
    return pid;
  }

  private end(pid: number): void {
    const ended = new Set([pid]);
    for (const info of this.world.processes) if (ended.has(info.ppid)) ended.add(info.pid);
    this.world.processes = this.world.processes.filter((info) => !ended.has(info.pid));
  }

  private below(sessionId: string): ProcessInfo[] {
    const inside = new Set([this.world.roots[sessionId]]);
    return this.world.processes.filter((info) => inside.has(info.ppid) && inside.add(info.pid) !== undefined);
  }

  open(sessionId: string): void {
    const { dice, world } = this;
    const root = this.start(1, 'pwsh');
    world.roots[sessionId] = root;
    world.alive.push(root);
    world.shells[sessionId] ??= { named: [], unnamed: 0 };
    world.tools[sessionId] = 0;
    const agent = this.start(root, dice.pick(['claude', 'node']));
    for (let helper = dice.pick([0, 0, 1, 2]); helper > 0; helper -= 1) this.start(agent, 'cmd');
    this.set('roots', 'alive', 'shells', 'tools', 'processes');
    this.steps.push(['registerSession', sessionId]);
  }

  hold(): void {
    this.world.held = true;
    this.set('held');
  }

  release(): void {
    this.world.held = false;
    this.set('held');
    this.steps.push(['release']);
  }

  private startShell(sessionId: string): void {
    const { dice, world } = this;
    const agent = this.below(sessionId).find((info) => info.comm !== 'cmd')?.pid ?? world.roots[sessionId];
    const moved = dice.chance(0.3);
    const hasProcess = dice.chance(0.85);
    const isLate = dice.chance(0.3);
    let pid = 0;
    if (moved) {
      world.tools[sessionId] = 1;
      pid = this.start(agent, 'bash');
      // A busy computer reads the hook of the call long after its shell started.
      if (isLate) {
        this.set('processes');
        this.steps.push(['advance', dice.pick([2000, 4000, 40_000])]);
      }
      this.set('tools', 'processes');
      if (dice.chance(0.8)) this.steps.push(['noteCommandAnnounced', sessionId]);
      this.steps.push(['advance', dice.pick([1000, 2000, 4000, 40_000])]);
      world.tools[sessionId] = 0;
    } else if (hasProcess) {
      pid = this.start(agent, dice.pick(['bash', 'cmd']));
      if (dice.chance(0.4)) this.start(this.start(pid, 'node'), 'cmd');
      if (isLate) {
        this.set('processes');
        this.steps.push(['advance', dice.pick([1000, 2000, 4000, 12_000, 40_000])]);
      }
      if (dice.chance(0.7)) this.steps.push(['noteCommandAnnounced', sessionId]);
    }
    if (dice.chance(0.25)) {
      world.shells[sessionId].unnamed += 1;
      this.set('shells', 'tools', 'processes');
      return;
    }
    const shellId = pid > 0 && dice.chance(0.2) ? String(pid) : `shell-${this.nextShell++}`;
    world.shells[sessionId].named.push(shellId);
    if (dice.chance(0.6)) world.files[shellId] = { sizeBytes: 10, mtimeMs: 1 };
    // Now and then the engine hears of the shell before its process shows.
    if (dice.chance(0.3)) this.set('shells', 'tools', 'files');
    else this.set('shells', 'tools', 'processes', 'files');
    this.steps.push(['noteBackgroundShellStarted', sessionId, shellId, moved]);
  }

  private endShell(sessionId: string): void {
    const { dice, world } = this;
    const shells = this.below(sessionId).filter((info) => info.comm === 'bash' || info.comm === 'cmd');
    if (shells.length > 0) this.end(dice.pick(shells).pid);
    const state = world.shells[sessionId];
    if (dice.chance(0.4)) {
      if (state.named.length > 0 && dice.chance(0.7)) state.named.splice(dice.below(state.named.length), 1);
      else state.unnamed = Math.max(0, state.unnamed - 1);
    }
    this.set('processes', 'shells');
  }

  next(sessionId: string): void {
    const { dice, world } = this;
    const roll = dice.below(100);
    if (roll < 40) this.steps.push(['advance', dice.pick([500, 2000, 2000, 2000, 4000, 6000, 12000, 30000, 70000])]);
    else if (roll < 55) this.startShell(sessionId);
    else if (roll < 67) this.endShell(sessionId);
    else if (roll < 75) {
      for (const sample of Object.values(world.files)) {
        if (dice.chance(0.5)) sample.sizeBytes += 5;
        if (dice.chance(0.2)) sample.mtimeMs += 5;
      }
      if (dice.chance(0.2)) delete world.files[dice.pick(Object.keys(world.files))];
      this.set('files');
    } else if (roll < 79) {
      world.tools[sessionId] = dice.pick([0, 0, 1]);
      this.set('tools');
    } else if (roll < 82) {
      const agent = this.below(sessionId)[0]?.pid ?? world.roots[sessionId];
      this.start(agent, dice.pick(['cmd', 'cmd', 'conhost', 'node']));
      this.set('processes');
    } else if (roll < 85) {
      world.terminated = [...world.shells[sessionId].named, ...world.ledger].filter(() => dice.chance(0.4));
      this.set('terminated');
    } else if (roll < 87) {
      world.ledger = dice.pick([[], ['kept-1'], ['kept-1', 'kept-2']]);
      this.set('ledger');
    } else if (roll < 89) {
      world.fails = dice.chance(0.4);
      this.set('fails');
    } else if (roll < 92) {
      world.candidates = dice.pick([[], ['one'], ['one', 'two']]);
      this.set('candidates');
    } else if (roll < 94) {
      for (const info of this.below(sessionId)) this.end(info.pid);
      if (dice.chance(0.5)) this.start(world.roots[sessionId], 'conhost');
      if (dice.chance(0.5)) world.shells[sessionId] = { named: [], unnamed: 0 };
      this.set('processes', 'shells');
    } else if (roll < 95) this.steps.push(['requestAgentAbsenceCheck', sessionId]);
    else if (roll < 96) this.steps.push(['cancelAgentAbsenceCheck', sessionId]);
    else if (roll < 97) {
      const { named } = world.shells[sessionId];
      const pid = this.below(sessionId).at(-1)?.pid ?? 0;
      if (named.length > 0) this.steps.push(['registerShellPid', sessionId, dice.pick(named), pid]);
    } else if (roll < 98) {
      this.end(world.roots[sessionId]);
      world.alive = world.alive.filter((pid) => pid !== world.roots[sessionId]);
      this.set('processes', 'alive');
      if (dice.chance(0.5)) this.steps.push(['advance', 6000]);
      this.open(sessionId);
    } else if (roll < 99) {
      this.steps.push(['unregisterSession', sessionId]);
      if (dice.chance(0.8)) this.steps.push(['registerSession', sessionId]);
    } else if (dice.chance(0.2)) this.steps.push(['dispose']);
    else this.steps.push(['registerSession', dice.pick(['one', 'missing'])]);
  }
}

const story = (dice: Dice): Step[] => {
  const told = new Story(dice);
  const sessionIds = dice.chance(0.5) ? ['one'] : ['one', 'two'];
  told.steps.push(['set', 'reportsEnds', dice.pick([[], ['one'], ['one', 'two']])]);
  for (const sessionId of sessionIds) told.open(sessionId);
  for (let step = 0; step < 70; step += 1) told.next(dice.pick(sessionIds));
  return told.steps;
};

/** A quiet shell whose end was lost, among others that write on. A quiet file ends none of them. */
const quietStory = (dice: Dice): Step[] => {
  const told = new Story(dice);
  told.open('one');
  told.steps.push(['advance', 2000]);
  const { world } = told;
  const named = Array.from({ length: 1 + dice.below(3) }, (_, index) => `quiet-${index}`);
  world.shells.one = { named, unnamed: 0 };
  told.steps.push(['set', 'shells', structuredClone(world.shells)]);
  for (const shellId of named) {
    world.files[shellId] = { sizeBytes: 1, mtimeMs: 1 };
    told.steps.push(['set', 'files', structuredClone(world.files)], ['noteBackgroundShellStarted', 'one', shellId, false]);
    told.steps.push(['advance', dice.pick([2000, 8000, 20000])]);
  }
  const writes = dice.chance(0.3) ? named[0] : null;
  for (let step = 0; step < 30; step += 1) {
    if (writes !== null) world.files[writes].sizeBytes += 1;
    told.steps.push(['set', 'files', structuredClone(world.files)], ['advance', dice.pick([2000, 4000, 6000])]);
  }
  return told.steps;
};

/** Sessions come and go, and shells start and end, while a list of processes is on its way. */
const heldStory = (dice: Dice): Step[] => {
  const told = new Story(dice);
  const sessionIds = ['one', 'two'];
  for (const sessionId of sessionIds) told.open(sessionId);
  for (let step = 0; step < 60; step += 1) {
    const sessionId = dice.pick(sessionIds);
    const roll = dice.below(100);
    if (roll < 15) told.hold();
    else if (roll < 35) told.release();
    else if (roll < 42) for (const each of sessionIds) told.steps.push(['unregisterSession', each]);
    else if (roll < 52) told.steps.push(['registerSession', sessionId]);
    else if (roll < 65) told.steps.push(['advance', 2000]);
    else told.next(sessionId);
  }
  told.release();
  told.steps.push(['advance', 10_000]);
  return told.steps;
};

export const row = (pid: number, ppid: number, comm: string): ProcessInfo => ({ pid, ppid, comm });
export const TERMINAL = [row(10, 1, 'pwsh'), row(11, 10, 'claude')];

/** One session with these processes, watched for one cycle. */
export const watched = (processes: ProcessInfo[] = TERMINAL): Step[] => [
  ['set', 'roots', { one: 10 }], ['set', 'alive', [10]], ['set', 'processes', processes], ['registerSession', 'one'], ['advance', 2000],
];

export const cycles = (count: number): Step[] => Array.from({ length: count }, () => ['advance', 6000]);

/** Two quiet shells with no known process, of which one ends and later the other, and neither is given up. With
 *  `tracked`, a third quiet shell has a known process. */
const fewMissing = (tracked: boolean, wrote: 'first' | 'second'): Step[] => {
  const kept = tracked ? ['kept'] : [];
  const processes = [...TERMINAL, ...(tracked ? [row(12, 11, 'bash')] : [])];
  const files = Object.fromEntries([...kept, 'first', 'second'].map((shellId) => [shellId, { sizeBytes: 5, mtimeMs: 5 }]));
  const both = [row(13, 11, 'bash'), row(14, 11, 'bash')];
  return [
    ...watched(),
    ['set', 'files', files],
    ['set', 'processes', processes], ['set', 'shells', { one: { named: kept, unnamed: 0 } }],
    ...kept.map((shellId): Step => ['noteBackgroundShellStarted', 'one', shellId, false]),
    ['advance', 2000],
    ['set', 'processes', [...processes, ...both]], ['set', 'shells', { one: { named: [...kept, 'first', 'second'], unnamed: 0 } }],
    ['noteBackgroundShellStarted', 'one', 'first', false], ['noteBackgroundShellStarted', 'one', 'second', false],
    ...cycles(5),
    ['set', 'files', { ...files, [wrote]: { sizeBytes: 6, mtimeMs: 5 } }],
    ...cycles(35),
    ['set', 'processes', [...processes, both[1]]],
    ...cycles(6),
    ['set', 'processes', processes],
    ...cycles(6),
  ];
};

/** A shell's process ends while its id is a number: only an id that starts with 1 to 9 names a process. */
const namedByNumber = (shellId: string): Step[] => [
  ...watched(),
  ['set', 'processes', [...TERMINAL, row(101, 11, 'bash'), row(102, 11, 'bash')]], ['set', 'shells', { one: { named: [shellId], unnamed: 1 } }],
  ['noteBackgroundShellStarted', 'one', shellId, false],
  ...cycles(2),
  ['set', 'processes', [...TERMINAL, row(102, 11, 'bash')]],
  ...cycles(3),
];

/** A file that gets shorter is quiet, and grows again from there. One that is gone for a look is a new file when it is back. The shell itself is not to be seen. */
const shrinkingFile: Step[] = [
  ...watched(),
  ['set', 'files', { quiet: { sizeBytes: 10, mtimeMs: 10 } }], ['set', 'shells', { one: { named: ['quiet'], unnamed: 0 } }],
  ['noteBackgroundShellStarted', 'one', 'quiet', false],
  ...cycles(1),
  ...[[5, 10], [8, 10], [8, 4], [8, 7], [8, 7]].flatMap(([sizeBytes, mtimeMs]): Step[] => [
    ['set', 'files', { quiet: { sizeBytes, mtimeMs } }], ...cycles(1),
  ]),
  ['set', 'files', {}], ...cycles(1), ['set', 'files', { quiet: { sizeBytes: 50, mtimeMs: 30 } }], ...cycles(1), ['set', 'files', { quiet: { sizeBytes: 80, mtimeMs: 40 } }], ...cycles(1),
];

/** The terminal runs and the list does not have it, so the list counts for nothing. */
const listWithoutTerminal: Step[] = [
  ...watched([...TERMINAL, row(12, 11, 'cmd')]),
  ['set', 'shells', { one: { named: [], unnamed: 1 } }], ['set', 'candidates', ['one']],
  ['set', 'processes', [row(11, 10, 'claude')]],
  ...cycles(4),
  ['set', 'processes', TERMINAL],
  ...cycles(4),
];

const noTerminal: Step[] = [['set', 'roots', { one: 0 }], ['registerSession', 'one'], ['noteBackgroundShellStarted', 'one', 'b1', false], ['advance', 70_000]];

/** The agent runs through a `cmd` shim, which stands above every shell it starts. The shell under it is still
 *  found, and its end is heard. */
const behindShim: Step[] = [
  ...watched([row(10, 1, 'pwsh'), row(11, 10, 'cmd'), row(12, 11, 'node')]),
  ['set', 'shells', { one: { named: ['shell-1'], unnamed: 0 } }],
  ['set', 'processes', [row(10, 1, 'pwsh'), row(11, 10, 'cmd'), row(12, 11, 'node'), row(13, 12, 'bash')]],
  ['noteBackgroundShellStarted', 'one', 'shell-1', false],
  ...cycles(2),
  ['set', 'processes', [row(10, 1, 'pwsh'), row(11, 10, 'cmd'), row(12, 11, 'node')]],
  ...cycles(3),
];

/** A shell that is already followed is named once more between two looks, and the next look comes when it was
 *  due. And the watcher is ended twice. */
const namedAgain: Step[] = [
  ...watched([...TERMINAL, row(12, 11, 'bash')]),
  ['set', 'shells', { one: { named: ['b1'], unnamed: 0 } }], ['registerShellPid', 'one', 'b1', 12],
  ...cycles(8), ['advance', 1000],
  ['noteBackgroundShellStarted', 'one', 'b1', false],
  ...cycles(4),
  ['dispose'], ['dispose'],
];

const named = (...shellIds: string[]): Step => ['set', 'shells', { one: { named: shellIds, unnamed: 0 } }];
const unnamed = (count: number): Step => ['set', 'shells', { one: { named: [], unnamed: count } }];
const tools = (count: number): Step => ['set', 'tools', { one: count }];
const processes = (...rows: ProcessInfo[]): Step => ['set', 'processes', [...TERMINAL, ...rows]];
const reports: Step = ['set', 'reportsEnds', ['one']];
const announced: Step = ['noteCommandAnnounced', 'one'];
const look: Step = ['advance', 2000];
const bash = (pid: number) => row(pid, 11, 'bash');

/** The hook of a command is read after two looks have seen its shell. The hook's own short shell is there then too. */
const lateHook = (...before: Step[]): Step[] => [
  ...watched(), ...before, processes(bash(20)), look, look, processes(bash(20), bash(21)), look, announced, named('shell-1'), ['noteBackgroundShellStarted', 'one', 'shell-1', false],
  look, look, processes(bash(20)), ...cycles(3), ['set', 'terminated', ['shell-1']], ...cycles(1), named(), processes(), ...cycles(3),
];

const LATE_STORIES: Step[][] = [
  // With an agent that reports the ends of its shells, and with one that does not.
  lateHook(reports), lateHook(),
  // One look is not enough to make a helper, for either of them. The next short shell is not the command's.
  ...[[reports], []].map((before): Step[] => [
    ...watched(), ...before, processes(bash(20)), look, named('shell-1'), ['noteBackgroundShellStarted', 'one', 'shell-1', false], processes(bash(20), bash(21)), look, processes(bash(20)), ...cycles(4), processes(), ...cycles(4),
  ]),
  // The guessed process was another shell's: its end is no end for the one agent, and the only sign of the other.
  ...[[reports], []].map((before): Step[] => [
    ...watched(), ...before, named('shell-1'), ['noteBackgroundShellStarted', 'one', 'shell-1', false], processes(bash(21)), look, processes(), ...cycles(3), ['set', 'files', { 'shell-1': { sizeBytes: 1, mtimeMs: 1 } }], look,
    ['set', 'files', { 'shell-1': { sizeBytes: 2, mtimeMs: 1 } }], look, ['set', 'terminated', ['shell-1']], ...cycles(2),
  ]),
  // A process that was named is no guess, also when one was guessed before.
  [
    ...watched(), reports, named('shell-1'), ['noteBackgroundShellStarted', 'one', 'shell-1', false], processes(bash(21), bash(22)), ['registerShellPid', 'one', 'shell-1', 22], look, processes(bash(21)), ...cycles(2),
    named('shell-2'), ['noteBackgroundShellStarted', 'one', 'shell-2', false], look, ['registerShellPid', 'one', 'shell-2', 21], look, processes(), ...cycles(2),
  ],
  // The notice comes while the guessed process lives on, and then it ends nothing more.
  [
    ...watched(), reports, named('shell-1'), ['noteBackgroundShellStarted', 'one', 'shell-1', false], processes(bash(21)), look, look, ['set', 'terminated', ['shell-1']], look, processes(), ...cycles(2),
  ],
  // The notice comes before a process was found.
  [
    ...watched(), reports, named('shell-1'), ['noteBackgroundShellStarted', 'one', 'shell-1', false], ['set', 'terminated', ['shell-1']], look, processes(bash(21)), ...cycles(3),
  ],
  // Only what was first seen within half a minute is taken back, at its edge too.
  ...[24_000, 28_000, 30_000, 32_000].map((later): Step[] => [
    ...watched(), reports, processes(bash(20)), look, look, ['advance', later - 2000], announced, processes(bash(20), bash(21)), named('shell-1'), ['noteBackgroundShellStarted', 'one', 'shell-1', false],
    look, look, processes(bash(20)), ...cycles(3),
  ]),
  // Nothing to take back: no list yet, no helper, one from before the first list, and a session nobody watches.
  [['noteCommandAnnounced', 'nobody'], ['set', 'roots', { one: 10 }], ['set', 'alive', [10]], processes(bash(20)), reports, ['registerSession', 'one'], announced, look, announced, look, processes(), look, announced, ...cycles(2)],
  // A real helper that is taken back is a helper again after the next quiet looks.
  [...watched(), reports, processes(bash(20)), look, look, announced, look, look, processes(), ...cycles(3)],
  // A shell without an id: a helper that was taken back does not show that it lives.
  ...[[reports], []].map((before): Step[] => [
    ...watched(), ...before, processes(bash(20)), look, look, announced, unnamed(1), ...cycles(4), processes(bash(20), bash(21)), ...cycles(2), processes(bash(20)), ...cycles(3), processes(), ...cycles(3),
  ]),
  // A call that is moved to the background minutes later, beside a helper that was taken back for it.
  ...[[reports], []].flatMap((before) => [8, 20].map((looks): Step[] => [
    ...watched(), ...before, processes(bash(20)), look, look, processes(bash(20), bash(22)), announced, tools(1), ...Array.from({ length: looks }, () => look), tools(0), named('shell-1'),
    ['noteBackgroundShellStarted', 'one', 'shell-1', true], look, look, processes(bash(20)), ...cycles(3),
  ])),
  // Two shells outlast the call, so nobody can say which one is its own.
  [...watched(), reports, tools(1), processes(bash(20), bash(21)), ...Array.from({ length: 20 }, () => look), tools(0), named('shell-1'), ['noteBackgroundShellStarted', 'one', 'shell-1', true], ...cycles(3)],
  // Another short shell at every look keeps the lasting one from being a helper only once.
  [
    ...watched(), reports, ...[21, 22, 23, 24].flatMap((pid): Step[] => [processes(bash(20), bash(pid)), look]), processes(bash(20)), look, named('shell-1'), processes(bash(20), bash(30)),
    ['noteBackgroundShellStarted', 'one', 'shell-1', false], look, processes(bash(20)), ...cycles(3),
  ],
  // The first look stands while tools run one after the other.
  [...watched(), reports, processes(bash(20)), look, tools(1), processes(bash(20), bash(21)), look, look, tools(0), processes(bash(20)), look, processes(), ...cycles(3)],
  // A helper starts again under another id beside a new shell.
  [...watched([...TERMINAL, bash(20), bash(21)]), processes(bash(20), bash(22), bash(23)), look, processes(bash(20), bash(22), bash(24)), look, look, processes(bash(20), bash(22)), ...cycles(3)],
  // A named shell whose process was never found is not counted twice.
  [
    ...watched(), named('shell-1'), ['noteBackgroundShellStarted', 'one', 'shell-1', false], ...cycles(4), processes(bash(20), bash(21)), look, processes(bash(20), bash(22)), look, processes(bash(20), bash(23)), look, processes(bash(20)), ...cycles(4),
    processes(), ...cycles(4),
  ],
];

const ODD_STORIES = [
  fewMissing(false, 'first'), fewMissing(false, 'second'), fewMissing(true, 'first'), fewMissing(true, 'second'),
  ...['101', '0101', '+101', '101 '].map(namedByNumber), shrinkingFile, listWithoutTerminal, noTerminal, behindShim, namedAgain, ...LATE_STORIES,
].map((told): [Step[]] => [told]);

/** They begin some time after 0, because a shell without a date counts as one from the moment 0. */
export const STORIES = [...rolled(70, story), ...rolled(12, quietStory), ...rolled(40, heldStory), ...ODD_STORIES]
  .map(([steps]): [Step[]] => [[['advance', 100_000], ...steps]]);

/** Runs a story. Each step gives the calls the watcher made back, with their times, and how often it listed the processes. */
export async function watch(steps: Step[]): Promise<unknown[]> {
  const time = new VirtualTime();
  const restore = time.install();
  let calls: unknown[] = [];
  let facts: Partial<World> = {};
  let release = (): void => {};
  const note = (name: string) => (...values: unknown[]) => { calls.push([name, ...values, time.now]); };
  const shellsOf = (sessionId: string) => facts.shells?.[sessionId] ?? { named: [], unnamed: 0 };
  // The engine drops a shell when it hears of its end, before the watcher counts again.
  const drops = (name: string) => (sessionId: string, shellId: string) => {
    note(name)(sessionId, shellId);
    const shells = shellsOf(sessionId);
    shells.named = shells.named.filter((named) => named !== shellId);
  };
  const watcher = new BgShellWatcher({
    probe: {
      isAlive: (pid) => (facts.alive ?? []).includes(pid) || (facts.processes ?? []).some((info) => info.pid === pid),
      listAllProcesses: async () => {
        note('list')();
        const all = facts.fails ? [] : structuredClone(facts.processes ?? []);
        if (facts.held) await new Promise<void>((resolve) => { release = resolve; });
        return all;
      },
      listDescendants: async () => [],
      dispose: note('disposeProbe'),
    },
    statOutputFile: (filePath) => facts.files?.[filePath] ?? null,
    callbacks: {
      getRootPid: (sessionId) => facts.roots?.[sessionId],
      getActiveShellCount: (sessionId) => shellsOf(sessionId).named.length + shellsOf(sessionId).unnamed,
      getNamedShellIds: (sessionId) => [...shellsOf(sessionId).named],
      getPendingToolCount: (sessionId) => facts.tools?.[sessionId] ?? 0,
      resolveShellOutputFile: (_sessionId, shellId) => (facts.files?.[shellId] ? shellId : null),
      reportTerminatedShellsFromTranscript: (sessionId, shellIds) => {
        note('transcript')(sessionId, shellIds);
        return shellIds.filter((shellId) => facts.terminated?.includes(shellId));
      },
      reportsShellEnds: (sessionId: string) => facts.reportsEnds?.includes(sessionId) ?? false,
      getLedgerOnlyShellIds: () => [...(facts.ledger ?? [])],
      isAgentAbsenceCandidate: (sessionId) => facts.candidates?.includes(sessionId) ?? false,
      endExpiredHolders: note('expire'),
      onNaturalExit: (sessionId, exitedCount) => {
        note('naturalExit')(sessionId, exitedCount);
        shellsOf(sessionId).unnamed -= exitedCount;
      },
      onShellPidExited: drops('pidExited'),
      onNamedShellTerminated: drops('terminated'),
      onLedgerShellTerminated: note('ledgerTerminated'),
      onRootProcessDied: note('rootDied'),
      onAgentProcessAbsent: note('agentAbsent'),
      onShellsObservedAlive: note('observedAlive'),
    },
  });
  try {
    const answers: unknown[] = [];
    for (const [method, ...values] of steps) {
      calls = [];
      if (method === 'advance') await time.advanceAsync(values[0] as number);
      else if (method === 'release') release();
      else if (method === 'set') facts = { ...facts, [values[0] as string]: structuredClone(values[1]) };
      else if (method === 'noteBackgroundShellStarted') {
        watcher.noteBackgroundShellStarted(values[0] as string, values[1] as string, { movedFromForeground: values[2] as boolean });
      } else (watcher as unknown as Record<string, (...values: unknown[]) => void>)[method](...values);
      await settle();
      answers.push(calls);
    }
    return answers;
  } finally {
    restore();
  }
}

export default {
  'read-loop-script': { call: _buildReadLoopScript, inputs: [['===KANGENTIC_PS_PROBE_END_x===']] },
  'program-kinds': {
    call: (comm: string) => [isShellLike(comm), isConsoleHost(comm)],
    inputs: NAMES.map((name): [string] => [name]),
  },
  'process-trees': {
    call: (all: ProcessInfo[], rootPid: number) => {
      const descendants = walkDescendants(all, rootPid);
      return { descendants, topmostShells: filterTopmostShellLikeDescendants(descendants), empty: hasNoNonConsoleDescendants(descendants) };
    },
    inputs: rolled(60, tree).map(([all], index): [ProcessInfo[], number] => [all, index % 12]),
  },
  'windows-process-rows': {
    call: _parseWindowsCsv,
    inputs: [
      '', HEADER, `${HEADER}\r\n"100","200","NODE.EXE"`, `${HEADER}\n"100","200","node.exe"\n"300","100","bash.exe"`,
      `\r\n  \r\n${HEADER}\r\n"100","200","node.exe"\r\n\r\n`, `${HEADER}\r\n"abc","def","node.exe"\r\n"100","","a.exe"\r\n"100","200","valid.exe"`,
      `${HEADER}\r\n"1234","5678","my app.exe"\r\n"2345","1234","weird ""quoted"", name.exe"`,
      `${HEADER}\r\n1,2,cmd\r\n" 3x"," +4","a\r"\r\n5,6\r\n7,8,,\r\n9,10,"open`, `${HEADER}\r\n0,0,System Idle Process\r\n4,0,"System","extra"`,
      `${HEADER}\r\n"12","1","\u00c4PP.EXE"\r\n"13","1","a.exe.exe"\r\n"14","1",".exe"`,
    ].map((csv): [string] => [csv]),
  },
  'posix-process-rows': {
    call: _parsePosixPs,
    inputs: [
      '', '\n\n\n', '  1234  5678 /usr/bin/node\n  2345  1234 bash\n  3456  2345 /opt/homebrew/bin/python3', '100 1 NODE', '100\t1\tnode\n200   1   bash',
      'not a process line\n100 1 node\nalso not a row', '   100   1   node   ', '100 1 /usr/local/bin/python3', '100 1 [kworker/0:1]\r\n101 1 my app name',
      '100 1\n100 1 \n100x 1 node\n100 1 /ends/with/', '100 1 C:\\bin\\SH.exe',
    ].map((output): [string] => [output]),
  },
};
