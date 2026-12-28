import '../../../../../libraries/mcp-server/fixtures/no-builtin-modules';
import '../../../launch/fixtures/record/loading-starts';
import goose from './record/goose';
import gooseAdapter from './record/goose-adapter';
import opencode from './record/opencode';
import openCodeAdapter from './record/opencode-adapter';
import openCodeRemote from './record/opencode-remote';
import openCodeStore from './record/opencode-store';
import taskDetail from './record/task-detail';
import '../../../launch/fixtures/record/loading-ends';

export default {
  ...goose,
  ...gooseAdapter,
  ...opencode,
  ...openCodeAdapter,
  ...openCodeRemote,
  ...openCodeStore,
  ...taskDetail,
};
