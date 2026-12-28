import '../../../../../libraries/mcp-server/fixtures/no-builtin-modules';
import '../../copilot/fixtures/record/loading-starts';
import cursorFiles from './record/cursor-files';
import cursorTexts from './record/cursor-texts';
import '../../copilot/fixtures/record/loading-ends';

export default {
  ...cursorFiles,
  ...cursorTexts,
};
