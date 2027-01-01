/**
 * The Electron build with terminals that are no programs, for a computer where no agent may start. Its own terminal host runs,
 * and `electron-played-terminals.cjs` stands under it where `node-pty` was.
 */
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { homeFolders } from './programs.mjs';

const PARTS = path.dirname(fileURLToPath(import.meta.url));

/** The first agent of a start has the app look for every kind of agent, and for some 20 s it answers late. */
export const FIRST_AGENT_MS = 20_000;

/** The program that `describeProgram('electron-build')` gives, with such terminals. */
export const withPlayedTerminals = (program) => ({
  ...program,
  label: `${program.label}, played`,
  argumentsFor: (home, port) => {
    const words = program.argumentsFor(home, port);
    words.splice(words.indexOf('-r'), 0, '-r', path.join(PARTS, 'electron-played-host.cjs'));
    return words;
  },
});

/**
 * Lets a seeded home have this many agents at once, because it may be from a run with fewer. When they are played, the agent's
 * program is one that says its version and can do nothing else.
 */
export function allowAgents(home, most, { isPlayed }) {
  const { settings: file } = homeFolders(home);
  const settings = JSON.parse(fs.readFileSync(file, 'utf8'));
  settings.agent.maxConcurrentSessions = Math.max(1, most);
  if (isPlayed) settings.agent.cliPaths.claude = path.join(PARTS, 'no-agent.cmd');
  fs.writeFileSync(file, JSON.stringify(settings, null, 2));
}
