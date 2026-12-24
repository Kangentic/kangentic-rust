import continuation from './record/continuation';
import lists from './record/lists';
import orderFollow from './record/order-follow';
import report from './record/report';
import sessionMove from './record/session-move';
import taskSwitch from './record/task-switch';
import usage from './record/usage';

export default {
  ...continuation,
  ...lists,
  ...orderFollow,
  ...report,
  ...sessionMove,
  ...taskSwitch,
  ...usage,
};
