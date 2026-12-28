import '../../../../../libraries/mcp-server/fixtures/no-builtin-modules';
import '../../../launch/fixtures/record/loading-starts';
import qwen from './record/qwen';
import qwenFiles from './record/qwen-files';
import '../../../launch/fixtures/record/loading-ends';

export default {
  ...qwen,
  ...qwenFiles,
};
