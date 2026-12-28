// Records the original's automations.
import '../../../libraries/mcp-server/fixtures/no-builtin-modules';
import '../../agent/launch/fixtures/record/loading-starts';
import agent from './record/agent';
import messages from './record/messages';
import rules from './record/rules';
import runner from './record/runner';
import runs from './record/runs';
import stopScript from './record/stop-script';
import turnEnds from './record/turn-ends';
import '../../agent/launch/fixtures/record/loading-ends';

// The Stop script comes last, because it ends with the app quitting, which the original cannot take back.
export default { ...rules, ...agent, ...runs, ...messages, ...turnEnds, ...runner, ...stopScript };
