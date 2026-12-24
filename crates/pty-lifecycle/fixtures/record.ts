import { recordings as inputRecordings } from './recordings/input';
import { recordings as readerRecordings } from './recordings/readers';
import { recordings as spawnRecordings } from './recordings/spawn';
import { recordings as trackerRecordings } from './recordings/trackers';

export default {
  ...spawnRecordings,
  ...inputRecordings,
  ...trackerRecordings,
  ...readerRecordings,
};
