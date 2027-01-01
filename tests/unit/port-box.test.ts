import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { describe, expect, it } from 'vitest';
import { BASE, INSTALL_BASES, NAME, PACKAGE_BASE, PLACES, REFUSED_BASES, WAITING, createArguments, isAlive, limits, openDocker, ownName, volumeOf } from '../../scripts/port-box/docker.mjs';
import { memoryOf, openMachine } from '../../scripts/port-box/machine.mjs';
import { builtPages, builtPrograms, containers, DRIVEN_BY, freeNeeded, imageOf, insideCommand, installContainers, isMeasurement, keptImage, MOVED_BY, pageNamesOf, readArguments, refuseContainer, shell, takeSources } from '../../scripts/port-box.mjs';
import {
  EVERY_TEST, failedTests, featuresOfStep, gitOf, groupNumbers, hasIgnored, ignoredSteps, lastOfEach, LEFT_OUT, listedTests, mutantArguments, mutantsStatus, noticedBy, notPlayed, passedTests, programArguments, specsStatus, takePrograms, testSteps, testsOfPart, whatBroke, whatFailed,
} from '../../scripts/port-box/inside.mjs';
import { openSshServer, serverSettings } from '../../scripts/port-box/sshd.mjs';
import { boxEnvironment, isInstallBox, isTestBox } from '../../scripts/port-spec/box.mjs';

// A job on GitHub says here where its container works. These tests ask what a person gets.
for (const name of Object.keys(process.env)) if (name.startsWith('PORT_BOX_')) delete process.env[name];

interface Answer { status: number | null; stdout?: string; stderr?: string }
interface Held { id: string; isRunning: boolean; madeBy: number; isAlone?: boolean; madeAt?: string }

const IMAGE = `${NAME}:abc`;
const THIS_SCRIPT = 100;
const SECOND = PLACES[1];
/** When the fake Docker makes a container. */
const NOW = '2026-12-28T10:00:05.5Z';

interface FakeDocker {
  held?: Held;
  second?: Held;
  /** A run that measures and waits. */
  waiting?: Held;
  /** Gets the second place at the moment this run makes its container. */
  rival?: Held;
  alive?: number[];
  /** Numbers about which the system says nothing. */
  unsaid?: number[];
  answers?: Record<string, Answer>;
  ends?: number | null;
  goesAfter?: number;
  isAlone?: boolean;
  hasRoom?: boolean;
}

/** A Docker with at most one container at each place, and a list of what it was asked. */
function fakeDocker({ held, second, waiting, rival, alive = [], unsaid = [], answers = {}, ends = 0, goesAfter, isAlone = false, hasRoom = true }: FakeDocker = {}) {
  const asked: string[][] = [];
  const lines: string[] = [];
  const stops: string[] = [];
  const living = new Set(alive);
  const unknown = new Set(unsaid);
  const places = new Map<string, Held>();
  if (held) places.set(NAME, held);
  if (second) places.set(SECOND, second);
  if (waiting) places.set(WAITING, waiting);
  let made = 0;
  /** With `goesAfter` another run is taking the held one away, which is done after that many pauses. */
  let pauses = 0;
  const run = (args: string[]) => {
    asked.push(args);
    const given = answers[args[0]];
    if (given) return { stdout: '', stderr: '', ...given };
    const answer = (status: number, stdout = '', stderr = '') => ({ status, stdout, stderr });
    if (args[0] === 'image') return answer(1);
    if (args[0] === 'container') {
      const found = places.get(args.at(-1)!);
      return found ? answer(0, `${found.id} ${found.isRunning} ${found.madeBy} ${found.isAlone ? 'true' : ''} ${found.madeAt ?? NOW}`) : answer(1);
    }
    if (args[0] === 'create') {
      const name = args[args.indexOf('--name') + 1];
      if (places.has(name)) return answer(1, '', 'The container name is already in use');
      made += 1;
      places.set(name, { id: `made-${made}`, isRunning: false, madeBy: THIS_SCRIPT, isAlone });
      if (rival && made === 1) places.set(SECOND, rival);
      return answer(0);
    }
    if (args[0] === 'rm' && args[2] === held?.id && goesAfter !== undefined) return answer(1, '', 'removal is already in progress');
    if (args[0] === 'rm') for (const [name, { id }] of places) if (id === args[2]) places.delete(name);
    return answer(0);
  };
  const docker = openDocker({
    run,
    follow: async (args: string[]) => { asked.push(args); return ends; },
    alive: (pid: number, _command?: unknown, whenUnsaid = true) => (unknown.has(pid) ? whenUnsaid : living.has(pid)),
    // The other run ends while this one waits.
    pause: () => {
      living.clear();
      unknown.clear();
      pauses += 1;
      if (pauses === goesAfter) places.delete(NAME);
    },
    waitForMemory: () => { asked.push(['memory']); },
    stopped: () => { stops.push('stopped'); },
    say: (line: string) => { lines.push(line); },
    script: THIS_SCRIPT,
    isAlone,
    hasRoom: () => hasRoom,
  });
  return { docker, asked, lines, stops, places, left: () => [...places.values()][0] };
}

const valueOf = (args: string[], option: string) => args[args.indexOf(option) + 1];

