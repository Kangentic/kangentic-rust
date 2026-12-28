import '../../../../../libraries/mcp-server/fixtures/no-builtin-modules';
import './record/loading-starts';
import geminiFiles from './record/gemini-files';
import geminiTexts from './record/gemini-texts';
import './record/loading-ends';

export default {
  ...geminiFiles,
  ...geminiTexts,
};
