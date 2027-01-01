/**
 * The port's real window with agents that are played (`played-agents.mjs`), and the seeded home it opens. What is
 * measured in it is in `played.mjs` and `played-output.mjs`. The Electron build can have its own played terminals in the same way
 * (`played-electron.mjs`).
 */
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { sleep } from './cdp.mjs';
import { gesturesOn } from './gestures.mjs';
import { BLOCK_COLORS, installProbes, waitForBoard } from './page-probes.mjs';
import { playAgents } from './played-agents.mjs';
import { allowAgents, withPlayedTerminals } from './played-electron.mjs';
import { startPlayedHost } from './played-host.mjs';
import { describeProgram, homeFolders, liveDataFolders, refuseLiveFolder, startProgram } from './programs.mjs';
import { copyHome, DRAG_LANES, seedHome } from './seed.mjs';
import { stopCore } from './start.mjs';
import { displayRefreshRate, startWindow } from './system.mjs';

const CARDS = 240;

/** The programs, and the seeded home at `template`, which the Electron build makes when it is not there yet. */
export async function preparePlayed({ program: named, template: templateFolder, out: outFolder }, { playsElectron = false } = {}) {
  const programs = named.map(describeProgram);
  const isPlayable = ({ kind }) => kind === 'port' || (playsElectron && kind === 'electron-build');
  if (programs.length === 0 || !programs.every(isPlayable)) throw new Error(`Name programs with --program port:<exe>${playsElectron ? ' or electron-build' : ''}`);
  if (!templateFolder) throw new Error('--template names the folder of the seeded home');
  const template = path.resolve(templateFolder);
  refuseLiveFolder(template, liveDataFolders());
  const work = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), 'port-played-')));
  const out = outFolder ? path.resolve(outFolder) : work;
  fs.mkdirSync(out, { recursive: true });
  const logFile = path.join(out, 'programs.log');
  const seedFile = `${template}.json`;
  if (!fs.existsSync(seedFile)) {
    fs.mkdirSync(template, { recursive: true });
    const seeded = await seedHome(describeProgram('electron-build'), template, logFile, CARDS);
    fs.writeFileSync(seedFile, JSON.stringify(seeded));
  }
  const seeded = JSON.parse(fs.readFileSync(seedFile, 'utf8'));
  const { DatabaseSync } = await import('node:sqlite');
  const index = new DatabaseSync(path.join(template, 'data', 'index.db'), { readOnly: true });
  seeded.projectId = index.prepare('SELECT id FROM projects').get().id;
  index.close();
  return {
    programs,
    labels: programs.map((program, place) => `${place + 1}: ${path.basename(program.executable)}`),
    seeded,
    out,
    logFile,
    freshHome: () => {
      const home = path.join(work, 'home');
      fs.rmSync(home, { recursive: true, force: true, maxRetries: 20, retryDelay: 250 });
      copyHome(template, home);
      return home;
    },
    clear: () => fs.rmSync(out === work ? path.join(work, 'home') : work, { recursive: true, force: true, maxRetries: 20, retryDelay: 250 }),
  };
}

/** Each program once in each round, and every second round the other way about. */
export async function inTurns(programs, rounds, run) {
  for (let round = 0; round < rounds; round += 1) {
    const order = round % 2 === 0 ? [...programs.keys()] : [...programs.keys()].reverse();
    for (const place of order) await run(place, round);
  }
}

/** The most agents that one start of Electron gets here. */
const MOST_AGENTS = 80;
/** The first agent of a start has the app look for every kind of agent, and for some 20 s it answers late. */
const FIRST_AGENT_MS = 20_000;

/** Runs in the page: counts what the terminals print, as the script of the port's page does. */
function countOutput() {
  window.__played = { pieces: [], bytes: 0 };
  window.electronAPI.sessions.onData((_sessionId, data) => {
    window.__played.bytes += data.length;
    window.__played.pieces.push({ bytes: data.length });
  });
}