describe('the container of port-box', () => {
  it('has its limits, and nothing of this computer', () => {
    for (const kind of [{ isSetup: true }, {}, { isInstall: true }]) {
      const args = createArguments({ image: IMAGE, command: ['true'], ...kind });
      expect(valueOf(args, '--name')).toBe(NAME);
      expect(args).toContain('--init');
      expect(valueOf(args, '--memory')).toBe('8g');
      expect(valueOf(args, '--memory-swap')).toBe('8g');
      expect(valueOf(args, '--network')).toBe('none');
      expect(args.join(' ')).not.toMatch(/--privileged|docker\.sock|type=bind|--volume|(^| )-v |--pid |--publish|network host|--use-api-socket/);
    }
  });

  it('gets other limits from a computer that has less, and nothing else from it', () => {
    const args = (environment: Record<string, string>) => createArguments({ image: IMAGE, command: ['true'], environment });
    const small = args({ PORT_BOX_PROCESSORS: '4', PORT_BOX_MEMORY: '12g' });
    expect([valueOf(small, '--cpus'), valueOf(small, '--memory'), valueOf(small, '--memory-swap')]).toEqual(['4', '12g', '12g']);
    const plain = args({});
    expect(small.map((word, index) => (['--cpus', '--memory', '--memory-swap'].includes(small[index - 1]) ? plain[index] : word))).toEqual(plain);
    expect(limits({})).toEqual({ memory: '8g', processors: '6' });
    for (const wrong of ['0', '-1', '4 --privileged', '']) expect(() => limits({ PORT_BOX_PROCESSORS: wrong })).toThrow(/PORT_BOX_PROCESSORS/);
    for (const wrong of ['0g', '12', '12g --privileged']) expect(() => limits({ PORT_BOX_MEMORY: wrong })).toThrow(/PORT_BOX_MEMORY/);
  });

  it('waits for 12 GB of free memory, unless the computer says another number', () => {
    expect(freeNeeded({})).toBe(12);
    expect(freeNeeded({ PORT_BOX_FREE: '0' })).toBe(0);
    expect(() => freeNeeded({ PORT_BOX_FREE: 'none' })).toThrow(/PORT_BOX_FREE/);
  });

  it('takes pages that were built elsewhere, both or none', () => {
    expect(builtPages({})).toBeUndefined();
    const pages = { screens: path.resolve('made', 'screens'), viewer: path.resolve('made', 'viewer') };
    expect(builtPages({ PORT_BOX_PAGES: 'made' }, () => true)).toEqual(pages);
    expect(() => builtPages({ PORT_BOX_PAGES: 'made' }, (page: unknown) => page === pages.screens)).toThrow(/has no viewer/);
  });

  it('hands a package the names that belong to its page', () => {
    const names = pageNamesOf('screens', (file: string) => (file === path.join('screens', 'page-number.txt') ? '15637eef\n' : ''));
    expect(names.split(path.sep).slice(-3)).toEqual(['target', 'page-names', '15637eef.wasm']);
    const files = { setup: 'setup', bundle: 'bundle', head: 'head', found: 'found', screens: 'page', viewer: 'viewer page' };
    const taken = (pageNames?: string) => containers({ image: 'image', commit: 'a'.repeat(40), wishes: readArguments(['package']), files: { ...files, pageNames } }).play.takes;
    expect(taken(names)).toContainEqual([names, '/box/in/page-names.wasm']);
    expect(taken()).toHaveLength(taken(names).length - 1);
  });

  it('takes the page of another computer for a package when it is told to, and for nothing else', () => {
    expect(readArguments(['package'])).toEqual({ what: 'package', inside: [] });
    expect(readArguments(['package', '--built-screens'])).toEqual({ what: 'package', inside: [], hasBuiltScreens: true });
    expect(() => readArguments(['package', '--built'])).toThrow(/no option --built/);
    expect(() => readArguments(['specs', '--built-screens'])).toThrow(/no option --built-screens/);
  });

  it('hands in the archive of Chromium under its own name, by which the container finds it', () => {
    const files = { setup: 'setup', bundle: 'bundle', head: 'head', found: 'found', chromium: path.join('archives', 'cef_binary_1.tar.bz2') };
    for (const what of ['package', 'window']) {
      expect(containers({ image: 'image', commit: 'a'.repeat(40), wishes: readArguments([what]), files }).play.takes).toContainEqual([files.chromium, '/box/in/cef_binary_1.tar.bz2']);
    }
  });

  it('takes programs that were built elsewhere for the usual end to end files only, and with the pages that belong to them', () => {
    const there = { PORT_BOX_PROGRAMS: 'made', PORT_BOX_PAGES: 'pages' };
    const taken = (words: string[], environment: Record<string, string> = there, exists = () => true) => builtPrograms(readArguments(words), environment, exists);
    expect(taken(['specs', 'check-board', '--quick'])).toBe(path.resolve('made'));
    expect(taken(['proof', 'check-board'])).toBe(path.resolve('made'));
    expect(taken(['specs'], {})).toBeUndefined();
    for (const other of ['--original', '--devtools', '--screens', '--webkit', '--small']) expect(taken(['specs', other]), other).toBeUndefined();
    for (const other of ['ignored', 'window', 'tools', 'package']) expect(taken([other]), other).toBeUndefined();
    expect(() => taken(['specs'], { PORT_BOX_PROGRAMS: 'made' })).toThrow(/needs PORT_BOX_PAGES/);
    expect(() => taken(['specs'], there, () => false)).toThrow(/has no kangentic-app/);
  });

  it('runs the port without root, and with one volume of its own', () => {
    const args = createArguments({ image: IMAGE, command: ['true'] });
    expect(valueOf(args, '--user')).toBe('dev');
    expect(valueOf(args, '--cap-drop')).toBe('ALL');
    expect(valueOf(args, '--pull')).toBe('never');
    expect(args.filter((word) => word === '--mount')).toHaveLength(1);
    expect(valueOf(args, '--mount')).toBe(`type=volume,source=${NAME}-work,target=/box/work`);
    // Two runs that build at once never share a folder.
    expect(valueOf(createArguments({ image: IMAGE, command: ['true'], place: SECOND }), '--mount')).toBe(`type=volume,source=${SECOND}-work,target=/box/work`);
  });

  it('takes the folder of the computer itself on GitHub only, and only that one', () => {
    const args = (environment: Record<string, string>) => createArguments({ image: IMAGE, command: ['true'], environment });
    const there = { GITHUB_ACTIONS: 'true', PORT_BOX_WORK: '/box/work', RUSTC_WRAPPER: '/box/work/sccache', SECRET: 'x' };
    expect(valueOf(args(there), '--mount')).toBe('type=bind,source=/box/work,target=/box/work');
    expect(args(there).filter((word, index, all) => all[index - 1] === '--env')).toEqual(['RUSTC_WRAPPER=/box/work/sccache']);
    // A person's own settings stay outside.
    expect(args({ RUSTC_WRAPPER: 'sccache' })).not.toContain('--env');
    // A workflow names what else its build has to know, and nothing that it did not name goes in.
    const more = args({ ...there, PORT_BOX_HANDS_ON: 'WHO PLACE NOBODY', WHO: 'one', PLACE: 'two' });
    expect(more).toEqual(expect.arrayContaining(['WHO=one', 'PLACE=two', 'RUSTC_WRAPPER=/box/work/sccache']));
    expect(more.join(' ')).not.toMatch(/SECRET|NOBODY/);
    expect(() => args({ PORT_BOX_WORK: '/box/work' })).toThrow(/of GitHub/);
    expect(() => args({ ...there, PORT_BOX_WORK: '/home' })).toThrow(/\/box\/work/);
  });

  it('takes its image from a file, and makes it when the file has another one', async () => {
    const asked: string[] = [];
    const docker = (inFile: string | undefined, here: string[] = []) => ({
      hasImage: (name: string) => here.includes(name),
      load: () => { asked.push('load'); if (inFile) here.push(inFile); },
      save: () => { asked.push('save'); },
    });
    const kept = async (inFile: string | undefined): Promise<string[]> => {
      asked.length = 0;
      const own = docker(inFile);
      await keptImage(own, IMAGE, { file: 'image.tar', exists: () => inFile !== undefined, make: async () => { asked.push('make'); } });
      return [...asked];
    };
    expect(await kept(IMAGE)).toEqual(['load']);
    expect(await kept(`${NAME}:old`)).toEqual(['load', 'make', 'save']);
    expect(await kept(undefined)).toEqual(['make', 'save']);
  });

  it('tries a package as root with the rights that takes, and with no volume and no network', () => {
    const asked = installContainers({ system: 'fedora', image: IMAGE, files: { script: 'script', input: 'input' } });
    const args = createArguments(asked.play);
    expect(valueOf(args, '--user')).toBe('root');
    expect(valueOf(args, '--cap-drop')).toBe('ALL');
    expect(args).not.toContain('--mount');
    expect(args.join(' ')).not.toMatch(/--cap-add ALL|SYS_PTRACE|NET_ADMIN|unconfined/);
    // The image of a run that failed has the scripts of that run.
    expect(asked.play.takes).toEqual([['script', '/install.sh'], ['input/in', '/box']]);
    expect(asked.fetch.image).toMatch(/^fedora@sha256:[0-9a-f]{64}$/);
    // Both package managers are asked for by the kind of the package.
    expect(asked.fetch.command).toEqual(['bash', '/install.sh', 'fetch', 'rpm']);
    // An update asks for a password, which the check of a package never does.
    expect(asked).not.toHaveProperty('update');
    const { play: move, update } = installContainers({ system: 'fedora', image: IMAGE, files: { script: 'script', input: 'input' }, isMove: true });
    for (const [step, name] of [[move, 'move'], [update, 'update']] as const) {
      const words = createArguments(step);
      expect(words.slice(-3)).toEqual(['/install.sh', name, 'rpm']);
      expect(words.filter((word) => !args.includes(word))).toEqual(['AUDIT_WRITE', 'IPC_LOCK', name]);
      expect(words[words.indexOf('--network') + 1]).toBe('none');
    }
    for (const { base } of Object.values(INSTALL_BASES)) expect(base).toMatch(/^[a-z]+@sha256:[0-9a-f]{64}$/);
  });

  it('has a system that is too old refuse a package, and tells it what the launcher asks for', () => {
    const asked = refuseContainer({ kind: 'deb', files: { script: 'script', package: 'app.deb' }, launcher: '2.34' });
    const args = createArguments(asked);
    expect(args.slice(-5)).toEqual(['bash', '/refuse.sh', 'deb', '/package.deb', '2.34']);
    expect(args).not.toContain('--mount');
    expect(asked.takes).toEqual([['script', '/refuse.sh'], ['app.deb', '/package.deb']]);
    for (const { base } of Object.values(REFUSED_BASES)) expect(base).toMatch(/^[a-z]+@sha256:[0-9a-f]{64}$/);
    expect(readArguments(['refuse'])).toEqual({ what: 'refuse', inside: ['deb', 'rpm'] });
    expect(readArguments(['refuse', 'rpm']).inside).toEqual(['rpm']);
    expect(() => readArguments(['refuse', 'fedora'])).toThrow('port-box: use');
  });

  it('builds the packages on the oldest system they are installed on, in an image of their own', () => {
    const read = (name: string) => `made by ${name}\r\n`;
    const [packages, tests] = [imageOf('package', read), imageOf('test', read)];
    expect([packages.base, tests.base]).toEqual([PACKAGE_BASE, BASE]);
    expect([packages.setup, tests.setup]).toEqual(['made by setup-package.sh\n', 'made by setup.sh\n']);
    expect(packages.image).not.toBe(tests.image);
    for (const { image } of [packages, tests]) expect(ownName(image)).toBe(image);
    expect(INSTALL_BASES['ubuntu-22.04'].base).toBe(PACKAGE_BASE);
    const asked = containers({ ...packages, commit: 'a'.repeat(40), wishes: readArguments(['package']), files: {} });
    expect(asked.setup.image).toBe(PACKAGE_BASE);
    expect(asked.packages.command.at(-1)).toContain("'packages' 'package'");
  });

  it('has a network only when it is asked for', () => {
    expect(valueOf(createArguments({ image: IMAGE, command: [], hasNetwork: true }), '--network')).toBe('bridge');
  });

  it('starts from an image by its digest, so no tag of the user moves', () => {
    expect(BASE).toMatch(/^ubuntu@sha256:[0-9a-f]{64}$/);
  });

  it('touches no name but its own', () => {
    for (const name of [...PLACES, ...PLACES.map(volumeOf), IMAGE]) expect(ownName(name)).toBe(name);
    for (const name of ['postgres', 'kangentic', `other-${NAME}`, `${NAME}x`, `${NAME} other`, '']) {
      expect(() => ownName(name)).toThrow('is not mine');
    }
  });
});

