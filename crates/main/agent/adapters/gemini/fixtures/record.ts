import '../../../../../libraries/mcp-server/fixtures/no-builtin-modules';
import './record/loading-starts';
import geminiFiles from './record/gemini-files';
import geminiTexts from './record/gemini-texts';
import grokFiles from './record/grok-files';
import grokTexts from './record/grok-texts';
import './record/loading-ends';

export default {
  ...geminiFiles,
  ...geminiTexts,
  ...grokFiles,
  ...grokTexts,
};
