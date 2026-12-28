import '../../../../../../libraries/mcp-server/fixtures/no-builtin-modules';
import '../../../../launch/fixtures/record/loading-starts';
import claudeFiles from './record/claude-files';
import claudeLaunch from './record/claude-launch';
import claudeParsers from './record/claude-parsers';
import '../../../../launch/fixtures/record/loading-ends';

export default {
  ...claudeFiles,
  ...claudeLaunch,
  ...claudeParsers,
};
