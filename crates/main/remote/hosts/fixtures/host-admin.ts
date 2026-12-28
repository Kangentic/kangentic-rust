import { mock } from 'node:test';
import { HostStatusBook } from '../../../../../src/main/remote/host-status';
import { parseDirectoryListing, resolveHostFolder, SshHostAdmin, type SshHostAdminDeps } from '../../../../../src/main/remote/ssh-host-admin';
import { remoteHostReporter } from '../../../../../src/main/remote/remote-report';
import type { Project, SshHost } from '../../../../../src/shared/types';
import { answersInTurn, describeError, outcomeOf, settle, type AnswerStep } from './host-access';
import { answerOf, envShown, HOST_ID, inEnvironment, KEY, kindOf, OLD_KEY, onEach, opensshKey, place, platformNow, SHOWN, unnamed, type Platform, type ProgramKind } from './sign-in';

// ---- What the SSH settings and the Add project dialog do, step by step, on files in memory and with an `ssh` of its own.

type Method = ProgramKind | 'prove' | 'takeOff' | 'hostInfo' | 'programInfo' | 'pathPresence' | 'readFile' | 'writeFiles' | 'runCommand' | 'disconnect' | 'connect'
  | 'removeProject' | 'removeFolder' | 'suspend' | 'reveal' | 'mirror';
type FileCall = 'rename' | 'access' | 'rm' | 'unlink';
interface AdminSetting {
  hosts?: Array<Partial<SshHost>>;
  /** Each project's id, host and folder here. */
  projects?: Array<[string, string, string]>;
  files?: Record<string, string>;
}
type AdminStep = { together?: boolean } & (
  | AnswerStep<Method>
  | { do: 'call'; method: string; args?: unknown[] }
  /** Later calls of this kind on this path fail. */
  | { do: 'refuse'; call: FileCall; path: string }
  | { do: 'set'; live?: boolean; lostRestore?: boolean; failing?: string[] }
  | { do: 'status'; host: string; state: 'connected' | 'unreachable'; detail?: string }
  | { do: 'advance'; ms: number }
);

const START_MS = 1_000_000;
const TICK_MS = 1_000;
const keyOf = (file: string): string => file.replaceAll('\\', '/');
const hostId = (count: number): string => `0000000${count}-0000-4000-8000-000000000000`;
const row = (host: Partial<SshHost>): SshHost => ({ id: hostId(1), name: 'Lab', destination: 'lab', key_path: null, key_created: false, created_at: '2026-01-01T00:00:00.000Z', removed_at: null, reveal_pending: false, ...host }) as SshHost;

/** The recorder's disk renames files only and never fails. This makes it rename folders, and refuse what a step names. */
function watchFiles(refused: Set<string>): void {
  const { files, folders } = (globalThis as unknown as { portRecordFiles: { files: Map<string, unknown>; folders: Set<string> } }).portRecordFiles;
  const { has, get, set, delete: remove } = files;
  let moving: string | null = null;
  const inside = (folder: string, entry: string): boolean => entry === folder || entry.startsWith(`${folder}/`);
  const callNow = (): FileCall | undefined => (['rename', 'access', 'rm', 'unlink'] as const).find((call) => new RegExp(`\\b${call} \\(`).test(new Error().stack!));
  const refuse = (call: FileCall | undefined, file: string): void => {
    if (!call || !refused.has(`${call} ${file}`)) return;
    if (call === 'rename' || call === 'unlink') throw Object.assign(new Error(`EIO: i/o error, ${call}`), { code: 'EIO', syscall: call });
    throw Object.assign(new Error(`EACCES: permission denied, ${call} '${platformNow() === 'win32' ? file.replaceAll('/', '\\') : file}'`), { code: 'EACCES', syscall: call });
  };
  files.has = function (file: string) {
    const call = callNow();
    refuse(call, file);
    if (has.call(this, file)) return true;
    if (call !== 'rename' || ![...files.keys(), ...folders].some((entry) => inside(file, entry))) return false;
    moving = file;
    return true;
  };
  files.get = function (file: string) { return file === moving ? null : get.call(this, file); };
  files.set = function (file: string, bytes: unknown) {
    if (moving === null) return set.call(this, file, bytes);
    const from = moving;
    const moved = (entry: string): string => file + entry.slice(from.length);
    for (const entry of [...files.keys()].filter((name) => inside(from, name))) { set.call(this, moved(entry), get.call(this, entry)); remove.call(this, entry); }
    for (const entry of [...folders].filter((name) => inside(from, name))) { folders.add(moved(entry)); folders.delete(entry); }
    return this;
  };
  files.delete = function (file: string) {
    if (file === moving) { moving = null; return true; }
    refuse(callNow(), file);
    return remove.call(this, file);
  };
}

