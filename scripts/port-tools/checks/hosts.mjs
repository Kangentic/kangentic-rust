/**
 * Projects on a host over SSH: adding the host, the program on it, a project, a task whose agent runs there, git, the
 * tools for agents, a connection that is cut, a quit and a new start, a host with another key, and removing it.
 *
 * The container is its own host. The app has a home folder of its own, and what signs in over SSH has `/home/dev`, so a
 * folder or a variable of "this computer" that reaches the host shows.
 *
 * It plays three times: the original, the port with its own program on the host, and the port with the one of 0.74.0
 * there, which a user who moves over already has.
 */
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { openSshServer, SSH_PASSWORD } from '../../port-box/sshd.mjs';
import { sleep } from '../../port-bench/cdp.mjs';
import { packHostProgram } from '../../port-host-asset.mjs';
import { aroundMock, foldersOf, git, makeHome, makeProject, openOnce, openProject, portProgram, startProgram } from '../program.mjs';
import { until } from '../relay.mjs';
import { calm, contentOf, report, reportEnds, reportLeft, stored } from '../stored.mjs';
import { findToolServer, forgetToolServer, openToolServer } from '../tool-server.mjs';

const HOST_HOME = '/home/dev';
const HOST_PROJECT = path.join(HOST_HOME, 'work', 'Far');
const HOST_STARTS = path.join(HOST_HOME, 'agent-starts.jsonl');
/** What one program leaves on the host, which the next one must not find. */
const LEFT_ON_HOST = ['.ssh', '.kangentic', '.claude', '.claude.json', '.local', 'work', 'agent-starts.jsonl'];

const PROGRAM_FILES = 'files of the program';
/** The play of the port with its own program on the host. */
const OWN = 'port with its own program there';
/** Where the port looks for the programs of hosts first. Without it, it takes the one of 0.74.0 from the checkout. */
const OWN_PROGRAM = path.join(path.dirname(portProgram()), 'host');

/** Packs it without what a debugger reads, as a release has it. Gives its size and what it asks of a host. */
function packOwnProgram(work) {
  const program = path.join(work, 'kangentic-host');
  const run = (name, ...words) => {
    const { status, stdout, stderr, error } = spawnSync(name, words, { encoding: 'utf8' });
    if (status !== 0) throw new Error(`${name}: ${error?.message ?? stderr}`);
    return stdout;
  };
  run('strip', '-o', program, path.join(path.dirname(portProgram()), 'kangentic-host'));
  const { size } = packHostProgram({ program, folder: OWN_PROGRAM, arch: process.arch });
  const libraries = run('ldd', program).trim().split('\n').map((line) => line.trim().split(' ')[0]);
  return `${(size / 1e6).toFixed(1)} MB packed, from a debug build. It loads ${libraries.join(', ')}`;
}

/** What was played, without the files that only Node or the script of 0.74.0 bring along. The two that the app starts stay. */
function withoutInsides({ said, host, ...rest }) {
  const isShown = (name) => !/\/(node|app)\//.test(name) || /\/(node\/bin\/node|app\/host\.js)$/.test(name);
  const files = (names) => names?.filter(isShown);
  return { ...rest, said: { ...said, [PROGRAM_FILES]: files(said[PROGRAM_FILES]) }, host: files(host) };
}

/** Ends the program of the host with its agents, and takes away all that is there. */
function emptyHost() {
  spawnSync('pkill', ['-KILL', '-f', `${HOST_HOME}/.kangentic/host`]);
  spawnSync('pkill', ['-KILL', '-f', path.join(HOST_HOME, '.local', 'bin', 'claude')]);
  for (const name of LEFT_ON_HOST) fs.rmSync(path.join(HOST_HOME, name), { recursive: true, force: true });
}

