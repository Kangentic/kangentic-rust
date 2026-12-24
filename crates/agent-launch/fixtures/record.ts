import '../../mcp-server/fixtures/no-builtin-modules';
import answer from './record/answer';
import approval from './record/approval';
import conversation from './record/conversation';
import css from './record/css';
import issues from './record/issues';
import launch from './record/launch';
import prompt from './record/prompt';
import taskVars from './record/task-vars';
import terminal from './record/terminal';

export default {
  ...answer,
  ...approval,
  ...conversation,
  ...css,
  ...issues,
  ...launch,
  ...prompt,
  ...taskVars,
  ...terminal,
};