describe('openDocker', () => {
  it('says in one line why Docker cannot be used', () => {
    const why = (answer: Answer) => fakeDocker({ answers: { version: answer } }).docker.whyNot();
    expect(why({ status: 0, stdout: 'linux' })).toBeUndefined();
    for (const answer of [{ status: null }, { status: 1 }, { status: 0, stdout: 'windows' }]) {
      expect(why(answer)).toMatch(/^port-box: Docker is [^\n]+$/);
    }
  });

  it('copies in, runs, copies out and removes its container', async () => {
    const { docker, asked, left } = fakeDocker({ ends: 1 });
    const status = await docker.inContainer({ image: IMAGE, command: ['true'], takes: [['here', '/there']], gives: [['/out', 'back']] });
    expect(status).toBe(1);
    expect(asked.map(([word]) => word).filter((word) => word !== 'container')).toEqual(['memory', 'create', 'cp', 'start', 'cp', 'rm']);
    expect(left()).toBeUndefined();
  });

  it('keeps an image only of a setup that worked', async () => {
    const commits = async (ends: number) => {
      const { docker, asked } = fakeDocker({ ends });
      await docker.inContainer({ image: BASE, command: [], isSetup: true, saveAs: IMAGE });
      return asked.filter(([word]) => word === 'commit').length;
    };
    expect(await commits(0)).toBe(1);
    expect(await commits(1)).toBe(0);
  });

  it('makes no image that another run made while this one waited', async () => {
    const { docker, asked, left } = fakeDocker({ answers: { image: { status: 0 } } });
    expect(await docker.inContainer({ image: BASE, command: [], isSetup: true, saveAs: IMAGE })).toBe(0);
    expect(asked.some(([word]) => word === 'start' || word === 'commit')).toBe(false);
    expect(left()).toBeUndefined();
  });

  it('waits for an old container that another run is taking away, but not for ever', async () => {
    const held = { id: 'old', isRunning: false, madeBy: 200 };
    const goes = fakeDocker({ held, goesAfter: 3 });
    expect(await goes.docker.inContainer({ image: IMAGE, command: ['true'] })).toBe(0);
    const stays = fakeDocker({ held, goesAfter: 1000 });
    await expect(stays.docker.inContainer({ image: IMAGE, command: ['true'] })).rejects.toThrow('cannot be removed');
  });

  it('looks at the memory after its turn came, right before it makes the container', async () => {
    const { docker, asked } = fakeDocker({ held: { id: 'other', isRunning: true, madeBy: 200 }, alive: [200], hasRoom: false });
    await docker.inContainer({ image: IMAGE, command: ['true'] });
    const words = asked.map(([word]) => word);
    expect(words.indexOf('memory')).toBe(words.indexOf('create') - 1);
    expect(words.indexOf('memory')).toBeGreaterThan(words.indexOf('rm'));
  });

  it('takes its container away when it is stopped, and hears a signal only while it has one', async () => {
    const before = process.listeners('SIGTERM');
    const { docker, asked, left, stops } = fakeDocker();
    const running = docker.inContainer({ image: IMAGE, command: ['true'] });
    const [stop] = process.listeners('SIGTERM').filter((listener) => !before.includes(listener));
    stop('SIGTERM');
    expect(left()).toBeUndefined();
    expect(stops).toEqual(['stopped']);
    await running;
    expect(process.listeners('SIGTERM')).toEqual(before);
    expect(asked.filter(([word]) => word === 'rm')).toHaveLength(1);
  });

  it('takes a number for a run of port-box only when it is one', () => {
    const itself = process.pid;
    expect(isAlive(itself, () => 'node scripts/port-box.mjs test')).toBe(true);
    expect(isAlive(itself, () => 'notepad.exe')).toBe(false);
    // The system did not say, so the container stays, unless the caller says otherwise.
    expect(isAlive(itself, () => '')).toBe(true);
    expect(isAlive(itself, () => '', false)).toBe(false);
  });

  const other = { id: 'other', isRunning: true, madeBy: 200, madeAt: '2026-12-28T09:00:00Z' };
  const third = { ...other, id: 'third', madeBy: 300 };
  const createsOf = (asked: string[][]) => asked.filter(([word]) => word === 'create');
  const placesOf = (asked: string[][]) => createsOf(asked).map((args) => valueOf(args, '--name')).filter((name) => name !== WAITING);

  it('goes to the second place beside another run, and all it does names that place', async () => {
    const { docker, asked, lines, places } = fakeDocker({ held: other, alive: [200] });
    await docker.inContainer({ image: IMAGE, command: ['true'], takes: [['here', '/there']], gives: [['/out', 'back']] });
    expect(lines).toEqual([]);
    expect(placesOf(asked)).toEqual([SECOND]);
    expect(asked.filter(([word]) => word === 'cp').map((args) => args.slice(2))).toEqual([['here', `${SECOND}:/there`], [`${SECOND}:/out`, 'back']]);
    expect(asked.find(([word]) => word === 'start')).toContain(SECOND);
    expect([...places]).toEqual([[NAME, other]]);
  });

  it('keeps its place, because what it fetched is in the volume of that place', async () => {
    const { docker, asked, places } = fakeDocker({ held: other, alive: [200] });
    await docker.inContainer({ image: IMAGE, command: ['true'] });
    places.delete(NAME);
    await docker.inContainer({ image: IMAGE, command: ['true'] });
    expect(placesOf(asked)).toEqual([SECOND, SECOND]);
  });

  it('waits when both places are taken or no second run fits, and never removes the container of a run that lives', async () => {
    for (const taken of [{ second: third }, { hasRoom: false }]) {
      const { docker, asked, lines } = fakeDocker({ held: other, alive: [200, 300], ...taken });
      await docker.inContainer({ image: IMAGE, command: ['true'] });
      expect(lines).toHaveLength(1);
      expect(lines[0]).toContain('process 200');
      // Looked at both places while the others lived. The first is free only after that.
      expect(asked.slice(0, 4).map(([word]) => word)).toEqual(['container', 'container', 'container', 'rm']);
      expect(placesOf(asked)).toEqual([NAME]);
    }
  });

  it('lets nothing run beside a run that measures', async () => {
    for (const { held, isAlone } of [{ held: other, isAlone: true }, { held: { ...other, isAlone: true }, isAlone: false }]) {
      const { docker, asked, lines } = fakeDocker({ held, alive: [200], isAlone });
      await docker.inContainer({ image: IMAGE, command: ['true'] });
      expect(lines).toHaveLength(1);
      expect(placesOf(asked)).toEqual([NAME]);
      expect(createsOf(asked).at(-1)!.includes(`${NAME}.alone=true`)).toBe(isAlone);
    }
  });

  it('announces a run that measures and waits, and starts nothing before it', async () => {
    const waits = fakeDocker({ held: other, alive: [200], isAlone: true });
    await waits.docker.inContainer({ image: IMAGE, command: ['true'] });
    const [announcement] = createsOf(waits.asked);
    expect(valueOf(announcement, '--name')).toBe(WAITING);
    // It has no volume, and it goes only once the run has its place.
    expect(announcement.join(' ')).not.toMatch(/--mount|--volume/);
    const removals = waits.asked.flatMap((args, index) => (args[0] === 'rm' && args[2] === 'made-1' ? [index] : []));
    expect(removals).toHaveLength(1);
    expect(removals[0]).toBeGreaterThan(waits.asked.indexOf(createsOf(waits.asked)[1]));
    expect(waits.places.size).toBe(0);

    const waiting = { ...third, isRunning: false };
    for (const isAlone of [false, true]) {
      // Both places are free. The fake's other run ends at the first pause, so this one goes after that.
      const comesLater = fakeDocker({ waiting, alive: [300], isAlone });
      await comesLater.docker.inContainer({ image: IMAGE, command: ['true'] });
      expect(comesLater.lines).toEqual(['== waiting: a run that measures goes first (process 300)']);
      expect(comesLater.places.size).toBe(0);
      const isGone = fakeDocker({ waiting, isAlone });
      await isGone.docker.inContainer({ image: IMAGE, command: ['true'] });
      expect(isGone.lines).toEqual([]);
      expect(placesOf(isGone.asked)).toEqual([NAME]);
    }
  });

  it('drops an announcement whose maker the system says nothing about, and keeps a container at a place', async () => {
    const announced = fakeDocker({ waiting: { ...third, isRunning: false }, unsaid: [300] });
    await announced.docker.inContainer({ image: IMAGE, command: ['true'] });
    expect(announced.lines).toEqual([]);
    expect(announced.places.size).toBe(0);
    const taken = fakeDocker({ held: other, unsaid: [200] });
    await taken.docker.inContainer({ image: IMAGE, command: ['true'] });
    expect(placesOf(taken.asked)).toEqual([SECOND]);
    expect([...taken.places]).toEqual([[NAME, other]]);
  });

  it('steps back when a run that measures came first in the same moment', async () => {
    const made = async (madeAt: string, isAlone: boolean) => {
      const { docker, asked } = fakeDocker({ rival: { ...third, isAlone: true, madeAt }, alive: [300], isAlone });
      await docker.inContainer({ image: IMAGE, command: ['true'] });
      return placesOf(asked).length;
    };
    for (const isAlone of [true, false]) {
      expect(await made('2026-12-28T10:00:05.4Z', isAlone)).toBe(2);
      expect(await made('2026-12-28T10:00:05.6Z', isAlone)).toBe(1);
    }
  });

  it('leaves a container alone that has its name and not its label', async () => {
    const { docker, asked } = fakeDocker({ held: { id: 'strange', isRunning: true, madeBy: Number.NaN } });
    await expect(docker.inContainer({ image: IMAGE, command: ['true'] })).rejects.toThrow('did not make');
    expect(asked.some(([word]) => word === 'rm')).toBe(false);
  });

  it('stops at a refusal and says what Docker said', async () => {
    const { docker } = fakeDocker({ answers: { create: { status: 1, stderr: 'access denied' } } });
    await expect(docker.inContainer({ image: IMAGE, command: ['true'] })).rejects.toThrow('access denied');
  });
});

