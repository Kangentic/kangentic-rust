// Records what the original's last third of the message handlers and its notices do.
import '../../../../libraries/mcp-server/fixtures/no-builtin-modules';
import '../../../agent/launch/fixtures/record/loading-starts';
import backlog from './record/backlog';
import board from './record/board';
import browser from './record/browser';
import browserPayload from './record/browser-payload';
import churn from './record/churn';
import commandTerminals from './record/command-terminals';
import detailOwnership from './record/detail-ownership';
import metrics from './record/metrics';
import notices from './record/notices';
import settings from './record/settings';
import small from './record/small';
import wiring from './record/wiring';
// The last one, because the cards of all recordings have one count.
import accounts from './record/accounts';
import names from './record/names';
import '../../../agent/launch/fixtures/record/loading-ends';

export default { ...accounts, ...backlog, ...board, ...browser, ...browserPayload, ...churn, ...commandTerminals, ...detailOwnership, ...metrics, ...notices, ...settings, ...small, ...wiring, ...names };
