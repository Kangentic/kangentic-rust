import conversation from './record/conversation';
import css from './record/css';
import launch from './record/launch';
import prompt from './record/prompt';
import terminal from './record/terminal';

export default {
  ...conversation,
  ...css,
  ...launch,
  ...prompt,
  ...terminal,
};