async function runAdmin(setting: AdminSetting, steps: AdminStep[]): Promise<unknown> {
  mock.timers.enable({ apis: ['setTimeout', 'Date'], now: START_MS });
  const platform = platformNow();
  const calls: unknown[] = [];
  const outcomes: unknown[] = [];
  const refused = new Set<string>();
  watchFiles(refused);
  const turns = answersInTurn<Method>();
  const hosts = (setting.hosts ?? []).map(row);
  const projects = (setting.projects ?? []).map(([id, host, folder]) => ({ id, name: `Project ${id}`, path: folder, github_url: null, default_agent: 'claude', default_model: null, default_effort: null, group_id: null, position: 0, remote: { hostId: host, path: '/home/dev/api' }, last_opened: '', created_at: '' }) as Project);
  const now = { live: false, lostRestore: false, failing: [] as string[] };
  /** A look at the database, which can fail. */
  const read = (name: string): void => { if (now.failing.includes(name)) throw new Error(`database is locked: ${name}`); };
  const change = (name: string, id: string, ...values: unknown[]): SshHost | undefined => { calls.push([name, id, ...values]); read(name); return hosts.find((host) => host.id === id); };
  const { report } = remoteHostReporter;
  remoteHostReporter.report = ((error: unknown, options: unknown) => { calls.push({ report: [describeError(error), options] }); }) as never;
  const status = new HostStatusBook();
  let made = hosts.length;
  const deps = {
    hosting: {
      hosts: {
        list: () => { read('list'); return hosts.filter((host) => host.removed_at === null).map((host) => ({ ...host })); },
        listRemoved: () => { read('listRemoved'); return hosts.filter((host) => host.removed_at !== null).map((host) => ({ ...host })); },
        getById: (id: string) => { read('getById'); const host = hosts.find((candidate) => candidate.id === id); return host && { ...host }; },
        create: ({ name, destination }: { name: string; destination: string }) => {
          calls.push(['create', name, destination]);
          read('create');
          const host = row({ id: hostId(++made), name, destination });
          hosts.push(host);
          return { ...host };
        },
        markRemoved: (id: string) => { Object.assign(change('markRemoved', id) ?? {}, { removed_at: '2026-01-02T00:00:00.000Z', key_path: null, key_created: false }); },
        restore: (id: string, name: string) => { const host = change('restore', id, name); if (!host || now.lostRestore) return undefined; return { ...Object.assign(host, { removed_at: null, name }) }; },
        setKey: (id: string, key_path: string | null, key_created: boolean) => { Object.assign(change('setKey', id, key_path, key_created) ?? {}, { key_path, key_created }); },
        rename: (id: string, name: string) => { Object.assign(change('rename', id, name) ?? {}, { name }); },
        setDestination: (id: string, destination: string) => { Object.assign(change('setDestination', id, destination) ?? {}, { destination }); },
        delete: (id: string) => { change('delete', id); hosts.splice(hosts.findIndex((host) => host.id === id), 1); },
      },
      hostService: {
        disconnect: (id: string) => { calls.push(['disconnect', id]); return turns.ask('disconnect', () => null); },
        hostInfo: (id: string) => { calls.push(['hostInfo', id]); return turns.ask('hostInfo', () => ({ home: '/home/dev', shellPath: '/bin/bash', shellName: 'bash' })); },
        programInfo: (id: string) => { calls.push(['programInfo', id]); return turns.ask('programInfo', () => ({ version: '0.53.0', startedAt: '2026-01-01T08:00:00.000Z', liveSessions: 3, installedVersions: ['0.52.0', '0.53.0'] })); },
        pathPresence: (id: string, paths: string[]) => { calls.push(['pathPresence', id, paths]); return turns.ask('pathPresence', () => paths.map(() => 'present')); },
        readFile: (id: string, file: string) => { calls.push(['readFile', id, file]); return turns.ask('readFile', () => ({ exists: false, content: null })); },
        writeFiles: (id: string, writes: Array<Record<string, unknown>>) => { calls.push(['writeFiles', id, writes.map(({ path, content, mode, expect, keepExistingMode }) => ({ path, content, mode, expect, keepExistingMode }))]); return turns.ask('writeFiles', () => ({ written: 1 })); },
        runCommand: (id: string, request: unknown) => { calls.push(['runCommand', id, request]); return turns.ask('runCommand', () => ({ code: 0, stdout: '', stderr: '', timedOut: false })); },
      },
      status,
      connectHost: async (id: string) => {
        calls.push(['connect', id]);
        status.set(id, 'connecting');
        const failed = await turns.ask('connect', () => null) as string | null;
        if (failed !== null) status.set(id, 'unreachable', failed);
      },
      expectFirstConnect: (id: string) => { calls.push(['expectFirstConnect', id]); },
      holdStarts: (id: string) => { calls.push(['hold', id]); return () => { calls.push(['release', id]); }; },
    },
    projects: { listOnHost: (id: string) => { read('listOnHost'); return projects.filter((project) => project.remote?.hostId === id); } },
    setup: {
      sshPath: 'ssh', sshKeygenPath: 'ssh-keygen', sshOptions: ['-F', 'x'], platform, configDirectory: place(platform, 'config'), temporaryDirectory: place(platform, 'tmp'), homeDirectory: place(platform, 'home'),
      run: async (program: string, args: string[], options?: { env?: NodeJS.ProcessEnv; timeout?: number }) => {
        const last = args.at(-1)!;
        const kind = last === 'true' ? 'prove' : last.includes('grep -vxF') ? 'takeOff' : kindOf(program, args);
        calls.push([kind, program, args, options?.timeout, envShown(options?.env)]);
        const usual = (): unknown => (kind === 'prove' || kind === 'takeOff' ? { code: 0, stdout: '', stderr: '' } : answerOf(kind, args, {}));
        return turns.ask(kind, usual);
      },
    },
    removeProject: async ({ id }: Project) => {
      calls.push(['removeProject', id]);
      await turns.ask('removeProject', () => null);
      return () => { calls.push(['removeFolder', id]); return turns.ask('removeFolder', () => null); };
    },
    suspendProjectSessions: ({ id }: Project) => { calls.push(['suspend', id]); return turns.ask('suspend', () => null); },
    hideProject: ({ id }: Project) => { calls.push(['hide', id]); read('hide'); },
    hasLiveSessions: () => { read('hasLiveSessions'); return now.live; },
    revealProjects: (id: string) => { calls.push(['reveal', id]); return turns.ask('reveal', () => null); },
    projectsChanged: () => { calls.push('projectsChanged'); },
    remoteProjectsRoot: place(platform, 'remote-projects'),
    newShellFolder: () => place(platform, 'remote-projects', 'new-shell'),
    appVersion: () => '0.54.0',
    removeHomeMirror: (id: string) => { calls.push(['mirror', id]); return turns.ask('mirror', () => null); },
    log: (line: string) => { calls.push({ log: line }); },
  };
  const admin = new SshHostAdmin(deps as unknown as SshHostAdminDeps);
  const methods: Record<string, (...args: never[]) => unknown> = {
    detect: (refresh?: boolean) => admin.detectClient(refresh === undefined ? undefined : { refresh }), list: () => admin.listHosts(), checkKey: (file: string) => admin.checkKeyFile(file), configHosts: () => admin.listConfigHosts(), probe: (destination: string) => admin.probeHostKey(destination),
    add: (input: never) => admin.addHost(input), update: (id: string, input: never) => admin.updateHost(id, input), reconnect: (id: string) => admin.reconnectHost(id), program: (id: string) => admin.hostProgram(id), probeChanged: (id: string) => admin.probeChangedHostKey(id),
    trustNew: (id: string, shown: string) => admin.trustNewHostKey(id, shown), remove: (id: string) => admin.removeHost(id), clear: (id: string) => admin.clearHostData(id), probeFolder: (id: string, folder: string) => admin.probeRemoteFolder(id, folder),
    listFolders: (id: string, folder: string) => admin.listDirectories(id, folder), prepare: (input: never) => admin.prepareRemoteProject(input), removeShell: (folder: string) => admin.removeShellFolder(folder),
  };
  try {
    return await inEnvironment({}, async () => {
      for (const step of steps) {
        switch (step.do) {
          case 'answer': case 'hold': case 'unhold': case 'free': turns.take(step); break;
          case 'call': {
            const { method, args = [] } = step;
            void outcomeOf((async () => methods[method](...args as never[]))()).then((outcome) => { outcomes.push([method, outcome]); });
            break;
          }
          case 'refuse': refused.add(`${step.call} ${keyOf(step.path)}`); break;
          case 'set': {
            const { do: _do, together: _together, ...named } = step;
            Object.assign(now, named);
            break;
          }
          case 'status': status.set(step.host, step.state, step.detail ?? null); break;
          case 'advance': for (let ms = 0; ms < step.ms; ms += TICK_MS) { mock.timers.tick(TICK_MS); await settle(); } break;
        }
        // Two lots: a deep chain of file calls takes more turns than one.
        if (!step.together) { await settle(); await settle(); }
      }
      return unnamed({ outcomes, calls, hosts });
    });
  } finally {
    status.dispose();
    remoteHostReporter.report = report;
    mock.timers.reset();
  }
}