/** A repository and an agent on the host. The agent writes down where and with what it was started. */
function furnishHost() {
  const program = path.join(HOST_HOME, '.local', 'bin', 'claude');
  fs.mkdirSync(path.dirname(program), { recursive: true });
  fs.writeFileSync(program, `#!${process.execPath}
${aroundMock(`process.env.MOCK_CLAUDE_TUI_REPAINT = '1';
if (!process.argv.includes('--version')) {
  require('node:fs').appendFileSync(${JSON.stringify(HOST_STARTS)}, JSON.stringify({ pid: process.pid, folder: process.cwd(), words: process.argv.slice(2), environment: process.env }) + '\\n');
  // A turn, told by the hooks of the settings it was started with, as the real one tells it.
  const settings = process.argv[process.argv.indexOf('--settings') + 1];
  const tell = (name) => {
    const { hooks } = JSON.parse(require('node:fs').readFileSync(settings, 'utf8'));
    const input = JSON.stringify({ hook_event_name: name, session_id: 'mock', cwd: process.cwd(), prompt: 'mock turn' });
    for (const { hooks: all } of hooks[name] ?? []) for (const { command } of all) require('node:child_process').spawnSync('sh', ['-c', command], { input });
  };
  const turn = (wait) => later(() => { tell('UserPromptSubmit'); later(() => tell('Stop'), 200); }, wait);
  // One for the prompt it was started with. After that Enter starts one, and pasted text does not, as with the real one:
  // a second turn beside the Enter decides by milliseconds whether a program sees its message taken, or presses Enter again.
  const first = turn(1500);
  process.stdin.on('data', (told) => { clearTimeout(first); if (/[\\r\\n]$/.test(told)) turn(0); });
}`)}`, { mode: 0o755 });
  // The host's own sign-in shell has to find it.
  for (const name of ['.profile', '.bash_profile']) fs.writeFileSync(path.join(HOST_HOME, name), 'export PATH="$HOME/.local/bin:$PATH"\nexport ONLY_ON_HOST=yes\n');
  fs.mkdirSync(path.join(HOST_PROJECT, 'src'), { recursive: true });
  fs.writeFileSync(path.join(HOST_PROJECT, 'README.md'), '# Far\n');
  fs.writeFileSync(path.join(HOST_PROJECT, 'src', 'main.ts'), 'export const far = 1;\n');
  git(HOST_PROJECT, 'init', '-q', '-b', 'main');
  git(HOST_PROJECT, 'config', 'user.name', 'compare');
  git(HOST_PROJECT, 'config', 'user.email', 'compare@example.invalid');
  git(HOST_PROJECT, 'add', '.');
  git(HOST_PROJECT, 'commit', '-q', '-m', 'start');
}

/** Takes out what each run makes anew: keys, commits, the end of a branch's name and the short id of a project. */
function settled(value) {
  const text = JSON.stringify(value)
    .replace(/-----BEGIN OPENSSH PRIVATE KEY-----.*?-----END OPENSSH PRIVATE KEY-----/g, '<private key>')
    .replace(/ssh-ed25519 [\w+/=]+/g, 'ssh-ed25519 <key>')
    .replace(/SHA256:[\w+/]{43}/g, 'SHA256:<fingerprint>')
    .replace(/works-afar-[0-9a-f]{8}\b/g, 'works-afar-<id>')
    .replace(/Project: Far \([0-9a-f]{8}\)/g, 'Project: Far (<id>)')
    .replace(/\b[0-9a-f]{40}\b/g, '<commit>')
    .replace(/"hash":"[0-9a-f]{7}"/g, '"hash":"<commit>"');
  return calm(JSON.parse(text));
}

const DEBUG_FILE = /^debug\/(.*)\.json$/;

/** The debug files by whose they are and when, because each is named by an id of its run. */
function byAgent({ files, ...left }, taskSession) {
  const ofAgents = { 'the agent of the task': [], 'the Design agent': [] };
  const others = {};
  const byTime = ([, one], [, other]) => (one?.lastSignalAt ?? 0) - (other?.lastSignalAt ?? 0);
  for (const [name, content] of Object.entries(files)) if (!DEBUG_FILE.test(name)) others[name] = content;
  for (const [name, state] of Object.entries(files).filter(([one]) => DEBUG_FILE.test(one)).sort(byTime)) {
    const whose = DEBUG_FILE.exec(name)[1] === taskSession ? 'the agent of the task' : 'the Design agent';
    ofAgents[whose].push(state);
  }
  return { ...left, files: others, debug: ofAgents };
}

