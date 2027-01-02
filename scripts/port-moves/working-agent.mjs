/**
 * An agent that works while the installed app of Windows updates itself, for `windows.mjs`. The agent is the mock of the specs. It writes
 * down each of its starts, and beats once a second for as long as it lives.
 *
 * An installed app starts an agent only inside the job of a preview. So `holds_a_preview`, an example of `kangentic-run-guard`, holds
 * such a job around the app and its installer. The installer opens the new version through the Explorer, as for everybody, and that one
 * is outside of the job and may touch no agent. It is closed then, and opened once more inside. The terminal host waits that long.
 */
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { createInterface } from 'node:readline';
import { DatabaseSync } from 'node:sqlite';
import { until } from '../port-bench/app-window.mjs';
import { executableOf, readProcesses } from '../port-bench/system.mjs';
import { projectIn } from './old-app.mjs';

const MOCK = path.resolve(import.meta.dirname, '..', '..', 'tests', 'fixtures', 'mock-claude.js');
const LONGEST_START_MS = 60_000;
/** A beat is a second. A busy computer can be late with one. */
const LATE_MS = 10_000;

/** The place of the one agent that a preview may start (`agent/preview-limits/src/agents.rs`). Gives what it leaves. */
function writeAgent(data) {
  const folder = path.join(data, 'mock-agent');
  fs.mkdirSync(folder, { recursive: true });
  const [program, script, starts, beat] = ['claude.cmd', 'agent.js', 'starts.txt', 'beat.txt'].map((name) => path.join(folder, name));
  fs.writeFileSync(script, `
    Object.assign(process.env, { MOCK_CLAUDE_TUI_REPAINT: '1', MOCK_CLAUDE_TURN_END: '1', MOCK_CLAUDE_TURN_ON_INPUT: '1', MOCK_CLAUDE_TRANSCRIPT_FOLDER: 'w' });
    const files = require('node:fs');
    // The app also asks it for its version.
    if (process.argv.includes('--settings')) {
      files.appendFileSync(${JSON.stringify(starts)}, process.pid + '\\n');
      setInterval(() => files.writeFileSync(${JSON.stringify(beat)}, process.pid + ' ' + Date.now()), 1000);
      // The mock goes away after two minutes, and an update can take longer.
      const later = setTimeout;
      globalThis.setTimeout = (act, wait, ...more) => later(act, wait === 120000 ? 1_200_000 : wait, ...more);
    }
    require(${JSON.stringify(MOCK)});
  `);
  // The shape that the app knows how to read.
  fs.writeFileSync(program, `@echo off\r\nnode "${script}" %*\r\n`);
  const file = path.join(data, 'config.json');
  const settings = JSON.parse(fs.readFileSync(file, 'utf8'));
  settings.agent = { ...settings.agent, cliPaths: { ...settings.agent?.cliPaths, claude: program } };
  fs.writeFileSync(file, JSON.stringify(settings));
  return {
    pids: () => (fs.existsSync(starts) ? fs.readFileSync(starts, 'utf8').trim().split('\n').map(Number) : []),
    beat: () => {
      const [pid, at] = fs.existsSync(beat) ? fs.readFileSync(beat, 'utf8').split(' ').map(Number) : [0, 0];
      return { pid, isNow: Date.now() - at < LATE_MS };
    },
  };
}

async function holdJob(holder, data, env) {
  const job = spawn(holder, [data], { env, stdio: ['pipe', 'pipe', 'inherit'] });
  const lines = createInterface({ input: job.stdout })[Symbol.asyncIterator]();
  const says = async (word) => assert.equal((await lines.next()).value, word, 'who holds the job');
  await says('held');
  return {
    open: async (program) => {
      job.stdin.write(`${program}\n`);
      await says('started');
    },
    /** Everything inside ends with it. */
    end: async () => {
      job.stdin.end();
      await until('the job to end', () => job.exitCode !== null || job.signalCode !== null);
    },
  };
}

const openDatabase = (data, { project }, options = {}) => new DatabaseSync(path.join(data, 'projects', `${project}.db`), options);

/** As the app leaves a session that it ended by itself. So its next start resumes it. */
function leftByTheApp(data, made) {
  const database = openDatabase(data, made);
  const { changes } = database.prepare("UPDATE sessions SET suspended_by = 'system' WHERE id = ? AND status = 'suspended'").run(made.session);
  database.close();
  assert.equal(changes, 1, 'the paused session');
}

