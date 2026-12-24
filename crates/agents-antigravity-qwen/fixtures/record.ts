import '../../mcp-server/fixtures/no-builtin-modules';
import '../../agent-launch/fixtures/record/loading-starts';
import antigravity from './record/antigravity';
import antigravityFiles from './record/antigravity-files';
import '../../agent-launch/fixtures/record/loading-ends';

export default {
  ...antigravity,
  ...antigravityFiles,
};
