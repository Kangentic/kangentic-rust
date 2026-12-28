import '../../../../../libraries/mcp-server/fixtures/no-builtin-modules';
import '../../../launch/fixtures/record/loading-starts';
import antigravity from './record/antigravity';
import antigravityFiles from './record/antigravity-files';
import qwen from './record/qwen';
import qwenFiles from './record/qwen-files';
import popOut from './record/pop-out';
import '../../../launch/fixtures/record/loading-ends';

export default {
  ...antigravity,
  ...antigravityFiles,
  ...qwen,
  ...qwenFiles,
  ...popOut,
};
