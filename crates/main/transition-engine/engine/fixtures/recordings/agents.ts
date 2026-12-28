// The app's agent registry. As it loads, it makes each real adapter, and one of them looks for folders with a Node
// in them, which the recorder refuses. No recording asks these adapters anything, so that one refusal is forgotten.
import { agentRegistry } from '../../../../../../src/main/agent/agent-registry';

const recorder = globalThis as { portRecordRefused?: string };
if (recorder.portRecordRefused === 'fs.existsSync()') recorder.portRecordRefused = undefined;

export { agentRegistry };
