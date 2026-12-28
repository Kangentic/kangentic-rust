import '../../../../../libraries/mcp-server/fixtures/no-builtin-modules';
import '../../../launch/fixtures/record/loading-starts';
import antigravity from './record/antigravity';
import antigravityFiles from './record/antigravity-files';
import '../../../launch/fixtures/record/loading-ends';

export default {
  ...antigravity,
  ...antigravityFiles,
};
