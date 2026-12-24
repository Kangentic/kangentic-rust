import '../../mcp-server/fixtures/no-builtin-modules';
import '../../agent-launch/fixtures/record/loading-starts';
import aider from './record/aider';
import codex from './record/codex';
import codexParsers from './record/codex-parsers';
import handoff from './record/handoff';
import '../../agent-launch/fixtures/record/loading-ends';

export default {
  ...aider,
  ...codex,
  ...codexParsers,
  ...handoff,
};
