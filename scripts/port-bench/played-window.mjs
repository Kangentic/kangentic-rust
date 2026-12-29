/**
 * The port's real window with agents that are played (`played-agents.mjs`), and the seeded home it opens. What is
 * measured in it is in `played.mjs` and `played-output.mjs`.
 */
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { sleep } from './cdp.mjs';
import { gesturesOn } from './gestures.mjs';
import { BLOCK_COLORS, installProbes, waitForBoard } from './page-probes.mjs';
import { playAgents } from './played-agents.mjs';
import { startPlayedHost } from './played-host.mjs';
import { describeProgram, liveDataFolders, refuseLiveFolder, startProgram } from './programs.mjs';
import { copyHome, DRAG_LANES, seedHome } from './seed.mjs';
import { stopCore } from './start.mjs';
import { displayRefreshRate, startWindow } from './system.mjs';

const CARDS = 240;

/** The programs, and the seeded home at `template`, which the Electron build makes when it is not there yet. */
export async function preparePlayed({ program: named, template: templateFolder, out: outFolder }) {
  const programs = named.map(describeProgram);
  if (programs.length === 0 || programs.some((program) => program.kind !== 'port')) throw new Error('Name programs with --program port:<exe>');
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

/**
 * Opens the program, runs `work` in its window and closes it. `hostProgram` has the terminals, or the page plays them
 * too. `watch` gets the page before anything else is asked of it.
 */
export async function inPlayedWindow({ program, home, seeded, hostProgram, logFile, watch }, work) {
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
    const openWindow = () => startWindow(() => running.root, running.options);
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
