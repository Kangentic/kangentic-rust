import '../../../../../libraries/mcp-server/fixtures/no-builtin-modules';
import '../../../launch/fixtures/record/loading-starts';
import aider from './record/aider';
import codex from './record/codex';
import codexAdapter from './record/codex-adapter';
import codexConversations from './record/codex-conversations';
import codexLaunch from './record/codex-launch';
import codexParsers from './record/codex-parsers';
import handoff from './record/handoff';
import '../../../launch/fixtures/record/loading-ends';

export default {
  ...aider,
  ...codex,
  ...codexAdapter,
  ...codexConversations,
  ...codexLaunch,
  ...codexParsers,
  ...handoff,
};
