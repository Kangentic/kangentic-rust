// Records what the original's last third of the message handlers and its notices do.
import '../../mcp-server/fixtures/no-builtin-modules';
import '../../agent-launch/fixtures/record/loading-starts';
import churn from './record/churn';
import metrics from './record/metrics';
import notices from './record/notices';
import settings from './record/settings';
import small from './record/small';
import '../../agent-launch/fixtures/record/loading-ends';

export default { ...churn, ...metrics, ...notices, ...settings, ...small };