const H1 = hostId(1);
const H2 = hostId(2);
const adminInputs = (platform: Platform): Array<[AdminSetting, AdminStep[]]> => {
  const keys = (id = H1, name = 'id_ed25519'): string => place(platform, 'config', 'ssh', id, name);
  const aside = (id = H1): string => place(platform, 'config', 'ssh', `${id}.previous`);
  const inAside = (name: string): string => `${aside()}${platform === 'linux' ? '/' : '\\'}${name}`;
  const known = place(platform, 'home', '.ssh', 'known_hosts');
  const chosen = place(platform, 'chosen-key');
  const shell = (name: string): string => place(platform, 'remote-projects', name);
  const call = (method: string, ...args: unknown[]): AdminStep => ({ do: 'call', method, args });
  const together = (step: AdminStep): AdminStep => ({ ...step, together: true });
  const answer = (method: Method, value: unknown): AdminStep => ({ do: 'answer', method, value });
  const fails = (method: Method, throws: string, code?: string): AdminStep => ({ do: 'answer', method, throws, ...(code ? { code } : {}) });
  const says = (code: number | null, stderr = '', stdout = ''): unknown => ({ code, stdout, stderr });
  const failing = (...names: string[]): AdminStep => ({ do: 'set', failing: names });
  const config = { method: 'config' };
  const keyFile = { method: 'key-file', keyFilePath: chosen };
  const createKey = { method: 'create-key', password: 'p@ss "word"' };
  const input = (more: object = {}): object => ({ name: 'Lab', destination: 'lab', signIn: config, expectedFingerprint: SHOWN, ...more });
  const add = (more: object = {}): AdminStep => call('add', input(more));
  const update = (more: object = {}, id = H1): AdminStep => call('update', id, { name: 'Lab', destination: 'lab', ...more });
  const lab: Partial<SshHost> = { id: H1 };
  const removed: Partial<SshHost> = { id: H1, removed_at: '2026-01-01T12:00:00.000Z' };
  const made: Partial<SshHost> = { id: H1, key_path: keys(), key_created: true };
  const oldPublic = 'ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIB kangentic\n';
  const madeFiles = { [keys()]: 'the old key', [`${keys()}.pub`]: oldPublic };
  const goodKey = { [chosen]: opensshKey('none') };
  const two: Array<[string, string, string]> = [['p1', H1, shell('shell-a')], ['p2', H1, shell('shell-b')], ['other', H2, shell('keep')]];
  const shells = { [shell('shell-a')]: 'a', [shell('shell-b')]: 'b', [shell('keep')]: 'kept' };
  const run = (value: object): AdminStep => answer('runCommand', { code: 0, stdout: '', stderr: '', timedOut: false, ...value });
  const remote = (path = '~/api', host = H1): object => ({ name: 'Api', path: '', remote: { hostId: host, path } });
  const presence = (...values: string[]): AdminStep => answer('pathPresence', values);
  const exclude = (content: string | null, exists = true): AdminStep => answer('readFile', { exists, content });
  return [
    // Adding a host.
    [{}, [add({ name: ' Lab box ', destination: 'dev@lab.example.test' }), call('list')]],
    [{ files: goodKey }, [add({ signIn: keyFile })]],
    [{ files: { [chosen]: 'hello' } }, [add({ signIn: keyFile })]],
    [{}, [add({ signIn: createKey })]],
    [{}, [add({ expectedFingerprint: 'SHA256:other' })]],
    [{}, [answer('install', says(255, 'Permission denied (password).')), add({ signIn: createKey })]],
    [{}, [answer('install', says(255, 'Permission denied (password).')), fails('takeOff', 'spawn ssh ETIMEDOUT'), add({ name: ' Lab ', signIn: createKey })]],
    [{}, [fails('make', 'spawn ssh-keygen ENOENT'), add({ signIn: createKey })]],
    [{}, [answer('connect', 'Kangentic does not include the program to install on a host.'), add()]],
    [{}, [add({ destination: 'dev@Lab' }), add({ name: 'Again', destination: 'dev@lab' }), add({ name: 'Other', destination: 'Dev@lab' }), call('list')]],
    [{}, [{ do: 'hold', method: 'probe' }, together(add()), add({ destination: 'LAB' }), { do: 'unhold', method: 'probe' }, add({ destination: 'dev@lab' }), { do: 'free' }, add()]],
    ...['', '  ', 'x'.repeat(61), 'x'.repeat(60), '\u{1f600}'.repeat(30), '\u{1f600}'.repeat(31)].map((name): [AdminSetting, AdminStep[]] => [{}, [add({ name })]]),
    ...['-oProxyCommand=calc', '', ' lab ', 'a b'].map((destination): [AdminSetting, AdminStep[]] => [{}, [add({ destination })]]),
    ...['list', 'listRemoved', 'create', 'setKey', 'delete', 'getById', 'listOnHost'].map((name): [AdminSetting, AdminStep[]] => [{}, [failing(name), add({ signIn: createKey }), failing(), add()]]),
    [{}, [failing('setKey', 'delete'), add()]],
    // The address of a removed host.
    [{ hosts: [removed], projects: two }, [add({ name: 'Build server' }), call('list')]],
    [{ hosts: [removed], projects: two }, [{ do: 'hold', method: 'connect' }, add({ destination: 'LAB' }), { do: 'free' }]],
    [{ hosts: [removed] }, [fails('reveal', 'no database'), add()]],
    [{ hosts: [removed] }, [answer('install', says(255, 'Permission denied (password).')), add({ signIn: createKey })]],
    [{ hosts: [removed] }, [{ do: 'set', lostRestore: true }, add()]],
    [{ hosts: [removed] }, [{ do: 'set', lostRestore: true }, answer('install', says(255, 'no')), add({ signIn: createKey })]],
    [{ hosts: [removed] }, [add({ destination: 'lab2' })]],
    [{ hosts: [removed] }, [failing('markRemoved'), answer('install', says(255, 'no')), add({ signIn: createKey })]],
    [{ hosts: [removed] }, [failing('restore'), add()]],
    // Changing one.
    [{ hosts: [lab], projects: two }, [update({ name: ' New ' }), update({ name: '' }), update({ destination: ' LAB ' }), update({}, H2)]],
    [{ hosts: [removed] }, [update()]],
    [{ hosts: [lab, { id: H2, name: 'Two', destination: 'two' }] }, [update({ destination: 'TWO', expectedFingerprint: SHOWN }), update({ destination: 'two' }, H2)]],
    [{ hosts: [lab, { ...removed, id: H2, destination: 'two' }] }, [update({ destination: 'Two', expectedFingerprint: SHOWN })]],
    [{ hosts: [lab] }, [{ do: 'hold', method: 'probe' }, together(add({ destination: 'two' })), update({ destination: 'two', expectedFingerprint: SHOWN }), { do: 'unhold', method: 'probe' }, { do: 'free' }]],
    [{ hosts: [lab] }, [{ do: 'hold', method: 'probe' }, update({ destination: 'two', expectedFingerprint: SHOWN }), add({ destination: 'two' }), { do: 'unhold', method: 'probe' }, { do: 'free' }, add({ destination: 'two' })]],
    [{ hosts: [lab] }, [update({ destination: 'two' }), update({ destination: 'two', expectedFingerprint: '' }), update({ destination: '-x', expectedFingerprint: SHOWN }), update({ destination: 'two', expectedFingerprint: 'SHA256:other' })]],
    [{ hosts: [made], files: madeFiles }, [update({ destination: 'two', expectedFingerprint: SHOWN })]],
    [{ hosts: [lab] }, [{ do: 'set', live: true }, update({ destination: 'two', expectedFingerprint: SHOWN }), update({ signIn: config }), update({ name: 'Free' })]],
    [{ hosts: [lab] }, [update({ name: 'Two', destination: ' dev@two ', expectedFingerprint: SHOWN }), call('list')]],
    [{ hosts: [lab] }, [fails('disconnect', 'no such link'), update({ destination: 'two', expectedFingerprint: SHOWN })]],
    [{ hosts: [made], files: madeFiles }, [update({ signIn: config })]],
    [{ hosts: [made], files: madeFiles }, [update({ signIn: createKey })]],
    [{ hosts: [made], files: { ...madeFiles, ...goodKey } }, [update({ name: 'Two', destination: 'two', expectedFingerprint: SHOWN, signIn: keyFile })]],
    [{ hosts: [made], files: madeFiles }, [fails('takeOff', 'spawn ssh ETIMEDOUT'), update({ signIn: config })]],
    [{ hosts: [{ ...made, key_path: null }], files: madeFiles }, [update({ signIn: config })]],
    [{ hosts: [{ ...made, key_created: false }], files: madeFiles }, [update({ signIn: config })]],
    [{ hosts: [made] }, [update({ signIn: config })]],
    ...[says(255, ' Permission denied (publickey).\n', 'x'), says(1, '', ' on the output '), says(1, ' ', 'x'), says(null)].map((told): [AdminSetting, AdminStep[]] => [{ hosts: [made], files: madeFiles }, [answer('prove', told), update({ signIn: createKey })]]),
    [{ hosts: [lab] }, [answer('prove', says(255, 'no')), update({ signIn: createKey })]],
    [{ hosts: [lab] }, [answer('prove', says(255, 'no')), update({ destination: 'two', expectedFingerprint: SHOWN })]],
    [{ hosts: [made], files: madeFiles }, [answer('prove', says(255, 'no')), update({ destination: 'two', expectedFingerprint: SHOWN, signIn: createKey })]],
    [{ hosts: [made], files: madeFiles }, [fails('prove', 'spawn ssh ENOENT'), update({ signIn: config })]],
    [{ hosts: [made], files: madeFiles }, [answer('install', says(255, 'Permission denied (password).')), update({ signIn: createKey })]],
    [{ hosts: [made], files: { ...madeFiles, [chosen]: 'hello' } }, [update({ signIn: keyFile })]],
    [{ hosts: [made], files: madeFiles }, [{ do: 'refuse', call: 'rename', path: aside() }, answer('install', says(255, 'Permission denied (password).')), update({ signIn: createKey })]],
    [{ hosts: [made], files: madeFiles }, [{ do: 'refuse', call: 'rename', path: aside() }, answer('prove', says(255, 'Permission denied (publickey).')), update({ signIn: config })]],
    [{ hosts: [made], files: madeFiles }, [{ do: 'refuse', call: 'rename', path: place(platform, 'config', 'ssh', H1) }, update({ signIn: config })]],
    [{ hosts: [made], files: madeFiles }, [{ do: 'refuse', call: 'rm', path: aside() }, update({ signIn: config })]],
    [{ hosts: [made], files: madeFiles }, [failing('setKey'), update({ signIn: config })]],
    [{ hosts: [made], files: madeFiles }, [failing('setDestination'), update({ signIn: config })]],
    [{ hosts: [made], files: madeFiles }, [failing('hasLiveSessions'), update({ signIn: config })]],
    // A change a crash cut short.
    [{ hosts: [lab], files: { [inAside('id_ed25519')]: 'left', ...madeFiles } }, [update({ signIn: config })]],
    [{ hosts: [made], files: { [inAside('id_ed25519')]: 'left', ...madeFiles } }, [update({ signIn: config })]],
    [{ hosts: [made], files: { [inAside('id_ed25519')]: 'left', [inAside('id_ed25519.pub')]: oldPublic, [keys(H1, 'id_imported')]: 'half' } }, [update({ signIn: config })]],
    [{ hosts: [made], files: { [inAside('id_ed25519')]: 'left', ...madeFiles } }, [{ do: 'refuse', call: 'access', path: aside() }, update({ signIn: config })]],
    [{ hosts: [made], files: { [inAside('id_ed25519')]: 'left', ...madeFiles } }, [{ do: 'refuse', call: 'access', path: keys() }, update({ signIn: config })]],
    // Its connection, program and key.
    [{ hosts: [lab, { ...removed, id: H2 }] }, [call('reconnect', H1), call('reconnect', H2), call('reconnect', 'none'), answer('connect', 'no route'), call('reconnect', H1)]],
    [{ hosts: [lab] }, [call('program', H1), answer('programInfo', { version: null, startedAt: '', liveSessions: 0, installedVersions: [] }), call('program', H1), fails('programInfo', 'The link is down.'), call('program', H1), call('program', H2)]],
    [{ hosts: [lab], files: { [known]: `lab.example.test ssh-ed25519 ${OLD_KEY}\n` } }, [call('probe', 'lab'), call('probe', '-x'), call('probeChanged', H1), call('trustNew', H1, 'SHA256:other'), call('trustNew', H1, SHOWN), call('probeChanged', H1), call('probeChanged', H2), call('trustNew', H2, SHOWN)]],
    [{ hosts: [lab] }, [call('probeChanged', H1), answer('config', says(255, 'bad address')), call('probeChanged', H1)]],
    // Removing one.
    [{ hosts: [lab], projects: two }, [{ do: 'status', host: H1, state: 'connected' }, call('remove', H1), call('list'), call('reconnect', H1), call('clear', H1), call('remove', H1)]],
    [{ hosts: [made], files: madeFiles, projects: two }, [call('remove', H1)]],
    [{ hosts: [made], files: madeFiles, projects: two }, [fails('takeOff', 'spawn ssh ETIMEDOUT'), fails('disconnect', 'no such link'), call('remove', H1)]],
    [{ hosts: [made], files: { [keys()]: 'no public half' } }, [call('remove', H1)]],
    [{ hosts: [made], files: { [`${keys()}.pub`]: 'no key at all' } }, [call('remove', H1)]],
    [{ hosts: [made], files: madeFiles, projects: two }, [answer('suspend', null), fails('suspend', 'the pty host did not answer'), call('remove', H1)]],
    ...['markRemoved', 'hide', 'listOnHost'].map((name): [AdminSetting, AdminStep[]] => [{ hosts: [lab], projects: two }, [failing(name), call('remove', H1)]]),
    // Clearing its data.
    [{ hosts: [lab], projects: two, files: shells }, [call('clear', H1), call('clear', H2)]],
    [{ hosts: [lab], projects: two, files: shells }, [{ do: 'hold', method: 'removeFolder' }, call('clear', H1), { do: 'answer', method: 'removeFolder', value: { path: `${shell('shell-a')}/.kangentic`, reported: true } }, { do: 'free' }, { do: 'free' }]],
    [{ hosts: [lab], projects: two, files: shells }, [fails('removeProject', 'database is locked'), call('clear', H1), call('clear', H1)]],
    [{ hosts: [lab], projects: two, files: shells }, [fails('removeProject', 'first', 'SQLITE_BUSY'), fails('removeProject', 'second'), call('clear', H1)]],
    [{ hosts: [lab], projects: two, files: shells }, [fails('removeProject', 'database is locked'), answer('removeFolder', { path: 'left', reported: false }), call('clear', H1)]],
    [{ hosts: [lab], projects: two, files: shells }, [fails('mirror', 'EBUSY'), call('clear', H1)]],
    [{ hosts: [lab], projects: two, files: shells }, [fails('removeFolder', 'it broke'), call('clear', H1)]],
    [{ hosts: [lab], projects: two, files: shells }, [{ do: 'refuse', call: 'unlink', path: shell('shell-a') }, call('clear', H1), { do: 'advance', ms: 31_000 }]],
    [{ hosts: [lab], projects: [['bad', H1, place(platform, 'precious')], ['root', H1, place(platform, 'remote-projects')], ['beside', H1, place(platform, 'remote-projects-2')]], files: { [place(platform, 'precious')]: 'keep', [place(platform, 'remote-projects-2')]: 'keep', ...shells } }, [call('clear', H1), call('removeShell', shell('shell-b')), call('removeShell', `${shell('shell-b')}/../../precious`)]],
    // The app's own list, the user's config, and the client.
    [{ hosts: [lab, { id: H2, name: 'Two', destination: 'two' }, { ...removed, id: hostId(3) }], projects: two }, [call('list'), { do: 'status', host: H1, state: 'connected' }, { do: 'status', host: H2, state: 'unreachable', detail: 'no route' }, call('list'), failing('list'), call('list'), failing('listOnHost'), call('list')]],
    [{ files: { [place(platform, 'home', '.ssh', 'config')]: 'Host lab\n  HostName lab.example.test\n  User dev\n', ...goodKey } }, [call('configHosts'), call('checkKey', chosen), call('checkKey', known)]],
    [{}, [together(call('detect')), together(call('detect', true)), call('detect', false), answer('version', says(0, 'OpenSSH_10.0p2')), call('detect'), call('detect', true), call('detect')]],
    [{}, [fails('version', 'spawn ssh ENOENT'), call('detect'), call('detect'), together(call('detect', true)), call('detect', true), call('detect', true)]],
    // The folders on a host.
    [{ hosts: [lab] }, [call('probeFolder', H1, '~/api/'), presence('present', 'absent'), call('probeFolder', H1, '~'), presence('absent', 'absent'), call('probeFolder', H1, '/home/dev/none'), presence(), call('probeFolder', H1, '~/x'), call('probeFolder', H1, '/etc'), call('probeFolder', H1, '/home/device'), call('probeFolder', H1, ''), call('probeFolder', H2, '~')]],
    [{ hosts: [lab] }, [fails('pathPresence', 'ENOTDIR: not a directory, access', 'ENOTDIR'), call('probeFolder', H1, '~/file'), fails('pathPresence', 'The link is down.'), call('probeFolder', H1, '~/api'), fails('hostInfo', 'The link is down.'), call('probeFolder', H1, '~/api')]],
    ...['/', '/home/dev/', '/home//dev'].map((home): [AdminSetting, AdminStep[]] => [{ hosts: [lab] }, ['~', '/', '/etc', '/home/dev', '/home/dev/api'].flatMap((folder) => [answer('hostInfo', { home, shellPath: '', shellName: '' }), call('probeFolder', H1, folder)])]),
    [{ hosts: [lab] }, [run({ stdout: 'd\tnotes\ng\tapi\nd\tCode\nnoise without a tab\n' }), call('listFolders', H1, '~/'), call('listFolders', H1, '~/a"; rm -rf ~; "'), run({ stdout: 'kangentic-missing\n' }), call('listFolders', H1, '~/nope/'), run({ stdout: 'kangentic-denied\n' }), call('listFolders', H1, '~/private'), call('listFolders', H1, '/etc'), call('listFolders', H1, '..'), call('listFolders', H2, '~')]],
    [{ hosts: [lab] }, [run({ code: null, timedOut: true }), run({ code: null, error: 'spawn sh ENOENT' }), run({ error: '' }), run({ code: 2, stderr: ' sh: bad\nmore\n', stdout: 'x' }), run({ code: 2, stdout: '\n on the output' }), run({ code: 3, stderr: ' ' }), run({ code: null }), fails('runCommand', 'The link to the host is down.', 'EPIPE'), ...Array.from({ length: 8 }, () => call('listFolders', H1, '~'))]],
    // A project on a host.
    [{ hosts: [lab] }, [call('prepare', { name: 'Api', path: '' }), call('prepare', { name: 'Api', path: '', remote: null }), call('prepare', remote('~/api', H2)), call('prepare', { ...remote(), default_agent: 'claude' })]],
    [{ hosts: [lab] }, [presence('absent', 'absent'), call('prepare', remote()), presence('present', 'absent'), call('prepare', remote()), presence('present', 'present'), presence('absent'), call('prepare', remote()), presence('present', 'present'), fails('pathPresence', 'ENOTDIR: not a directory', 'ENOTDIR'), call('prepare', remote()), presence('present', 'present'), fails('pathPresence', 'The link is down.'), call('prepare', remote())]],
    [{ hosts: [lab] }, ['# git\n*.log', '# git\n', '', 'a\r\n .kangentic/ \r\nb', '.kangentic', '.kangentic/x', '\\.kangentic'].flatMap((text) => [exclude(text), call('prepare', remote())]).concat([exclude(null), call('prepare', remote()), exclude('', false), call('prepare', remote())])],
    [{ hosts: [lab] }, [fails('readFile', 'no'), call('prepare', remote()), fails('writeFiles', 'read-only file system'), call('prepare', remote())]],
  ];
};

