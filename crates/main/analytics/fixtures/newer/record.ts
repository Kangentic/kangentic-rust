// What the desktop app counts in another way since 0.74.0. Recorded from a clone of its repo, with `--original <folder>`.
import { runUsage, START, type Step, usageFile, usageFiles } from '../record-analytics';
import { ANALYTICS_FEATURES } from '../../../../../src/main/analytics/usage';

// The outcome of an update names what began its install.

const flags = (version: string): string => usageFile({ milestones: {}, featureFirstUse: {}, lastRunVersion: version });
const inputs: Array<[null, Step[], string]> = [
  ...['0.73.0', '0.74.0', '0.75.0', '0.74', '0.74.0.1', '1', '', 'x', '0.9.0', '0.74.0-beta', ' 0.74.0', '0.-1.0', '0.+80.0', '0.0x50.0', '0.1e9.0'].map((version): [null, Step[], string] =>
    [null, [['init'], ['update', '0.74.0', false], ['first-run']], flags(version)]),
  ...['quit', 'restart', 'launch', 'unknown'].map((trigger): [null, Step[], string] => [null, [['init'], ['update', '0.74.0', true, trigger]], flags('0.73.0')]),
];

export default {
  usage: { call: runUsage, now: new Date(START).toISOString(), files: usageFiles, inputs },
  'analytics-features': { call: () => ANALYTICS_FEATURES, inputs: [[]] },
};
