import '../../mcp-server/fixtures/no-builtin-modules';
import '../../agent-launch/fixtures/record/loading-starts';
import goose from './record/goose';
import gooseAdapter from './record/goose-adapter';
import opencode from './record/opencode';
import taskDetail from './record/task-detail';
import '../../agent-launch/fixtures/record/loading-ends';

export default {
  ...goose,
  ...gooseAdapter,
  ...opencode,
  ...taskDetail,
};