const wordInputs: unknown[][] = [
  ...['/home/dev/api', ' ~/api/ ', '~', '~/', '~//a//b///', '/', '//', '///a', '', '  ', 'api', '~dev/api', '~dev', './a', '/a/../b', '/a/..', '/..a/b..', '~/..', '/a\tb', '/a\u001fb', '/a\u007fb', '/a\u00a0', '/a\u2028/', '/a\u2028//', '/a b/', '/\u2028/', '\\a'].map((folder) => ['resolve', folder, '/home/dev']),
  ['resolve', '~/x', '/'], ['resolve', '~', '/home/dev/'], ['resolve', '~/x', ''], ['resolve', '~', 'home'],
  ...['', 'kangentic-missing', 'kangentic-missing\r\nd\ta', 'kangentic-denied\n', 'x\nkangentic-denied', 'd\ta\r\ng\tb\r\n', 'd\t\nd\t \nD\ta\ndd\ta\n d\ta\nd a', 'd\ta\tb\nd\t\ta', 'd\ta\rb\nd\ta\u2028b\nd\ta\u2029\nd\tok\r\r', 'd\tb\nd\tB\nd\ta\ng\tA\nd\t_x\nd\t.git\nd\tfile10\nd\tfile2\nd\t\u00e9\nd\te\nd\tf\nd\t\u00c9\nd\tZ', 'd\tsame\ng\tsame', Array.from({ length: 300 }, (_, index) => `d\tf${index}`).join('\n'), Array.from({ length: 301 }, (_, index) => `g\tf${index}`).join('\n')].map((output) => ['parse', '/home/dev', output]),
];

export const hostAdmin = {
  'host-folders': { call: (name: string, first: string, second: string): unknown => (name === 'resolve' ? resolveHostFolder(first, second) : parseDirectoryListing(first, second)), inputs: wordInputs },
  ...onEach('host-admin', (platform) => ({ call: runAdmin, inputs: adminInputs(platform), files: (setting: AdminSetting) => setting.files ?? {}, platform })),
};