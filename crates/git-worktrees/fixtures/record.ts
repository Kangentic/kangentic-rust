import '../../mcp-server/fixtures/no-builtin-modules';
import { recordings as readerRecordings } from './recordings/readers';
import { recordings as removalRecordings } from './recordings/removal';

export default {
  ...readerRecordings,
  ...removalRecordings,
};
