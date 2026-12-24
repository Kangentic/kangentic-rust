// Records the original's automations.
import '../../mcp-server/fixtures/no-builtin-modules';
import '../../agent-launch/fixtures/record/loading-starts';
import agent from './record/agent';
import messages from './record/messages';
import rules from './record/rules';
import runs from './record/runs';
import '../../agent-launch/fixtures/record/loading-ends';

export default { ...rules, ...agent, ...runs, ...messages };
