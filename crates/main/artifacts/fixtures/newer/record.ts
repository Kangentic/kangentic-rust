// What came after 0.74.0. It is recorded from a clone of the desktop repo: scripts/port-record.mjs, `--original`.
import { boardHeightReporter } from '../../../../../src/artifact-viewer/board-height-reporter';
import { newerMessages } from '../messages';
import { pageTalks } from '../picture';
import { publishBuilds } from '../publish';
import { guideTexts } from '../record-artifacts';
import { serveSteps } from '../serve';

export default {
  'board-height-reporter': {
    call: boardHeightReporter,
    inputs: [['http://127.0.0.1:4100'], ['*', { gestures: true }], ['http://127.0.0.1:4100', { gestures: false }], ['</script>\u2028\u2029\b\f\n\r\t\0"\\\u0001\u{1f600}']],
  },
  ...guideTexts,
  ...newerMessages,
  ...pageTalks,
  ...publishBuilds,
  ...serveSteps,
};