/** What set each change off, and how many milliseconds after the one before. */
function timesOf({ files }, taskSession) {
  return Object.entries(files).filter(([name]) => DEBUG_FILE.test(name)).map(([name, { recentTransitions }]) => {
    const steps = recentTransitions.map(({ trigger, ts }, index) => `${trigger} +${index ? ts - recentTransitions[index - 1].ts : 0}`);
    return `${DEBUG_FILE.exec(name)[1] === taskSession ? 'task' : 'design'}: ${steps.join(', ') || 'nothing'}`;
  }).sort().join(' | ');
}

/** Only whole lines, because an agent may be writing its own right now. */
const agentStarts = () => (fs.existsSync(HOST_STARTS) ? fs.readFileSync(HOST_STARTS, 'utf8').split('\n').slice(0, -1).map((line) => JSON.parse(line)) : []);
const isAlive = (pid) => {
  try {
    process.kill(pid, 0);
    return true;
  } catch {
    return false;
  }
};

/** All files below a folder of the host, by name. */
function filesOnHost(folder) {
  const found = [];
  const walk = (at) => {
    if (!fs.existsSync(at)) return;
    for (const entry of fs.readdirSync(at, { withFileTypes: true })) {
      if (entry.name === '.git') continue;
      const full = path.join(at, entry.name);
      if (entry.isDirectory()) walk(full);
      else found.push(path.relative(folder, full));
    }
  };
  walk(folder);
  return found.sort();
}

/** What the files of a host hold, but for the logs, the program itself and the list that the agent there writes for this script. */
function contentsOnHost() {
  const isOurs = (name) => !/^\.kangentic\/host\/|\.log$|^agent-starts\.jsonl$|node_modules\//.test(name);
  return Object.fromEntries(filesOnHost(HOST_HOME).filter(isOurs).map((name) => [name, contentOf(path.basename(name), fs.readFileSync(path.join(HOST_HOME, name)))]));
}

/** What the server and the program on the host wrote down, for a run that stopped. */
function logsOfHost(server) {
  const kept = [server.log, ...filesOnHost(path.join(HOST_HOME, '.kangentic')).filter((name) => name.endsWith('.log')).map((name) => path.join(HOST_HOME, '.kangentic', name))];
  return kept.map((file) => `${file}:\n${fs.readFileSync(file, 'utf8').slice(-1500)}`).join('\n');
}

