// Records the original's automations.
import '../../mcp-server/fixtures/no-builtin-modules';
import agent from './record/agent';
import rules from './record/rules';
import runs from './record/runs';

export default { ...rules, ...agent, ...runs };
