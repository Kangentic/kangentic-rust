// Records what the original's helpers of the message handlers do.
import '../../../../libraries/mcp-server/fixtures/no-builtin-modules';
import '../../../agent/launch/fixtures/record/loading-starts';
import columns from './record/columns';
import delivery from './record/delivery';
import hosts from './record/hosts';
import projects from './record/projects';
import report from './record/report';
import small from './record/small';
import spawns from './record/spawns';
import taskCleanup from './record/task_cleanup';
import taskGit from './record/task_git';
import terminals from './record/terminals';
import '../../../agent/launch/fixtures/record/loading-ends';

export default { ...small, ...columns, ...delivery, ...terminals, ...projects, ...report, ...taskGit, ...taskCleanup, ...hosts, ...spawns };