/** The same as below for the Electron build. Its agents start as a person starts them, by a drag of their cards. */
async function inPlayedElectron({ program, home, seeded, logFile }, work) {
  const refreshMs = 1000 / displayRefreshRate();
  const { modeFile } = homeFolders(home);
  allowAgents(home, MOST_AGENTS, { isPlayed: true });
  fs.writeFileSync(modeFile, 'busy');
  const running = await startProgram(withPlayedTerminals(program), home, { logFile });
  const { page } = running;
  const { screen } = program;
  try {
    await page.evaluateWhenReady(waitForBoard, { card: screen.card, count: seeded.count, timeoutMs: 60_000 }, 90_000);
    running.sendToBack();
    await page.send('Emulation.setFocusEmulationEnabled', { enabled: true });
    await page.evaluate(installProbes, { terminal: screen.terminal, colors: BLOCK_COLORS, refreshMs });
    await page.evaluate(countOutput);
    const [homeLane, away] = DRAG_LANES;
    const [dragged, , ...taskIds] = seeded.cards[homeLane];
    const openWindow = () => startWindow(() => running.root, running.options);
    const gestures = gesturesOn({ page, screen, refreshMs, openWindow });
    let started = 0;
    const startAgents = async (count) => {
      if (count > started) await gestures.startAgents(taskIds.slice(started, count), count);
      if (started === 0) await sleep(FIRST_AGENT_MS);
      started = Math.max(started, count);
    };
    return await work({ ...gestures, page, screen, host: null, refreshMs, openWindow, startAgents, dragged, homeLane, away, taskIds });
  } catch (error) {
    const shot = await page.send('Page.captureScreenshot').catch(() => null);
    if (shot) fs.writeFileSync(path.join(path.dirname(logFile), 'failed.png'), Buffer.from(shot.data, 'base64'));
    throw error;
  } finally {
    await running.stop();
  }
}

/**
 * Opens the program, runs `work` in its window and closes it. `hostProgram` has the terminals, or the page plays them
 * too. `watch` gets the page before anything else is asked of it.
 */
export async function inPlayedWindow(opened, work) {
  if (opened.program.kind !== 'port') return inPlayedElectron(opened, work);
  const { program, home, seeded, hostProgram, logFile, watch } = opened;
  const refreshMs = 1000 / displayRefreshRate();
  const host = hostProgram ? await startPlayedHost(path.resolve(hostProgram), home, logFile) : null;
  const running = await startProgram(program, home, { logFile }).catch(async (error) => {
    await host?.stop();
    throw error;
  });
  const { page } = running;
  const { screen } = program;
  try {
    await watch?.(page);
    const board = { card: screen.card, count: seeded.count, timeoutMs: 60_000 };
    await page.evaluateWhenReady(waitForBoard, board, 90_000);
    running.sendToBack();
    const [homeLane, away] = DRAG_LANES;
    const [dragged, , ...taskIds] = seeded.cards[homeLane];
    const played = { colors: BLOCK_COLORS, projectId: seeded.projectId, taskIds, isHosted: host !== null };
    await page.send('Page.enable');
    await page.send('Performance.enable');
    await host?.listenTo(page);
    await page.send('Page.addScriptToEvaluateOnNewDocument', { source: `document.addEventListener('readystatechange', () => { (${playAgents})(${JSON.stringify(played)}); }, { once: true });` });
    await page.send('Page.reload');
    await sleep(1000);
    await page.evaluateWhenReady(waitForBoard, board, 90_000);
    await page.send('Emulation.setFocusEmulationEnabled', { enabled: true });
    await page.evaluate(installProbes, { terminal: screen.terminal, colors: BLOCK_COLORS, refreshMs });
    // What the page still asks for once its board is there.
    await sleep(5000);
    // The terminal host of the app would be one of its processes, and this one stands for it.
    const openWindow = () => startWindow(() => running.root, { ...running.options, alsoRoot: host?.pid ?? null });
    const startAgents = async (count) => {
      await page.evaluate((total) => window.__played.start(total), count);
      await page.waitFor(({ tab, total }) => document.querySelectorAll(tab).length >= total, { tab: screen.terminalTab, total: count }, { what: `${count} terminals` });
    };
    const gestures = gesturesOn({ page, screen, refreshMs, openWindow });
    return await work({ ...gestures, page, screen, host, refreshMs, openWindow, startAgents, dragged, homeLane, away, taskIds });
  } catch (error) {
    const shot = await page.send('Page.captureScreenshot').catch(() => null);
    const lines = await page.evaluate(() => window.__played?.agents.filter(({ number }) => number !== null)
      .map(({ updates, ...line }) => ({ ...line, waiting: line.waiting.length, isHeard: updates !== null }))).catch(() => null);
    console.log(`the terminals that were joined: ${JSON.stringify(lines)}`);
    if (shot) fs.writeFileSync(path.join(path.dirname(logFile), 'failed.png'), Buffer.from(shot.data, 'base64'));
    throw error;
  } finally {
    try {
      stopCore(program, home);
    } finally {
      await running.stop({ closes: false });
      await host?.stop();
    }
  }
}
