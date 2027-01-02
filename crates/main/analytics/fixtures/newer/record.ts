// What the desktop app at d1b1d8652 answers, which is newer than 0.74.0. Record it with `--original <clone>`.
import { gitCauseOf, gitStderrKindOf, isExpectedFailure } from '../../../../../src/main/analytics/handled-report';
import { ANALYTICS_FEATURES } from '../../../../../src/main/analytics/usage';
import { runUsage, START, type Step, usageFile, usageFiles } from '../record-analytics';
import { caught, plain, wrapping } from '../record-error-reports';

const KINDS = ['empty', 'fatal_line', 'error_line', 'other_text', 'acme', 'fatal: acme', 'constructor', ''];
const refused = plain({ gitCause: 'xcode_license', stderrKind: 'other_text' });

// The outcome of an update names what began its install.
const flags = (version: string): string => usageFile({ milestones: {}, featureFirstUse: {}, lastRunVersion: version });
const updates: Array<[null, Step[], string]> = [
  ...['0.73.0', '0.74.0', '0.75.0', '0.74', '0.74.0.1', '1', '', 'x', '0.9.0', '0.74.0-beta', ' 0.74.0', '0.-1.0', '0.+80.0', '0.0x50.0', '0.1e9.0'].map((version): [null, Step[], string] =>
    [null, [['init'], ['update', '0.74.0', false], ['first-run']], flags(version)]),
  ...['quit', 'restart', 'launch', 'unknown'].map((trigger): [null, Step[], string] => [null, [['init'], ['update', '0.74.0', true, trigger]], flags('0.73.0')]),
];

export default {
  usage: { call: runUsage, now: new Date(START).toISOString(), files: usageFiles, inputs: updates },
  'analytics-features': { call: () => ANALYTICS_FEATURES, inputs: [[]] },
  'git-failure-facts': {
    call: (facts: Parameters<typeof caught>[0]) => {
      const error = caught(facts);
      return { expected: isExpectedFailure(error), cause: gitCauseOf(error) ?? null, stderr: gitStderrKindOf(error) ?? null };
    },
    inputs: [
      plain(),
      ...KINDS.flatMap((stderrKind) => [plain({ stderrKind }), wrapping(plain({ stderrKind })), wrapping(plain({ stderrKind: 'empty' }), { stderrKind })]),
      wrapping(wrapping(plain({ stderrKind: 'empty' }))),
      refused, wrapping(refused), wrapping(wrapping(refused)), plain({ gitCause: 'bad_config', exitCode: 69 }),
    ].map((facts) => [facts]),
  },
};
