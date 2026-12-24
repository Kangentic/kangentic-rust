// Records the original's workflow code.
import '../../mcp-server/fixtures/no-builtin-modules';
import format from './record/format';
import rules from './record/rules';
import small from './record/small';
// Last, so that the others keep the numbers of their tasks.
import agent from './record/agent';

export default { ...rules, ...format, ...small, ...agent };
