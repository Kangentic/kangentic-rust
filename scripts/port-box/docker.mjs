// Every Docker call of port-box.mjs.
//
// Docker here can hold the user's other projects. So each name this file starts, stops or removes begins with
// `kangentic-port-box` and is written out in full: there is no `prune`, no filter and no list to go through.
//
// The image is not made with `docker build`. A build adds to the one build cache of this computer, and Docker
// then throws away the oldest of it, which is the user's. A container that ran `setup.sh` and was saved with
// `docker commit` leaves that cache alone.
import { spawn, spawnSync } from 'node:child_process';
import os from 'node:os';

export const NAME = 'kangentic-port-box';
/** Two runs go side by side. The first place has the names from before there were two, so an older checkout still waits for it. */
export const PLACES = [NAME, `${NAME}-2`];
/** The sources, what Cargo and npm fetched, and what was compiled. It makes the second run at a place a short one. */
export const volumeOf = (place) => `${ownName(place)}-work`;
/** The container of a run that measures and waits. It is never started. A checkout with this script sees it, and starts nothing before that run. */
export const WAITING = `${NAME}-waiting`;
/** What has to be free of the real memory before a second run starts beside another one. */
const ROOM = 16 * 1024 ** 3;
/** Ubuntu 24.04. By its digest, so the user's own `ubuntu:24.04` never becomes another one. */
export const BASE = 'ubuntu@sha256:4fbb8e6a8395de5a7550b33509421a2bafbc0aab6c06ba2cef9ebffbc7092d90';
/** Ubuntu 22.04, where the packages are built, because a program asks for the C library of its builder. */
export const PACKAGE_BASE = 'ubuntu@sha256:f8094bc50f643efc04935a4bc01e4050c7e117cfaefc6653c8215aa876f7762f';
/**
 * Where a package is installed: the systems 0.74.0 ran on, AlmaLinux 9 with the oldest C library that the packages run on, and the newest Fedora (45). By
 * digest as well. No update is tried where `isInstallOnly` stands.
 */
export const INSTALL_BASES = {
  'ubuntu-22.04': { kind: 'deb', base: PACKAGE_BASE },
  'debian-12': { kind: 'deb', base: 'debian@sha256:b67460dbc208490b4a9bc304fbf64bdbba683ac535343686e2fe5639eeffd9e6' },
  'ubuntu-24.04': { kind: 'deb', base: BASE },
  'almalinux-9': { kind: 'rpm', base: 'almalinux@sha256:02df05719ef287ebd0df0a1eedb9172a00bd70703aed7b25660e426b8e0d6047', isInstallOnly: true },
  fedora: { kind: 'rpm', base: 'fedora@sha256:a7d72ba2745b100a3351087472e5ee7b2450af7cf331e7673007e3817612839c' },
};
/** Systems whose C library is too old for a package, so they have to refuse it. */
export const REFUSED_BASES = {
  deb: { system: 'ubuntu-20.04', base: 'ubuntu@sha256:8feb4d8ca5354def3d8fce243717141ce31e2c428701f6682bd2fafe15388214' },
  rpm: { system: 'almalinux-8', base: 'almalinux@sha256:768bedc30fe0a536adb0a65d2eddb7caad364e514fbddd0ae9e026975f590342' },
};
/**
 * What installing a package takes, and what the sandbox of Chromium takes to shut a page in. The container has no
 * folder, volume, network or process of anything else.
 */
const INSTALL_RIGHTS = ['CHOWN', 'DAC_OVERRIDE', 'FOWNER', 'FSETID', 'KILL', 'SETGID', 'SETUID', 'SYS_ADMIN', 'SYS_CHROOT'];
/** What an update of an installed app takes beside them: `sudo` writes down who asked, and the place of the passwords locks its memory. */
const MOVE_RIGHTS = ['AUDIT_WRITE', 'IPC_LOCK'];
/** Holds the number of the script that made the container. */
const SCRIPT = `${NAME}.script`;
/** On a run that measures, so no other one starts beside it. */
const ALONE = `${NAME}.alone`;

/** Throws for a name that is not this script's own. */
export function ownName(name) {
  if (!/^kangentic-port-box(?:[-:][\w.-]+)?$/.test(name)) throw new Error(`port-box: ${name} is not mine, so I leave it alone`);
  return name;
}

/**
 * What a container may use. A computer of GitHub has 4 processors, and Docker refuses a container that asks for more than there are.
 * The defaults are for the computer of a person who works beside it.
 */
