import continuation from './record/continuation';
import folder from './record/folder';
import lists from './record/lists';
import orderFollow from './record/order-follow';
import report from './record/report';
import service from './record/service';
import sessionMove from './record/session-move';
import taskSwitch from './record/task-switch';
import usage from './record/usage';

export default {
  ...continuation,
  ...folder,
  ...lists,
  ...orderFollow,
  ...report,
  ...service,
  ...sessionMove,
  ...taskSwitch,
  ...usage,
};
