import '../../../../../libraries/mcp-server/fixtures/no-builtin-modules';
import '../../copilot/fixtures/record/loading-starts';
import kimiFiles from './record/kimi-files';
import kimiTexts from './record/kimi-texts';
import '../../copilot/fixtures/record/loading-ends';

export default {
  ...kimiFiles,
  ...kimiTexts,
};
