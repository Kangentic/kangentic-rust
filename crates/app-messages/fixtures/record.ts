// Records what the original's last third of the message handlers and its notices do.
import '../../mcp-server/fixtures/no-builtin-modules';
import '../../agent-launch/fixtures/record/loading-starts';
import notices from './record/notices';
import small from './record/small';
import '../../agent-launch/fixtures/record/loading-ends';

export default { ...notices, ...small };
