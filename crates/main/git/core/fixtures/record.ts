import { recordings as diffRecordings } from './recordings/diff';
import { recordings as errorRecordings } from './recordings/errors';
import { recordings as historyRecordings } from './recordings/history';
import { recordings as nameRecordings } from './recordings/names';
import { recordings as outputRecordings } from './recordings/output';
import { recordings as randomRecordings } from './recordings/random';
import { recordings as reaperRecordings } from './recordings/reaper';

export default {
  ...diffRecordings,
  ...errorRecordings,
  ...historyRecordings,
  ...nameRecordings,
  ...outputRecordings,
  ...randomRecordings,
  ...reaperRecordings,
};
