// Records the original's automations.
import '../../mcp-server/fixtures/no-builtin-modules';
import agent from './record/agent';
import rules from './record/rules';

export default { ...rules, ...agent };
