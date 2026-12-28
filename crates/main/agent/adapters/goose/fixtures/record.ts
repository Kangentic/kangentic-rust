import '../../../../../libraries/mcp-server/fixtures/no-builtin-modules';
import '../../../launch/fixtures/record/loading-starts';
import goose from './record/goose';
import gooseAdapter from './record/goose-adapter';
import '../../../launch/fixtures/record/loading-ends';

export default {
  ...goose,
  ...gooseAdapter,
};
