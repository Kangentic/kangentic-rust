import '../../../../../libraries/mcp-server/fixtures/no-builtin-modules';
import '../../../launch/fixtures/record/loading-starts';
import ollama from './record/ollama';
import '../../../launch/fixtures/record/loading-ends';

export default {
  ...ollama,
};
