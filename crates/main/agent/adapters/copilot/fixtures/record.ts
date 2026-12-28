import '../../../../../libraries/mcp-server/fixtures/no-builtin-modules';
import './record/loading-starts';
import copilotFiles from './record/copilot-files';
import copilotTexts from './record/copilot-texts';
import './record/loading-ends';

export default {
  ...copilotFiles,
  ...copilotTexts,
};