export function limits(environment = process.env) {
  const { PORT_BOX_MEMORY: memory = '8g', PORT_BOX_PROCESSORS: processors = '6' } = environment;
  if (!/^[1-9]\d*g$/.test(memory)) throw new Error(`port-box: PORT_BOX_MEMORY is a number of gigabytes such as 8g, not ${memory}`);
  if (!/^[1-9]\d*$/.test(processors)) throw new Error(`port-box: PORT_BOX_PROCESSORS is a whole number, not ${processors}`);
  return { memory, processors };
}

/** The folder of the container that keeps what was fetched and compiled. */
export const WORK = '/box/work';

/**
 * What is mounted there: a volume of its own. A computer of GitHub has nothing else on it, and its cache is unpacked into this very
 * folder. So there it is the folder itself, and paths that a build left are right on both sides.
 */
function workMount(place, { PORT_BOX_WORK: folder, GITHUB_ACTIONS: isOnGitHub } = process.env) {
  if (!folder) return `type=volume,source=${volumeOf(place)},target=${WORK}`;
  if (folder !== WORK || !isOnGitHub) throw new Error(`port-box: PORT_BOX_WORK is for a computer of GitHub, and there it is ${WORK}`);
  return `type=bind,source=${WORK},target=${WORK}`;
}

/** What a build in the container is told from outside: the program that knows what was compiled before, and how many compilers run. */
const HANDED_ON = ['RUSTC_WRAPPER', 'PORT_CI_SCCACHE', 'SCCACHE_DIR', 'SCCACHE_IDLE_TIMEOUT', 'PORT_BOX_JOBS'];
/** And what else a workflow names in `PORT_BOX_HANDS_ON`. That of a release has names that stand in no script. */
const handedOn = (environment = process.env) => (environment.PORT_BOX_WORK ? [...HANDED_ON, ...(environment.PORT_BOX_HANDS_ON ?? '').split(' ')].filter((name) => environment[name]).flatMap((name) => ['--env', `${name}=${environment[name]}`]) : []);

/** The arguments of `docker create`. `isSetup` makes an image, which only root can. `isInstall` installs a package, and `isMove` updates one too. */
export function createArguments({ image, command, hasNetwork = false, isSetup = false, isInstall = false, isMove = false, isAlone = false, place = NAME, script = process.pid, environment }) {
  const { memory, processors } = limits(environment);
  return [
    'create',
    '--name', ownName(place),
    '--label', `${SCRIPT}=${script}`,
    ...(isAlone ? ['--label', `${ALONE}=true`] : []),
    // Without it an ended process stays in the list, and the tests about ended processes mislead.
    '--init',
    '--memory', memory,
    // The same number, so none of it is swap.
    '--memory-swap', memory,
    '--cpus', processors,
    // The user's own containers go first.
    '--cpu-shares', '256',
    '--pids-limit', '4096',
    // Chromium and Electron crash with the usual 64 MB.
    '--shm-size', '1g',
    '--network', hasNetwork ? 'bridge' : 'none',
    ...(isInstall ? ['--pull', 'never', '--user', 'root', '--cap-drop', 'ALL', ...[...INSTALL_RIGHTS, ...(isMove ? MOVE_RIGHTS : [])].flatMap((right) => ['--cap-add', right])] : []),
    ...(isSetup || isInstall ? [] : [
      '--pull', 'never',
      '--user', 'dev',
      '--cap-drop', 'ALL',
      '--security-opt', 'no-new-privileges',
      '--mount', workMount(place, environment),
      ...handedOn(environment),
    ]),
    image,
    ...command,
  ];
}

/** Runs Docker and gives back what it said. */
export function runDocker(args) {
  const { status, stdout, stderr, error } = spawnSync('docker', args, { encoding: 'utf8', windowsHide: true, maxBuffer: 64 * 1024 * 1024 });
  return { status: error ? null : status, stdout: (stdout ?? '').trim(), stderr: (stderr ?? '').trim() };
}

/** Starts the container and shows what it prints. Gives back the exit code of what ran in it. */
export function followDocker(args) {
  return new Promise((resolve) => {
    const child = spawn('docker', args, { stdio: ['ignore', 'inherit', 'inherit'], windowsHide: true });
    child.on('error', () => resolve(null));
    child.on('exit', (code) => resolve(code));
  });
}

