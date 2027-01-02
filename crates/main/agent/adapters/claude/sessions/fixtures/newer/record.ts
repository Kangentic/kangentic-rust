// What the desktop app at d1b1d8652 answers, which is newer than 0.74.0. Record it with `--original <clone>`.
import '../../../../../../../libraries/mcp-server/fixtures/no-builtin-modules';
import '../../../../../launch/fixtures/record/loading-starts';
import { treesOnHost } from '../record/claude-files';
import { hookedLaunches, markedFiles } from '../record/claude-launch';
import { newScreens } from '../record/claude-parsers';
import claudeRenderer from '../record/claude-renderer';
import '../../../../../launch/fixtures/record/loading-ends';

export default {
  ...claudeRenderer,
  ...hookedLaunches,
  ...markedFiles,
  ...newScreens,
  ...treesOnHost,
};