async function play(kind, { home, folder, server, say }) {
  const said = {};
  let program;
  let taskSession;
  const ask = (group, method, ...given) => program.page.evaluate(
    ([name, call, values]) => Promise.resolve(window.electronAPI[name][call](...values)).then((value) => ({ value: value ?? null }), (error) => ({ refused: error.message })),
    [group, method, given],
  );
  const host = async () => (await ask('ssh', 'listHosts')).value[0];
  const inState = (state, wait = 60_000) => until(`the host as ${state}`, async () => (await host())?.state === state, wait);
  const open = async () => {
    forgetToolServer(folder);
    program = await startProgram(kind, home);
  };
  try {
    await open();
    said['the ssh program'] = await ask('ssh', 'detectClient');
    said['no host yet'] = await ask('ssh', 'listHosts');
    const { value: key } = await ask('ssh', 'probeHostKey', server.address);
    said['the key of the host'] = { type: key.keyType, port: key.port, hostname: key.hostname, form: /^SHA256:[\w+/]{43}$/.test(key.fingerprint) };
    const input = { name: 'Far away', destination: server.address, expectedFingerprint: key.fingerprint, signIn: { method: 'create-key', password: SSH_PASSWORD } };
    said['an address that is an option'] = await ask('ssh', 'probeHostKey', '-oProxyCommand=true');
    said['nobody there'] = await ask('ssh', 'probeHostKey', 'ssh://dev@127.0.0.1:9');
    said['another key than the one shown'] = await ask('ssh', 'addHost', { ...input, expectedFingerprint: `SHA256:${'A'.repeat(43)}` });
    said['a wrong password'] = await ask('ssh', 'addHost', { ...input, signIn: { method: 'create-key', password: 'wrong' } });
    said['my own setup, which has no key there'] = await ask('ssh', 'addHost', { ...input, signIn: { method: 'config' } });
    said['a key file that is not there'] = await ask('ssh', 'checkKeyFile', path.join(folder, 'no-key'));
    // A host that nobody can sign in to stays, so that a person can mend its sign-in.
    await inState('unreachable');
    said['the host nobody can sign in to'] = { ...await host(), since: null };
    said['the host nobody can sign in to, removed'] = await ask('ssh', 'removeHost', (await host()).host.id);
    said['no host again'] = await ask('ssh', 'listHosts');
    said['added'] = await ask('ssh', 'addHost', input);
    await inState('connected');
    const { host: { id: hostId } } = await host();
    said['added twice'] = await ask('ssh', 'addHost', input);
    said['the program on the host'] = await ask('ssh', 'hostProgram', hostId);
    said['folders'] = await ask('ssh', 'listDirectories', hostId, '~/');
    said['folders outside of the home'] = await ask('ssh', 'listDirectories', hostId, '/etc');
    said['folders that are not there'] = await ask('ssh', 'listDirectories', hostId, '~/nothing');
    said['a folder'] = await ask('ssh', 'probeRemoteFolder', hostId, HOST_PROJECT);
    said['a folder outside of the home'] = await ask('ssh', 'probeRemoteFolder', hostId, '/etc');
    said[PROGRAM_FILES] = filesOnHost(path.join(HOST_HOME, '.kangentic', 'host')).filter((name) => !name.includes('node_modules/') && !name.startsWith('run/'));

    const { value: far } = await ask('projects', 'create', { name: 'Far', path: '', remote: { hostId, path: HOST_PROJECT } });
    said['the project'] = far;
    said['the project, twice'] = await ask('projects', 'create', { name: 'Far again', path: '', remote: { hostId, path: HOST_PROJECT } });
    await ask('projects', 'open', far.id);
    said['the columns'] = await ask('swimlanes', 'list', far.id);
    said['the agents there'] = (await ask('agents', 'list', true, far.path)).value?.map(({ name, found, version, path: where, status, detail }) => ({ name, found, version, where, status, detail }));
    said['the branches'] = await ask('git', 'listBranches', far.id);
    said['is it a repository'] = await ask('projects', 'probePath', far.path);

    const lanes = (await ask('swimlanes', 'list', far.id)).value;
    const lane = (name) => lanes.find((one) => one.name === name).id;
    const { value: task } = await ask('tasks', 'create', { title: 'Works afar', description: 'Look at `src/main.ts`.', swimlane_id: lane('To Do'), useWorktree: true, pendingAttachments: [{ filename: 'plan.txt', media_type: 'text/plain', data: Buffer.from('the plan\n').toString('base64') }], auto_command: 'The project is {{projectPath}}, the work goes to {{worktreePath}}, and with it came {{attachments}}' }, far.id);
    said['moved'] = await ask('tasks', 'move', { taskId: task.id, targetSwimlaneId: lane('Executing') }, far.id);
    const [agent] = await until('the agent on the host', () => agentStarts().length > 0 && agentStarts(), 60_000);
    const { USER, LOGNAME, SSH_CONNECTION, SSH_CLIENT, ...variables } = agent.environment;
    said['how the agent started'] = { folder: agent.folder, words: agent.words, variables, user: [USER, LOGNAME], tellsOfSsh: [SSH_CONNECTION !== undefined, SSH_CLIENT !== undefined] };
    const mine = async () => (await ask('sessions', 'list')).value.filter(({ taskId }) => taskId === task.id);
    await until('a running session', async () => (await mine()).some(({ status }) => status === 'running'));
    said['the session'] = await mine();
    const [{ id: sessionId }] = await mine();
    taskSession = sessionId;
    await until('the first words of the agent', async () => /MOCK_CLAUDE/.test((await ask('sessions', 'getScrollback', sessionId)).value ?? ''), 30_000);
    const activity = async () => Object.values((await ask('sessions', 'getActivity', far.id)).value ?? {});
    await until('the end of its first turn', async () => (await activity()).includes('idle'), 20_000);
    said['its conversation'] = await ask('transcripts', 'listSessions', task.id, far.id);
    said['its activity'] = await activity();

    // Git answers for the folder on the host.
    const there = agent.folder;
    fs.writeFileSync(path.join(there, 'src', 'main.ts'), 'export const far = 2;\n');
    fs.writeFileSync(path.join(there, 'new é.txt'), 'new\n');
    const row = (await ask('tasks', 'list')).value.find(({ id }) => id === task.id);
    const checkout = { worktreePath: row.worktree_path, projectPath: far.path, baseBranch: 'main' };
    said['the task with its folder'] = row;
    said['the changed files'] = await ask('git', 'diffFiles', checkout);
    said['a changed file'] = await ask('git', 'fileContent', { ...checkout, filePath: 'src/main.ts', status: 'M' });
    said['its branch'] = await ask('git', 'branchSummary', checkout);
    said['its open work'] = await ask('git', 'checkPendingChanges', { checkPath: row.worktree_path, taskId: task.id, projectId: far.id });
    said['a commit'] = await ask('git', 'commit', { kind: 'task', taskId: task.id }, { message: 'from here', pushAfter: false }, far.id);
    said['the last commit there'] = git(there, 'log', '-1', '--format=%an %s');

    // The tools tell of the host, asked from a project of this computer.
    let tools;
    // Only the agent of a task may ask the Design agent of that task.
    let ofTheAgent;
    const reachTools = async () => {
      await openProject(program, folder);
      const address = await findToolServer(folder);
      tools = openToolServer(address);
      ofTheAgent = openToolServer(address, sessionId);
    };
    await reachTools();
    for (const [name, words] of [['list_worktrees', {}], ['get_current_task', { taskId: '1' }], ['list_sessions', {}], ['reserve_dev_ports', { taskId: '1', count: 2 }], ['check_dev_ports', { ports: [2222, 9] }], ['get_transcript', { taskId: '1' }], ['get_shell_output', { taskId: '1' }], ['find_task', { displayId: 1 }], ['send_session_message', { taskId: '1', message: 'Go on' }]]) {
      said[`tool ${name}`] = await tools.call(`kangentic_${name}`, { ...words, project: 'Far' });
    }
    await ask('projects', 'open', far.id);

    // A long diff goes in the message, because a file of this computer is not there.
    const lines = Array.from({ length: 60 }, (_, at) => `+line ${at + 1} of a long change`).join('\n');
    said['a comment on a long diff'] = await ask('tasks', 'sendChangesComment', task.id, { file: 'src/main.ts', lines: '1-60', view: 'working', diff: lines, comment: 'Make it shorter.' }, far.id);
    await until('the comment at the agent', async () => /of a long change|changes\.txt/.test((await ask('sessions', 'getScrollback', sessionId)).value ?? ''), 30_000);
    const words = (await ask('sessions', 'getScrollback', sessionId)).value;
    said['the comment at the agent'] = { hasTheDiff: words.includes('of a long change'), namesAFile: words.includes('changes.txt') };
    await sleep(4_000);

    said['the files there, with an agent at work'] = contentsOnHost();

    // The network goes and comes back. The agent goes on.
    await server.cut();
    await until('the host as gone', async () => (await host()).state !== 'connected');
    said['cut: the host'] = { ...await host(), since: null };
    said['cut: the session'] = (await mine()).map(({ status, remoteLink }) => ({ status, remoteLink }));
    said['cut: git'] = await ask('git', 'diffFiles', checkout);
    said['cut: the agent'] = isAlive(agent.pid);
    await server.start();
    await ask('ssh', 'reconnectHost', hostId);
    await inState('connected');
    await until('the link of the session', async () => (await mine()).every(({ remoteLink }) => remoteLink !== 'reconnecting' && remoteLink !== 'connecting'));
    await ask('sessions', 'write', sessionId, 'after the cut\r');
    await until('an answer after the cut', async () => (await ask('sessions', 'getScrollback', sessionId)).value.includes('after the cut'), 30_000);
    // Its turn is over before the quit, so that both programs have read its end by then.
    await sleep(4_000);
    said['back: the agent is the same'] = isAlive(agent.pid) && agentStarts().length === 1;

    // The task's Design agent runs on the host too.
    const askDesigner = async (message, started) => {
      const answer = await ofTheAgent.call('kangentic_send_session_message', { taskId: '1', agent: 'design', message, project: 'Far' });
      await until(`start ${started} of an agent, after ${JSON.stringify(answer)},`, () => agentStarts().length >= started, 30_000);
      // Its first turn is over, and both programs have read its end.
      await sleep(4_000);
      return answer;
    };
    said['the Design agent'] = await askDesigner('Draw a page.', 2);
    const designer = agentStarts()[1];
    said['how the Design agent started'] = { folder: designer.folder, words: designer.words };

    // A quit leaves the agent running, and the next start takes it back.
    said['the quit'] = await program.close();
    await sleep(1_000);
    said['after the quit: the agent'] = isAlive(agent.pid);
    said['after the quit: the Design agent'] = isAlive(designer.pid);
    await open();
    await ask('projects', 'open', far.id);
    await inState('connected');
    await until('the session of before', async () => (await mine()).some(({ status }) => status === 'running'));
    said['the next start'] = { sessions: (await mine()).map(({ status, resuming }) => ({ status, resuming })), isSameSession: (await mine()).some(({ id }) => id === sessionId), isSameAgent: isAlive(agent.pid) && agentStarts().length === 2 };
    said['its words so far'] = (await ask('sessions', 'getScrollback', sessionId)).value?.includes('after the cut') ?? false;
    // Two may not share a conversation, so the Design agent of before ends when it is asked again.
    await reachTools();
    said['the Design agent, asked again'] = await askDesigner('Draw another one.', 3);
    const again = agentStarts()[2];
    said['the Design agent of before'] = { isAlive: isAlive(designer.pid), folder: again.folder, words: again.words };
    await ask('projects', 'open', far.id);

    // The host was set up again and has another key.
    await server.cut();
    server.newKey();
    await server.start();
    // The answer has the words of ssh. The link goes on dialing by itself, and each dial that ends puts its own reason over
    // them, so the host itself shows either.
    const refused = await ask('ssh', 'reconnectHost', hostId);
    said['another key: asked to connect'] = { ...refused, value: { ...refused.value, since: null } };
    const ofTheLink = 'the peer ended the connection';
    said['another key: the host'] = await until(ofTheLink, async () => {
      const now = await host();
      return now.detail === ofTheLink && { ...now, since: null };
    }, 40_000).catch((error) => error.message);
    const { value: changed } = await ask('ssh', 'probeChangedKey', hostId);
    said['another key: what is shown'] = { knewTheOldOne: changed.previousFingerprint === key.fingerprint, isAnother: changed.fingerprint !== key.fingerprint };
    said['another key: a wrong one'] = await ask('ssh', 'trustNewKey', hostId, key.fingerprint);
    const trusted = await ask('ssh', 'trustNewKey', hostId, changed.fingerprint);
    // Trusting it says connecting, and a link that dials again by itself meanwhile says reconnecting. Either can be the last.
    if (trusted.value?.state === 'reconnecting') trusted.value.state = 'connecting';
    said['another key: trusted'] = trusted;
    await inState('connected');
    said['another key: the agent'] = isAlive(agent.pid);

    said['another name'] = await ask('ssh', 'updateHost', hostId, { name: 'Farther', destination: server.address });
    said['another sign-in while an agent runs'] = await ask('ssh', 'updateHost', hostId, { name: 'Farther', destination: server.address, signIn: { method: 'config' } });

    // Done ends the agent, and asks before it throws away what is not committed.
    fs.writeFileSync(path.join(there, 'open.txt'), 'not committed\n');
    said['done, asked first'] = await ask('git', 'checkPendingChanges', { checkPath: row.worktree_path, taskId: task.id, projectId: far.id });
    said['done'] = await ask('tasks', 'move', { taskId: task.id, targetSwimlaneId: lane('Done') }, far.id);
    await until('the end of the agent', () => !isAlive(agent.pid), 30_000);
    await sleep(2_000);
    said['done: the agent and its folder'] = { agent: isAlive(agent.pid), designer: isAlive(again.pid), folder: fs.existsSync(there), branches: git(HOST_PROJECT, 'branch', '--format=%(refname:short)') };

    // Removing it hides the project, and the same address brings it back.
    said['removed'] = await ask('ssh', 'removeHost', hostId);
    said['removed: hosts and projects'] = [await ask('ssh', 'listHosts'), (await ask('projects', 'list')).value.map(({ name }) => name)];
    said['removed: its key'] = fs.readFileSync(path.join(HOST_HOME, '.ssh', 'authorized_keys'), 'utf8').trim().split('\n').filter(Boolean).length;
    const back = await ask('ssh', 'addHost', { ...input, expectedFingerprint: changed.fingerprint });
    // Its projects start once the host said what it still runs. The link that comes up asks that too, and whoever asks second
    // does not wait, so the answer can come before.
    if (back.value) back.value.host.reveal_pending = 'soon';
    said['added again'] = back;
    await inState('connected');
    said['added again: its projects may start'] = await until('the start of its projects', async () => (await host()).host.reveal_pending === false)
      .catch((error) => error.message);
    said['added again: projects'] = (await ask('projects', 'list')).value.map(({ name }) => name);
    said['cleared'] = await ask('ssh', 'clearHostData', hostId);
    said['cleared: projects and the folder there'] = [(await ask('projects', 'list')).value.map(({ name }) => name), fs.existsSync(path.join(HOST_PROJECT, 'README.md'))];
  } catch (error) {
    // What came before still says something.
    said['stopped at'] = error.message;
    const last = await host().catch(() => undefined);
    say(`NOTE    ${kind}: ${error.message}. The host is ${JSON.stringify(last)}\n${logsOfHost(server)}\n${program?.said().slice(-3000)}`);
  } finally {
    said['the last quit'] = await program?.close();
  }
  return { said, taskSession, left: stored(home), host: filesOnHost(HOST_HOME).filter((name) => !name.includes('node_modules/') && !name.includes('/run/')), contents: contentsOnHost() };
}