/** What a process was started with, or nothing when the system does not say. */
function commandOf(pid) {
  const [program, args] = process.platform === 'win32'
    ? ['powershell.exe', ['-NoProfile', '-NonInteractive', '-Command', `(Get-CimInstance Win32_Process -Filter 'ProcessId=${pid}').CommandLine`]]
    : ['ps', ['-p', String(pid), '-o', 'args=']];
  const { stdout } = spawnSync(program, args, { encoding: 'utf8', windowsHide: true });
  return (stdout ?? '').trim();
}

/**
 * Whether a run of port-box has this number. The system gives the number of an ended one to another program. `whenUnsaid` is the
 * answer when the system does not say what has the number.
 */
export function isAlive(pid, command = commandOf, whenUnsaid = true) {
  try {
    process.kill(pid, 0);
  } catch (error) {
    if (error.code !== 'EPERM') return false;
  }
  const text = command(pid);
  return text === '' ? whenUnsaid : text.includes('port-box');
}

/** How often a container whose script is gone is asked to go, five seconds apart. */
const REMOVALS = 12;

const STOPS = ['SIGINT', 'SIGTERM', 'SIGHUP', 'SIGBREAK'];

/**
 * Calls `stop` when somebody ends this script, until the function it returns is called. Only while a container is
 * there: with a listener Node no longer ends by itself, and the waits before it let no listener run.
 */
function onStop(stop) {
  for (const signal of STOPS) process.on(signal, stop);
  return () => { for (const signal of STOPS) process.off(signal, stop); };
}

/**
 * `waitForMemory` is called right before a container is made, and `stopped` after a signal took it away. With `isAlone`
 * nothing runs beside this run. `hasRoom` says whether this computer can carry a second one.
 */
