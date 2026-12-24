import { recordings as failureRecordings } from './recordings/failures';
import { recordings as flowRecordings } from './recordings/flow';
import { recordings as inboxRecordings } from './recordings/inbox';
import { recordings as inputRecordings } from './recordings/input';
import { recordings as readerRecordings } from './recordings/readers';
import { recordings as spawnRecordings } from './recordings/spawn';
import { recordings as submitRecordings } from './recordings/submit';
import { recordings as trackerRecordings } from './recordings/trackers';

export default {
  ...spawnRecordings,
  ...inputRecordings,
  ...trackerRecordings,
  ...readerRecordings,
  ...submitRecordings,
  ...inboxRecordings,
  ...failureRecordings,
  ...flowRecordings,
};