export async function checkHosts({ work, say, count }) {
  const base = path.join(work, 'hosts-base');
  const home = path.join(work, 'hosts-home');
  // At the path where it plays, because the settings name the agent by its path.
  fs.rmSync(home, { recursive: true, force: true });
  makeHome(home, { git: { worktreesEnabled: true, autoFetch: false }, artifacts: { designAgent: { agent: 'claude' } } });
  await openOnce(home, makeProject(home, 'Harbor'));
  fs.rmSync(base, { recursive: true, force: true });
  fs.cpSync(home, base, { recursive: true });
  const results = {};
  for (const name of ['original', 'port', OWN]) {
    const kind = name === 'original' ? 'original' : 'port';
    fs.rmSync(home, { recursive: true, force: true });
    fs.cpSync(base, home, { recursive: true });
    const { projects } = foldersOf(home);
    emptyHost();
    fs.mkdirSync(path.join(HOST_HOME, '.ssh'), { recursive: true, mode: 0o700 });
    furnishHost();
    const server = await openSshServer({ folder: path.join(work, `sshd-${Object.keys(results).length}`) });
    try {
      if (name === OWN) say(`NOTE    the port's own program for a host: ${packOwnProgram(work)}`);
      results[name] = await play(kind, { home, folder: path.join(projects, 'Harbor'), server, say });
    } finally {
      await server.cut();
      emptyHost();
      fs.rmSync(OWN_PROGRAM, { recursive: true, force: true });
    }
  }
  fs.writeFileSync(path.join(work, 'hosts.json'), JSON.stringify(results, null, 1));
  for (const [name, { left, taskSession }] of Object.entries(results)) say(`NOTE    ${name}, changes of its agents: ${timesOf(left, taskSession)}`);
  count(reportEnds('hosts', Object.fromEntries(Object.entries(results).map(([name, { said }]) => [name, said]))));
  const { original, ...ports } = results;
  for (const [name, port] of Object.entries(ports)) {
    const group = name === OWN ? 'hosts, own program' : 'hosts';
    const shown = name === OWN ? withoutInsides : (played) => played;
    const [expected, actual] = [shown(original), shown(port)];
    const all = new Set([...Object.keys(expected.said), ...Object.keys(actual.said)]);
    for (const what of all) count(report(`${group}: ${what}`, settled(expected.said[what] ?? null), settled(actual.said[what] ?? null)));
    reportLeft(`${group}, left here`, settled(byAgent(expected.left, expected.taskSession)), settled(byAgent(actual.left, actual.taskSession))).forEach(count);
    count(report(`${group}, left there`, settled(expected.host), settled(actual.host)));
    count(report(`${group}, left there: what the files hold`, settled(expected.contents), settled(actual.contents)));
  }
}