describe('the memory of the machine Docker runs in', () => {
  const meminfo = (free: number, cached: number) => [
    'MemTotal:       16777216 kB', `MemFree:        ${free} kB`, 'Buffers:               0 kB', `Cached:          ${cached} kB`, 'SReclaimable:          0 kB',
  ].join('\n');
  const gigabytes = (count: number) => count * 1024 ** 2;

  function fakeMachine(names: string[] | null, { platform = 'win32', systems = ['docker-desktop'] }: { platform?: string; systems?: string[] | null } = {}) {
    const asked: string[] = [];
    let hasCache = true;
    const machine = openMachine({
      platform,
      systems: () => systems ?? undefined,
      docker: () => ({ status: names ? 0 : 1, stdout: (names ?? []).join('\n'), stderr: '' }),
      inside: (args: string[]) => {
        asked.push(args.join(' '));
        if (args[0] === 'sh') hasCache = false;
        return { status: 0, stdout: hasCache ? meminfo(gigabytes(4), gigabytes(10)) : meminfo(gigabytes(14), 0) };
      },
    });
    return { machine, asked };
  }

  it('is given back when only the container of port-box runs, or none', () => {
    for (const names of [[], [NAME], PLACES]) {
      const { machine, asked } = fakeMachine(names);
      expect(machine.giveBack()).toBe(true);
      expect(asked).toEqual([expect.stringMatching(/drop_caches.*compact_memory/)]);
    }
  });

  it('is left alone while a container of the user runs', () => {
    const { machine, asked } = fakeMachine([NAME, 'postgres']);
    expect(machine.giveBack()).toBe(false);
    expect(asked).toEqual([]);
    expect(machine.end()).toContain('It keeps 12.0 GB');
  });

  it('is left alone while another Linux system runs, or when WSL does not say', () => {
    for (const systems of [['docker-desktop', 'Ubuntu'], null]) {
      const { machine, asked } = fakeMachine([NAME], { systems });
      expect(machine.giveBack()).toBe(false);
      expect(asked).toEqual([]);
    }
  });

  it('starts no machine that is off, and asks for none on another system', () => {
    for (const { machine, asked } of [fakeMachine(null), fakeMachine([], { platform: 'linux' })]) {
      expect(machine.end()).toBeUndefined();
      expect(asked).toEqual([]);
    }
  });

  it('is told at its peak and after', () => {
    expect(fakeMachine([]).machine.end()).toBe("Docker's whole machine used 12.0 GB at its peak, 10.0 of them file cache. It has 2.0 GB now, after it let go of the cache");
    expect(memoryOf('nothing')).toBeUndefined();
  });
});

