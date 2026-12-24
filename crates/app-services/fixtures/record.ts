// Records what the original's helpers of the message handlers do.
import '../../mcp-server/fixtures/no-builtin-modules';
import '../../agent-launch/fixtures/record/loading-starts';
import delivery from './record/delivery';
import projects from './record/projects';
import report from './record/report';
import small from './record/small';
import terminals from './record/terminals';
import '../../agent-launch/fixtures/record/loading-ends';

export default { ...small, ...delivery, ...terminals, ...projects, ...report };
