import '../../../../../libraries/mcp-server/fixtures/no-builtin-modules';
import '../../../launch/fixtures/record/loading-starts';
import codex from './record/codex';
import codexAdapter from './record/codex-adapter';
import codexConversations from './record/codex-conversations';
import codexLaunch from './record/codex-launch';
import codexParsers from './record/codex-parsers';
import handoff from './record/handoff';
import '../../../launch/fixtures/record/loading-ends';

export default {
  ...codex,
  ...codexAdapter,
  ...codexConversations,
  ...codexLaunch,
  ...codexParsers,
  ...handoff,
};