describe('port-box.mjs', () => {
  it('knows its commands, and a word of its own for the ignored tests', () => {
    expect(readArguments(['test'])).toEqual({ what: 'test', inside: [] });
    expect(readArguments(['test', 'pty-host'])).toEqual({ what: 'test', inside: ['pty-host'] });
    expect(readArguments(['specs'])).toEqual({ what: 'specs', inside: [], isOriginal: false, hasScreens: false, isSmall: false });
    expect(readArguments(['specs', '--original', 'check-board'])).toEqual({ what: 'specs', inside: ['check-board', '--original'], isOriginal: true, hasScreens: false, isSmall: false });
    expect(readArguments(['specs', '--screens', '--webkit'])).toEqual({ what: 'specs', inside: ['--screens', '--webkit'], isOriginal: false, hasScreens: true, isSmall: false });
    // port-spec.mjs has no such switch. The page is built before it.
    expect(readArguments(['specs', 'check-board', '--small'])).toEqual({ what: 'specs', inside: ['check-board'], isOriginal: false, hasScreens: false, isSmall: true });
    expect(readArguments(['specs', '--without-name', '--quick']).inside).toEqual(['--without-name', '--quick']);
    expect(readArguments(['specs', 'session-exit', 'shell-pane']).inside).toEqual(['session-exit', 'shell-pane']);
    expect(readArguments(['tools', 'phone'])).toEqual({ what: 'tools', inside: ['phone'] });
    expect(readArguments(['shell'])).toEqual({ what: 'shell', inside: [] });
    expect(readArguments(['package'])).toEqual({ what: 'package', inside: [] });
    expect(readArguments(['install'])).toEqual({ what: 'install', inside: ['ubuntu-22.04', 'debian-12', 'ubuntu-24.04', 'almalinux-9', 'fedora'] });
    expect(readArguments(['install', 'deb']).inside).toEqual(['ubuntu-22.04', 'debian-12', 'ubuntu-24.04']);
    expect(readArguments(['install', 'rpm']).inside).toEqual(['almalinux-9', 'fedora']);
    expect(readArguments(['install', 'debian-12']).inside).toEqual(['debian-12']);
    expect(readArguments(['moves', 'rpm'])).toEqual({ what: 'moves', inside: ['fedora'] });
    expect(() => readArguments(['moves', 'almalinux-9'])).toThrow('port-box: use');
    expect(readArguments(['image', 'dist/image.tar'])).toEqual({ what: 'image', inside: [], file: 'dist/image.tar' });
    expect(readArguments(['ignored'])).toEqual({ what: 'ignored', inside: [] });
    expect(readArguments(['bench'])).toEqual({ what: 'bench', inside: [], profiles: false });
    expect(readArguments(['bench', '8,20'])).toEqual({ what: 'bench', inside: ['8,20'], profiles: false });
    expect(readArguments(['bench', '40', '--profile'])).toEqual({ what: 'bench', inside: ['40', '--profile'], profiles: true });
    expect(readArguments(['bench', '8,20', '--rounds=3'])).toEqual({ what: 'bench', inside: ['8,20', '--rounds=3'], profiles: false });
    expect(readArguments(['ignored', 'pty-host'])).toEqual({ what: 'ignored', inside: ['pty-host'] });
    expect(readArguments(['ignored', '1/2'])).toEqual({ what: 'ignored', inside: ['1/2'] });
    expect(readArguments(['ignored', '1/2', '--devtools']).inside).toEqual(['1/2', '--devtools']);
    expect(() => readArguments(['ignored', '3/2'])).toThrow('outside 1 to 2');
    expect(readArguments(['ignored', 'kangentic-app', '--devtools']).inside).toEqual(['kangentic-app', '--devtools']);
    expect(readArguments(['specs', 'devtools-sessions', '--devtools']).inside).toEqual(['devtools-sessions', '--devtools']);
    expect(readArguments(['proof', 'devtools-sessions', '--devtools'])).toEqual({ what: 'proof', inside: ['devtools-sessions', '--devtools'] });
    expect(readArguments(['test', '--devtools']).inside).toEqual(['--devtools']);
    expect(readArguments(['test', 'git-core', '--oldest-git']).inside).toEqual(['git-core', '--oldest-git']);
    expect(readArguments(['lines'])).toEqual({ what: 'lines', inside: [] });
    expect(readArguments(['mutants', 'run-guard', 'crates/shared/run-guard/src/fence.rs'])).toEqual({ what: 'mutants', inside: ['run-guard', 'crates/shared/run-guard/src/fence.rs'] });
    expect(readArguments(['mutants', 'git-core', '--shard=3/20', '--re=replace a::b']).inside).toEqual(['git-core', '--shard=3/20', '--re=replace a::b']);
    expect(() => readArguments(['shell', '--devtools'])).toThrow('port-box: ');
    expect(() => readArguments(['ignored', 'pty-host', '--devtools'])).toThrow('only for the crates that have those tools');
    expect(readArguments(['window'])).toEqual({ what: 'window', inside: [] });
    expect(readArguments(['window', 'system', 'speed', '--rounds=5'])).toEqual({ what: 'window', inside: ['system', 'speed', '--rounds=5'] });
    for (const wrong of [['mutants'], ['mutants', 'git-core', '--shard=20/20'], ['mutants', 'git-core', '--shard=1'], ['mutants', 'git-core', '--re='], ['mutants', '--shard=0/2'], ['test', '--re=a'], ['mutants', 'run-guard', '/etc/passwd'], ['lines', 'a', 'b'], ['specs', '--oldest-git'], ['install', 'dmg'], ['moves', 'exe'], ['package', 'deb'], ['window', 'no-such-part'], ['window', '--oldest-git'], [], ['ignored', 'a', 'b'], ['ignored', '1/2', 'a'], ['test', '1/2'], ['ignored', '--original'], ['tests'], ['test', '--ignored'], ['test', 'a', '--include-ignored'], ['test', 'a', 'b'], ['test', '--original'], ['specs', '--vm'], ['bench', 'many'], ['bench', '8', '20'], ['bench', '--devtools'], ['bench', '--rounds=0'], ['specs', '--rounds=3'], ['tools', '--original'], ['specs', '--screens', '--small']]) {
      expect(() => readArguments(wrong)).toThrow('port-box: ');
    }
  });

  it('knows which runs measure', () => {
    const measures = (...words: string[]) => isMeasurement(readArguments(words));
    expect([measures('bench'), measures('window', 'drive', 'speed')]).toEqual([true, true]);
    expect([measures('window'), measures('window', 'drive'), measures('test', 'speed'), measures('specs'), measures('shell')]).toEqual([false, false, false, false, false]);
  });

  it('takes a commit and nothing that a shell would read', () => {
    expect(takeSources('a'.repeat(40))).toContain(`--detach ${'a'.repeat(40)}`);
    expect(() => takeSources('HEAD; true')).toThrow('is not a commit');
    expect(insideCommand(['test', "it's"]).at(-1)).toContain("'test' 'it'\\''s'");
  });

  const files = { setup: 'setup', bundle: 'bundle', head: 'head', found: 'found' };

  it('gives a network to what fetches, and to nothing that runs the port', () => {
    const asked = containers({ image: IMAGE, commit: 'a'.repeat(40), wishes: readArguments(['specs', 'check-board']), files: { ...files, screens: 'page', viewer: 'viewer page' } });
    const networks = Object.entries(asked).map(([name, options]) => [name, valueOf(createArguments(options), '--network')]);
    expect(networks).toEqual([['setup', 'bridge'], ['packages', 'bridge'], ['play', 'none'], ['shell', 'none']]);
    expect(asked.play.takes.map(([from]) => from)).toEqual(['head', 'bundle', 'page', 'viewer page']);
    // Another run can have had the volume in between.
    for (const { command } of [asked.play, asked.shell]) expect(command.at(-1)).toContain('git checkout');
    // A run that was stopped leaves its turn, and a new container gives its process number to another program.
    expect(asked.play.command.at(-1)).toContain('rm -f dist/port-spec/running.txt');
  });

  it('leaves out for the ignored tests what none of them starts, and for no other command', () => {
    const fetches = (...words: string[]) => containers({ image: IMAGE, commit: 'a'.repeat(40), wishes: readArguments(words), files }).packages.command.at(-1);
    for (const words of [['ignored'], ['ignored', '1/2']]) expect(fetches(...words)).toMatch(/inside\.mjs 'packages' 'tests-only'$/);
    for (const words of [['test'], ['lines'], ['specs'], ['tools'], ['shell']]) expect(fetches(...words)).toMatch(/inside\.mjs 'packages'$/);
    expect(fetches('package')).toMatch(/inside\.mjs 'packages' 'package'$/);
  });

  it('fetches only what plays the files when the programs come from outside, and takes the checkout that is there', () => {
    const asking = (more: object) => containers({ image: IMAGE, commit: 'a'.repeat(40), wishes: readArguments(['specs']), files: { ...files, screens: 'page', viewer: 'viewer page', ...more } });
    const ready = asking({ programs: 'programs', bundle: undefined });
    expect(ready.packages.command.at(-1)).toMatch(/inside\.mjs 'packages' 'played'$/);
    expect(ready.packages.takes).toEqual([]);
    expect(ready.play.takes).toEqual([['head', '/box/in/results.txt'], ['programs', '/box/in/programs'], ['page', '/box/in/screens'], ['viewer page', '/box/in/viewer']]);
    for (const { command } of [ready.packages, ready.play]) {
      expect(command.at(-1)).not.toContain('git fetch');
      expect(command.at(-1)).toContain(`--detach ${'a'.repeat(40)}`);
    }
    // A volume of its own has no commit yet, so there it still comes with the bundle.
    expect(asking({ programs: 'programs' }).play.takes).toContainEqual(['bundle', '/box/in/source.bundle']);
    const usual = asking({});
    expect(usual.packages.command.at(-1)).toMatch(/inside\.mjs 'packages'$/);
    expect(usual.packages.command.at(-1)).toContain('git fetch');
  });

  it('puts programs from outside where a build leaves them, with the right to run', () => {
    const folder = fs.mkdtempSync(path.join(os.tmpdir(), 'port-box-programs-'));
    const [from, target] = [path.join(folder, 'in'), path.join(folder, 'target', 'debug')];
    expect(takePrograms(from, target)).toBe(false);
    fs.mkdirSync(from);
    fs.writeFileSync(path.join(from, 'kangentic-app'), 'program', { mode: 0o644 });
    expect(takePrograms(from, target)).toBe(true);
    expect(fs.readFileSync(path.join(target, 'kangentic-app'), 'utf8')).toBe('program');
    // Windows has no such right.
    if (process.platform !== 'win32') expect(fs.statSync(path.join(target, 'kangentic-app')).mode & 0o777).toBe(0o755);
    fs.rmSync(folder, { recursive: true, force: true });
  });

  it('brings the pictures of a window out', () => {
    const asked = containers({ image: IMAGE, commit: 'a'.repeat(40), wishes: readArguments(['window']), files: { ...files, pictures: 'pictures' } });
    expect(asked.setup.command).toEqual(['bash', '/setup.sh']);
    expect(valueOf(createArguments(asked.play), '--network')).toBe('none');
    expect(asked.play.gives).toContainEqual(['/box/out/window', 'pictures']);
  });

  it('gives the ladder of agents the page and no network, and refuses it outside of the container', () => {
    const asked = containers({ image: IMAGE, commit: 'a'.repeat(40), wishes: readArguments(['bench']), files: { ...files, screens: 'page' } });
    expect(valueOf(createArguments(asked.play), '--network')).toBe('none');
    expect(asked.play.takes.map(([from]) => from)).toContain('page');
    for (const script of [['scripts/port-box/inside.mjs', 'bench'], ['scripts/port-bench/ladder.mjs', '--program', 'electron-build']]) {
      const { status, stderr } = spawnSync(process.execPath, script, { encoding: 'utf8' });
      expect(status).not.toBe(0);
      expect(stderr).toContain('runs in the test container only');
    }
  });

  it('gives the ignored tests no network, and refuses them outside of the container', () => {
    const asked = containers({ image: IMAGE, commit: 'a'.repeat(40), wishes: readArguments(['ignored', 'pty-host']), files });
    expect(valueOf(createArguments(asked.play), '--network')).toBe('none');
    expect(asked.play.command.at(-1)).toContain("inside.mjs 'ignored' 'pty-host'");
    for (const words of [['ignored'], ['lines'], ['mutants', 'run-guard']]) {
      const { status, stderr } = spawnSync(process.execPath, ['scripts/port-box/inside.mjs', ...words], { encoding: 'utf8' });
      expect(status).not.toBe(0);
      expect(stderr).toContain('run in the test container only');
    }
  });

  it('has an SSH server for itself only, and refuses to start one outside of the container', async () => {
    const settings = serverSettings({ folder: '/box/out/sshd', port: 2222 });
    expect(settings.match(/^ListenAddress .*$/gm)).toEqual(['ListenAddress 127.0.0.1']);
    await expect(openSshServer({ folder: 'nowhere' })).rejects.toThrow('in the test container only');
  });

  it('gives a person the container, and says how their shell ended', async () => {
    const asked = { image: IMAGE, command: ['true'] };
    let end = (_: number) => {};
    const inContainer = () => new Promise<number>((resolve) => { end = resolve; });
    const docker = { inContainer, isRunning: () => true, shellArguments: (command: string) => ['exec', command], removeOwn: () => end(137) };
    expect(await shell(docker, asked, { open: () => 3 })).toBe(3);

    const neverOpened = () => { throw new Error('there is nothing to open'); };
    const gone = (inContainerThen: () => Promise<number>) => shell({ ...docker, isRunning: () => false, inContainer: inContainerThen }, asked, { open: neverOpened, look: 1 });
    await expect(gone(async () => { throw new Error('refused'); })).rejects.toThrow('refused');
    expect(await gone(async () => 0)).toBe(2);
    expect(await gone(async () => 128)).toBe(128);
  });
});

