import { note } from './noted';

interface Options { configDir: string; facts: { versions: Record<string, string>; ephemeralPreview: boolean; diagnostics: Record<string, boolean> } }

// The names of the versions, and the app's own. The others are those of the Node that records.
export const startLagJournal = ({ configDir, facts }: Options): void => note(
  'start-journal', configDir, { ...facts, versions: [Object.keys(facts.versions), facts.versions.kangentic], platform: typeof facts.platform, arch: typeof facts.arch },
);
export const stopLagJournal = (reason: string): void => note('stop-journal', reason);