export function openDocker({
  run = runDocker, follow = followDocker, alive = isAlive, pause, waitForMemory = () => {}, stopped = () => {}, say = console.log, script = process.pid,
  isAlone = false, hasRoom = () => os.freemem() >= ROOM,
} = {}) {
  /** The place this run took. It keeps it, because what it fetched is in the volume of that place. */
  let mine;
  /** Whether `WAITING` is of this run. */
  let hasAnnounced = false;
  const must = (args) => {
    const { status, stdout, stderr } = run(args);
    if (status !== 0) throw new Error(`port-box: docker ${args[0]} was refused: ${stderr || stdout || 'no answer'}`);
    return stdout;
  };
  /** By its id, so one that another run made under the same name in between stays. It can be gone already. */
  const remove = ({ id }) => run(['rm', '--force', id]);

  /** One line that says why Docker cannot be used, or nothing. */
  function whyNot() {
    const { status, stdout } = run(['version', '--format', '{{.Server.Os}}']);
    if (status === null) return 'port-box: Docker is not installed here';
    if (status !== 0) return 'port-box: Docker is not running. Start Docker Desktop, then run this again';
    if (stdout !== 'linux') return `port-box: Docker is set to ${stdout} containers, and this needs linux ones. I never switch it`;
    return undefined;
  }

  /** What is at a place: nothing, or whether it runs, which script made it and when, and whether that one measures. */
  function container(place) {
    const format = `{{.Id}} {{.State.Running}} {{index .Config.Labels "${SCRIPT}"}} {{index .Config.Labels "${ALONE}"}} {{.Created}}`;
    const { status, stdout } = run(['container', 'inspect', '--format', format, ownName(place)]);
    if (status !== 0) return undefined;
    const [id, isRunning, madeBy, alone, madeAt] = stdout.split(' ');
    return { id, isRunning: isRunning === 'true', madeBy: Number.parseInt(madeBy ?? '', 10), isAlone: alone === 'true', madeAt: Date.parse(madeAt ?? '') };
  }

  /** The container of another run at a place. One whose script is gone is taken away first. */
  function occupant(place) {
    for (let removals = 0; ; removals += 1) {
      const found = container(place);
      if (!found) return undefined;
      if (Number.isNaN(found.madeBy)) throw new Error(`port-box: there is a container ${place} that this script did not make`);
      // A container at a place holds somebody's work, so it stays when in doubt. `WAITING` holds none, and it would hold up every run.
      if (found.madeBy !== script && alive(found.madeBy, undefined, place !== WAITING)) return found;
      // The run that made it can be taking it away at this moment, and then Docker refuses a second time.
      if (removals > REMOVALS) throw new Error(`port-box: the old container ${place} cannot be removed`);
      if (removals > 0) pause(5_000);
      remove(found);
    }
  }

  /** Says to every checkout that this run measures and waits. Docker refuses it while another one does, and then that one goes first. */
  function announce(image) {
    if (hasAnnounced) return;
    const label = `${SCRIPT}=${script}`;
    hasAnnounced = run(['create', '--name', ownName(WAITING), '--label', label, '--pull', 'never', '--network', 'none', image, 'true']).status === 0;
  }

  function takeAnnouncementBack() {
    const found = hasAnnounced ? container(WAITING) : undefined;
    if (found?.madeBy === script) remove(found);
    hasAnnounced = false;
  }

  /** Waits until this run can start, and gives back the place for it. */
  function waitForTurn(image) {
    for (let hasSaid = false; ; hasSaid = true) {
      const others = new Map(PLACES.map((place) => [place, occupant(place)]).filter(([, found]) => found));
      const free = PLACES.find((place) => !others.has(place) && place === (mine ?? place));
      const mustWait = others.size > 0 && (isAlone || [...others.values()].some((other) => other.isAlone) || !hasRoom());
      const first = free && !mustWait && !hasAnnounced ? occupant(WAITING) : undefined;
      if (free && !mustWait && !first) return free;
      if (isAlone) announce(image);
      if (!hasSaid && first) {
        say(`== waiting: a run that measures goes first (process ${first.madeBy})`);
      } else if (!hasSaid) {
        const reason = isAlone ? 'this run measures, so it waits for' : free ? 'no second run fits now beside' : 'no place is free beside';
        say(`== waiting: ${reason} the other runs of port-box (process ${[...others.values()].map((other) => other.madeBy).join(', ')})`);
      }
      pause(5_000);
    }
  }

  /** Two that ask at once both see an empty computer. When one of them measures, the later one steps back. */
  function hasToStepBack(place) {
    const own = container(place);
    return own !== undefined && PLACES.some((other, index) => {
      const found = other === place ? undefined : container(other);
      if (!found || !(isAlone || found.isAlone)) return false;
      return found.madeAt < own.madeAt || (found.madeAt === own.madeAt && index < PLACES.indexOf(place));
    });
  }

  /** Makes the container at a free place. The name is the lock, so two that ask at once cannot both get the same one. */
  function create(options) {
    try {
      takePlace(options);
    } finally {
      takeAnnouncementBack();
    }
  }

  function takePlace(options) {
    for (;;) {
      const place = waitForTurn(options.image);
      waitForMemory();
      const { status, stderr } = run(createArguments({ ...options, script, place, isAlone }));
      if (status !== 0) {
        if (!/is already in use/.test(stderr)) throw new Error(`port-box: docker create was refused: ${stderr}`);
      } else if (hasToStepBack(place)) {
        remove(container(place));
      } else {
        mine = place;
        return;
      }
    }
  }

  function removeOwn() {
    const found = mine && container(mine);
    if (found?.madeBy === script) remove(found);
  }

  const hasImage = (image) => run(['image', 'inspect', '--format', '{{.Id}}', ownName(image)]).status === 0;

  return {
    whyNot,
    hasImage,
    load: (file) => must(['load', '--quiet', '--input', file]),
    save: (image, file) => must(['save', '--output', file, ownName(image)]),
    /** By its full name, so nothing of the user's can be meant. */
    removeImage: (image) => run(['image', 'rm', ownName(image)]),
    /**
     * Runs one command in a new container. `takes` is copied in before it starts, and `gives` out after it ended,
     * each as `[from, to]`. `saveAs` keeps the container as an image when the command worked.
     */
    async inContainer({ takes = [], gives = [], saveAs, ...options }) {
      create(options);
      const forget = onStop(() => {
        removeOwn();
        stopped();
      });
      try {
        // Another first run can have made it while this one waited.
        if (saveAs && hasImage(saveAs)) return 0;
        for (const [from, to] of takes) must(['cp', '--quiet', from, `${mine}:${to}`]);
        const status = await follow(['start', '--attach', ownName(mine)]);
        // What a run did not write is no fault here. Its status says what went wrong.
        for (const [from, to] of gives) run(['cp', '--quiet', `${mine}:${from}`, to]);
        if (saveAs && status === 0) {
          must(['commit', '--change', 'USER dev', '--change', 'WORKDIR /box/work', ownName(mine), ownName(saveAs)]);
        }
        return status;
      } finally {
        forget();
        removeOwn();
      }
    },
    /** For a person who looks around. The caller hands over its terminal. */
    shellArguments: (command) => ['exec', '--interactive', '--tty', ownName(mine), 'bash', '-lc', command],
    isRunning: () => mine !== undefined && container(mine)?.isRunning === true,
    removeOwn,
  };
}