describe('a container that installs a package', () => {
  const ROOT = path.resolve(__dirname, '..', '..');
  /** Every file that a script loads as it starts. */
  function loadedBy(script: string, found = new Set<string>()): Set<string> {
    if (found.has(script)) return found;
    found.add(script);
    const text = fs.readFileSync(path.join(ROOT, script), 'utf8');
    for (const [, name] of text.matchAll(/^(?:import|export) (?:[^;]*? from )?'(\.[^']+)';/gm)) loadedBy(path.posix.join(path.posix.dirname(script), name), found);
    return found;
  }

  it.each([
    ['installs', DRIVEN_BY, ['crates/app/drive/drive-installed.mjs']],
    ['updates', MOVED_BY, ['scripts/port-box/move.mjs', 'scripts/port-box/update.mjs']],
  ])('has every file of the script that %s it', (_what, parts, scripts) => {
    const loaded = scripts.flatMap((script) => [...loadedBy(script)]);
    expect(loaded.length).toBeGreaterThan(4);
    expect(loaded.filter((file) => !parts.some((part) => file === part || file.startsWith(`${part}/`)))).toEqual([]);
  });
});

describe('the steps inside', () => {
  const crate = (name: string, extra: Record<string, unknown> = {}) => ({
    name, manifest_path: `/box/work/source/crates/${name.replace('kangentic-', '')}/Cargo.toml`, dependencies: [], targets: [{ name, kind: ['lib'] }], ...extra,
  });
  const example = (name: string) => ({ name, kind: ['example'] });
  const packages = [
    crate('kangentic-core-link', { targets: [{ name: 'core', kind: ['lib'] }, example('measure')] }),
    crate('kangentic-ui-board', { dependencies: [{ name: 'dioxus' }], targets: [{ name: 'board', kind: ['lib'] }, example('pages')] }),
  ];

  it('play every crate, build no page, and never ask for an ignored test', () => {
    const steps = testSteps(packages, undefined);
    expect(steps.map(({ label }) => label)).toEqual(['compile', 'examples a test may start', 'tests', 'tests in the docs']);
    const words = steps.flatMap(({ args }) => args);
    expect(words).toContain('measure');
    expect(words).not.toContain('pages');
    expect(words.join(' ')).not.toContain('ignored');
  });

  it('play the ignored tests alone, without the halves that wait for input', () => {
    // Without a name only the crates that have one are compiled.
    expect(ignoredSteps(packages, undefined, ({ name }: { name: string }) => name === 'kangentic-core-link').at(-1)!.args.slice(0, 4)).toEqual(['test', '-p', 'kangentic-core-link', '--tests']);
    expect(() => ignoredSteps(packages, undefined, () => false)).toThrow('No crate has such a test');
    expect(hasIgnored(path.resolve(__dirname, '../../crates/shared/run-guard'))).toBe(true);
    expect(hasIgnored(path.resolve(__dirname, '../../crates/shared/types'))).toBe(false);
    const steps = ignoredSteps(packages, 'core-link');
    expect(steps.map(({ label }) => label)).toEqual(['compile', 'examples a test may start', 'tests with #[ignore]']);
    expect(steps.at(-1)!.args).toEqual(['test', '-p', 'kangentic-core-link', '--tests', '--no-fail-fast', '--', '--ignored', ...LEFT_OUT.flatMap((name) => ['--skip', name])]);
    expect(passedTests('test a::b ... ok\ntest a::c ... FAILED\ntest d ... ignored\n')).toEqual(['a::b']);
    // These start the app's program, and that one an agent with the hook program and a host with its own. All are of other crates.
    const app = crate('kangentic-app');
    const agents = crate('kangentic-running-agent');
    const ofAgents = ignoredSteps([...packages, app, agents], 'running-agent');
    expect(ofAgents[0].args).toEqual(['build', '-p', 'kangentic-running-agent', '--tests', '--keep-going', '-p', 'kangentic-app', '-p', 'kangentic-agent-core', '-p', 'kangentic-remote-host-program', '--bins']);
    // A second build would have other libraries, and compile most crates again.
    expect(ofAgents.map(({ args }) => args[0])).toEqual(['build', 'test']);
    expect(ignoredSteps([...packages, app, agents], undefined, ({ name }: { name: string }) => name !== 'kangentic-core-link')[0].args.filter((word: string) => word === 'kangentic-app')).toHaveLength(1);
    expect(ignoredSteps([...packages, app, agents], 'app').flatMap(({ args }) => args)).not.toContain('--bins');
    // Cargo refuses the app's feature in a build without the app, so only the steps that build it get it.
    expect(featuresOfStep(['--devtools'], ['build', '-p', 'kangentic-agent-core'])).toEqual([]);
    const withTools = (steps: { args: string[] }[]) => steps.map(({ args }) => featuresOfStep(['--devtools'], args).length > 0);
    expect(withTools(ofAgents)).toEqual([true, true]);
    expect(withTools(testSteps(packages, undefined))).toEqual([true, true, true, true]);
    expect(featuresOfStep([], ['build', '--workspace'])).toEqual([]);
    expect(featuresOfStep(['--devtools'], ['test', '-p', 'kangentic-core'])).toEqual(['--features', 'kangentic-core/devtools']);
    expect(featuresOfStep(['--devtools'], ['build', '--workspace'])).toEqual(['--features', 'kangentic-app/devtools,kangentic-core/devtools,kangentic-running-agent/devtools']);
  });

  describe('of one part of the ignored tests', () => {
    /** What a test program answers to --list. */
    const listing = (...names: string[]): string => `${names.map((name) => `${name}: test\n`).join('')}\n${names.length} ${names.length === 1 ? 'test' : 'tests'}, 0 benchmarks\n`;
    const stepsOf = (part?: string) => ignoredSteps(packages, undefined, ({ name }: { name: string }) => name === 'kangentic-core-link', part);
    const cut = (part: string, answer: string) => {
      const asks = stepsOf(part).at(-1)!;
      if (!('next' in asks)) throw new Error('the last step asks for no names');
      return asks.next(answer);
    };

    it('ask the programs for their tests, and then play those of the part by their whole names', () => {
      const whole = stepsOf();
      expect(stepsOf('1/2').slice(0, -1)).toEqual(whole.slice(0, -1));
      expect(stepsOf('1/2').at(-1)!.args).toEqual([...whole.at(-1)!.args, '--list']);
      const names = ['a::one', 'a::one_more', 'b'];
      const parts = ['1/2', '2/2'].map((part) => cut(part, listing(...names)));
      // The same crates as before, or Cargo would compile once more. The name of one test can be the beginning of another.
      for (const { args } of parts) expect(args.slice(0, 8)).toEqual(['test', '-p', 'kangentic-core-link', '--tests', '--no-fail-fast', '--', '--ignored', '--exact']);
      expect(parts.flatMap(({ args }) => args.slice(8)).sort()).toEqual(names);
      expect(parts.flatMap(({ expected }) => expected).sort()).toEqual(names);
    });

    it('know which have to run, also when two programs have a test of the same name', () => {
      const { args, expected } = cut('1/1', listing('same', 'a') + listing('same') + listing());
      expect([args.slice(8), expected]).toEqual([['a', 'same'], ['same', 'a', 'same']]);
      const ended = 'test same ... ok\ntest a - should panic ... ok\ntest same ... FAILED\n';
      expect(notPlayed(expected, ended)).toEqual([]);
      // A test that starts its own program again prints its name twice, and that hides no other one.
      expect(notPlayed(expected, `${ended}test same ... ok\n`)).toEqual([]);
      expect(notPlayed(expected, 'test same ... ok\ntest same ... ok\ntest same ... ok\n')).toEqual(['a']);
      expect(notPlayed(expected, 'test same ... ok\ntest a ... ignored\n')).toEqual(['same', 'a']);
    });

    it('fail when the answer is not whole, and when a part would play nothing', () => {
      expect(listedTests(listing('a', 'b'))).toEqual(['a', 'b']);
      expect(() => listedTests('a: test\n\n2 tests, 0 benchmarks\n')).toThrow('have 2 tests, and 1');
      expect(() => listedTests(listing())).toThrow('have 0 tests');
      expect(() => testsOfPart(['a'], '2/2')).toThrow('has no test');
    });
  });

  it('take another Git when they are asked to, and the one of the system else', () => {
    expect(gitOf(['git-core', '--oldest-git'], '/usr/bin')).toEqual({ PATH: '/opt/git-oldest/bin:/usr/bin' });
    expect(gitOf(['git-core'])).toEqual({});
  });

  it('break one crate in its checkout, and ask every test each time but the halves that wait for input', () => {
    const words = mutantArguments('run-guard', ['crates/shared/run-guard/src/fence.rs'], '/out');
    expect(words).toEqual(expect.arrayContaining(['--in-place', 'kangentic-run-guard', 'crates/shared/run-guard/src/fence.rs', '--cargo-arg=--offline']));
    expect(words.slice(-EVERY_TEST.length)).toEqual(EVERY_TEST);
    // Neither a build nor a test goes on for ever.
    for (const limit of ['--build-timeout', '--minimum-test-timeout']) expect(Number(words[words.indexOf(limit) + 1])).toBeGreaterThan(0);
    expect(words.indexOf('--build-timeout')).toBeLessThan(words.indexOf('--'));
    expect(EVERY_TEST.filter((word) => word === '--skip')).toHaveLength(LEFT_OUT.length);
  });

  it('take a sample of the breaks from all files, or the ones that are named', () => {
    const words = mutantArguments('git-core', ['--shard=3/20', '--re=replace a::b'], '/out');
    expect(words.slice(0, words.indexOf('--cargo-arg=--offline'))).toEqual(expect.arrayContaining(['--shard=3/20', '--sharding', 'round-robin', '--re=replace a::b']));
    expect(words).not.toContain('--file');
    expect(mutantArguments('git-core', ['crates/a.rs'], '/out')).not.toContain('--sharding');
  });

  it('say which test noticed the breaks, so that one which always fails shows', () => {
    const logs = ['test a ... FAILED\ntest b ... ok\n', 'test a ... FAILED\ntest b ... FAILED\n', 'memory allocation of 8 bytes failed\n'];
    expect(noticedBy(logs)).toEqual(['2 of 3 noticed by a', '1 of 3 noticed by b', '1 of 3 noticed, and no failed test is named: the program ended before it could']);
    expect(noticedBy(logs, 1)[0]).toBe('2 of 3 noticed by a');
    expect(noticedBy([])).toEqual([]);
  });

  it('fail on a break nobody noticed, also when another one never ended', () => {
    expect([mutantsStatus(0, 0), mutantsStatus(3, 0)]).toEqual([0, 0]);
    expect([mutantsStatus(2, 1), mutantsStatus(3, 1), mutantsStatus(4, 0), mutantsStatus(null, 0)]).toEqual([2, 2, 4, 2]);
  });

  it('build the programs of the port, with the tools for developers when they are asked for', () => {
    expect(programArguments([])).toEqual(expect.arrayContaining(['build', '--locked', 'kangentic-app', 'kangentic-box-window']));
    expect(programArguments([])).not.toContain('--features');
    const words = programArguments(['--devtools'], ['--release']);
    expect(words[words.indexOf('--features') + 1]).toBe('kangentic-app/devtools');
    expect(words.at(-1)).toBe('--release');
  });

  it('do not compile a crate for tests in its docs when it says that it has none', () => {
    const plain = { ...crate('kangentic-core'), targets: [{ kind: ['lib'], name: 'core', doctest: false }] };
    const documented = { ...crate('kangentic-other'), targets: [{ kind: ['lib'], name: 'other', doctest: true }] };
    expect(testSteps([plain, documented], undefined).at(-1)!.args).toEqual(['test', '-p', 'kangentic-other', '--doc', '--no-fail-fast']);
    expect(testSteps([plain], undefined).at(-1)!.label).toBe('tests');
    expect(testSteps([documented], undefined).at(-1)!.args).toContain('--workspace');
  });

  it('play one crate by its folder or its name', () => {
    for (const name of ['core-link', 'kangentic-core-link']) {
      expect(testSteps(packages, name)[0].args).toEqual(['build', '-p', 'kangentic-core-link', '--tests', '--keep-going']);
    }
    expect(() => testSteps(packages, 'no-such')).toThrow('There is no crate');
  });

  it('name each failed test once', () => {
    const text = 'test a::b ... ok\ntest a::c ... FAILED\ntest d - should panic ... FAILED\ntest a::c ... FAILED\n';
    expect(failedTests(text)).toEqual(['a::c', 'd']);
  });
});

