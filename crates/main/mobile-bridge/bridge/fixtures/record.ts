// Records what the original does for a paired phone.
import base from './record/base';
import board from './record/board';
import feeds from './record/feeds';
import mappers from './record/mappers';
import service from './record/service';
import session from './record/session';
import stream from './record/stream';
import tasks from './record/tasks';
import terminals from './record/terminals';

export default { ...base, ...board, ...feeds, ...mappers, ...service, ...session, ...stream, ...tasks, ...terminals };
