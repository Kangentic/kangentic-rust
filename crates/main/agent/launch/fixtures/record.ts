import '../../../../libraries/mcp-server/fixtures/no-builtin-modules';
import './record/loading-starts';
import answer from './record/answer';
import approval from './record/approval';
import board from './record/board';
import conversation from './record/conversation';
import css from './record/css';
import folders from './record/folders';
import hooks from './record/hooks';
import issues from './record/issues';
import launch from './record/launch';
import owner from './record/owner';
import prompt from './record/prompt';
import start from './record/start';
import taskVars from './record/task-vars';
import terminal from './record/terminal';
import transcripts from './record/transcripts';
import './record/loading-ends';

export default {
  ...answer,
  ...approval,
  ...board,
  ...conversation,
  ...css,
  ...folders,
  ...hooks,
  ...issues,
  ...launch,
  ...owner,
  ...prompt,
  ...start,
  ...taskVars,
  ...terminal,
  ...transcripts,
};
