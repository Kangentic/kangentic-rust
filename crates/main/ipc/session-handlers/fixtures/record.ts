// Records what the original's message handlers do.
import '../../../../libraries/mcp-server/fixtures/no-builtin-modules';
import '../../../agent/launch/fixtures/record/loading-starts';
import hosts from './record/hosts';
import sessions from './record/sessions';
import small from './record/small';
import system from './record/system';
import tasks from './record/tasks';
import '../../../agent/launch/fixtures/record/loading-ends';

export default { ...hosts, ...sessions, ...small, ...system, ...tasks };
