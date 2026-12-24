import '../../mcp-server/fixtures/no-builtin-modules';
import { recordings as copyRecordings } from './recordings/copy';
import { recordings as readerRecordings } from './recordings/readers';
import { recordings as removalRecordings } from './recordings/removal';

export default {
  ...copyRecordings,
  ...readerRecordings,
  ...removalRecordings,
};
