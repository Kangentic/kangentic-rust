import '../../../../libraries/mcp-server/fixtures/no-builtin-modules';
import { recordings as readerRecordings } from './recordings/readers';
import { recordings as removalRecordings } from './recordings/removal';
import { recordings as searchRecordings } from './recordings/search';

export default {
  ...readerRecordings,
  ...removalRecordings,
  ...searchRecordings,
};