describe('the end to end files inside', () => {
  it('counts the cases of each group, and names a file nobody played', () => {
    const text = [
      'passed  e2e/one.spec.ts: opens',
      'failed [later]  e2e/one.spec.ts: closes  (no screen)',
      'left out  e2e/two.spec.ts: drags  (Electron only)',
    ].join('\n');
    const groups = new Map([['check-board', ['ui/other.spec.ts', 'e2e/one.spec.ts']], ['check-git', ['e2e/two.spec.ts', 'e2e/three.spec.ts']]]);
    expect(groupNumbers(text, groups, ['e2e/one.spec.ts', 'e2e/two.spec.ts', 'e2e/three.spec.ts'])).toEqual([
      'check-board: 1 files, 2 cases: 1 failed, 1 passed',
      'check-git: 2 files, 1 cases: 1 left out. NOT PLAYED: e2e/three.spec.ts',
      'all: 3 files, 3 cases: 1 failed, 1 left out, 1 passed. NOT PLAYED: e2e/three.spec.ts',
    ]);
  });

  it('counts the cases of a file in Rust like any other', () => {
    const text = 'passed  ui/one.rs: opens\nfailed [port]  ui/one.rs: closes  (no screen)\n';
    expect(groupNumbers(text, new Map(), ['ui/one.rs'])).toEqual(['all: 1 files, 2 cases: 1 failed, 1 passed']);
    expect(specsStatus(0, 'passed  ui/one.rs: opens\n', ['ui/one.rs'])).toBe(0);
  });

  it('keeps the end of what each start logged', () => {
    const text = '== e2e/one.spec.ts\nfirst\nsecond\nthird\n== e2e/one.spec.ts\n\n== e2e/two.spec.ts\nonly\n';
    expect(lastOfEach(text, { ofOne: 2 })).toEqual([
      '== e2e/one.spec.ts', '(1 lines before)', 'second', 'third', '== e2e/one.spec.ts', '== e2e/two.spec.ts', 'only',
    ]);
    // With little room every start still has its end.
    expect(lastOfEach(text, { ofOne: 2, most: 9 })).toEqual([
      '== e2e/one.spec.ts', '(2 lines before)', 'third', '== e2e/one.spec.ts', '== e2e/two.spec.ts', 'only',
    ]);
  });

  it('shows all that Playwright said of a case that failed', () => {
    const cases = [
      { name: 'works', status: 'passed', errors: [] },
      { name: 'waits', status: 'timedOut', errors: ['Call log:\n  - <div> intercepts pointer events', 'waiting in: Click'] },
    ];
    expect(whatFailed(`${JSON.stringify({ spec: 'e2e/one.spec.ts', cases })}\n`)).toEqual([
      '== e2e/one.spec.ts: waits', 'Call log:', '  - <div> intercepts pointer events', 'waiting in: Click',
    ]);
  });

  it('writes down what broke in the page, also in a case that passed', () => {
    const cases = [
      { name: 'opens', status: 'passed', console: ['a warning', 'panicked at list.rs:7:\ntwo rows with one key'], pageErrors: ['RuntimeError: unreachable'] },
      { name: 'closes', status: 'failed', console: ['a warning'], pageErrors: [] },
    ];
    expect(whatBroke(`${JSON.stringify({ spec: 'e2e/one.spec.ts', cases })}\n`)).toEqual([
      '== e2e/one.spec.ts: opens', 'panicked at list.rs:7:', 'two rows with one key', 'RuntimeError: unreachable',
    ]);
  });

  it('fails when a file was not played, whatever port-spec.mjs says', () => {
    const text = 'passed  e2e/one.spec.ts: opens\n';
    expect(specsStatus(0, text, ['e2e/one.spec.ts'])).toBe(0);
    expect(specsStatus(0, text, ['e2e/one.spec.ts', 'e2e/two.spec.ts'])).toBe(1);
    expect(specsStatus(1, text, ['e2e/one.spec.ts'])).toBe(1);
    expect(specsStatus(null, '', ['e2e/one.spec.ts'])).toBe(2);
  });

  it('knows the container by what it is', () => {
    const file = (uid: number, isFile = true) => ({ uid, isFile: () => isFile });
    const isBox = (platform: string, files: Record<string, unknown>) => isTestBox({ platform, about: (name: string) => files[name] });
    const docker = { '/.dockerenv': file(0) };
    const mark = '/etc/kangentic-port-box';
    expect(isBox('linux', { ...docker, [mark]: file(0) })).toBe(true);
    expect(isBox('win32', { ...docker, [mark]: file(0) })).toBe(false);
    expect(isBox('linux', { [mark]: file(0) })).toBe(false);
    expect(isBox('linux', docker)).toBe(false);
    expect(isBox('linux', { ...docker, [mark]: file(1000) })).toBe(false);
    expect(isBox('linux', { ...docker, [mark]: file(0, false) })).toBe(false);
    // The one that tries packages is another, and starts no agents.
    const files: Record<string, unknown> = { ...docker, [`${mark}-install`]: file(0) };
    expect(isBox('linux', files)).toBe(false);
    expect(isInstallBox({ platform: 'linux', about: (name: string) => files[name] })).toBe(true);
  });

  it('gives a program what its spec gives it, and no way to send anything', () => {
    const environment = boxEnvironment({ NODE_ENV: 'test', KANGENTIC_TELEMETRY: '1', NOT_THERE: undefined });
    expect(environment).toMatchObject({ NODE_ENV: 'test', KANGENTIC_TELEMETRY: '0', KANGENTIC_ERROR_REPORTING: '0' });
    expect(environment).not.toHaveProperty('NOT_THERE');
  });
});