/** The newest session, as the app has written it. */
function newestSession(data, made) {
  const database = openDatabase(data, made, { readOnly: true });
  const newest = database.prepare('SELECT id, status, suspended_by FROM sessions ORDER BY started_at DESC LIMIT 1').get();
  database.close();
  return { ...newest };
}

/** Asks a tool as the agent does, at the address that it was started with. */
function toolsOf(data, session) {
  const { url, headers } = JSON.parse(fs.readFileSync(path.join(projectIn(data), '.kangentic', 'mcp-config.json'), 'utf8')).mcpServers.kangentic;
  return async () => {
    const answer = await fetch(`${url}/${session}`, {
      method: 'POST',
      headers: { ...headers, 'content-type': 'application/json', accept: 'application/json, text/event-stream' },
      body: JSON.stringify({ jsonrpc: '2.0', id: 1, method: 'tools/call', params: { name: 'kangentic_get_current_task', arguments: {} } }),
    });
    return (await answer.json()).result.content[0].text;
  };
}

/**
 * `app` is the installed app of the version that updates, with its next version in the feed, and closed. `update` has it install that one
 * as a person asks for it, and waits until the new version is open.
 */
export async function agentWorksOn({ holder, data: given, env, made, title, program, app, update, doing }) {
  assert.ok(fs.existsSync(holder), `${holder} is not there. It comes with phone_after_update`);
  // The app compares whole paths, and a folder for temporary files can have a short name here.
  const data = fs.realpathSync.native(given);
  const agent = writeAgent(data);
  const programs = () => readProcesses().map(({ pid }) => ({ pid, file: executableOf(pid) })).filter(({ file }) => file);
  const isOfTheApp = ({ file }) => path.basename(file).toLowerCase() === path.basename(program).toLowerCase();
  const isInTheHostsFolder = ({ file }) => file.toLowerCase().startsWith(path.join(data, 'terminal-host').toLowerCase() + path.sep);
  /** The host, and the console of each of its terminals. */
  const ofTheHost = () => programs().filter(isInTheHostsFolder);
  const hosts = () => ofTheHost().filter(isOfTheApp);
  /** From where the app and its host run, for a failure. */
  const whatRuns = () => programs().filter((one) => isOfTheApp(one) || isInTheHostsFolder(one)).map(({ pid, file }) => `${pid} ${file}`).join(', ');
  const isAt = (when, pid) => {
    assert.deepEqual(agent.pids(), [pid], `${when}: an agent was started again`);
    assert.deepEqual(agent.beat(), { pid, isNow: true }, `${when}: the agent does not work`);
  };
  const statusNow = () => newestSession(data, made).status;
  leftByTheApp(data, made);

  const job = await holdJob(holder, data, env);
  try {
    doing('opens the app with an agent');
    await job.open(program);
    await app.boardShows();
    const pid = await until('the agent to work', () => agent.beat().isNow && agent.beat().pid, LONGEST_START_MS);
    await until('its session to run', () => statusNow() === 'running', LONGEST_START_MS);
    const session = newestSession(data, made);
    const before = hosts();
    assert.equal(before.length, 1, `one host in a folder of its own, and there is: ${whatRuns()}`);
    const ask = toolsOf(data, session.id);
    assert.ok((await ask()).includes(title), 'the tool before the update');

    await update();
    isAt('the new version is installed', pid);
    assert.deepEqual(hosts(), before, 'the host of the agent');
    assert.equal(statusNow(), 'suspended');
    await app.stop();
    isAt('the version outside of the job has ended', pid);

    doing('opens the new version with the agent');
    await job.open(program);
    await app.boardShows();
    isAt('the new version is open', pid);
    assert.deepEqual(hosts(), before, 'the new version has a host of its own');
    assert.deepEqual(newestSession(data, made), session);
    assert.ok((await ask()).includes(title), 'the tool after the update');

    await app.stop();
    await until('the agent and its host to end', () => ofTheHost().length === 0 && !agent.beat().isNow, LONGEST_START_MS);
    assert.deepEqual(agent.pids(), [pid]);
    assert.equal(statusNow(), 'suspended');
  } finally {
    await job.end();
  }
}
