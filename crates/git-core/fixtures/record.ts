import { recordings as diffRecordings } from './recordings/diff';
import { recordings as errorRecordings } from './recordings/errors';
import { recordings as historyRecordings } from './recordings/history';
import { recordings as nameRecordings } from './recordings/names';
import { recordings as outputRecordings } from './recordings/output';
import { recordings as reaperRecordings } from './recordings/reaper';
import { recordings as serveRecordings } from './recordings/serve';

export default {
  ...diffRecordings,
  ...errorRecordings,
  ...historyRecordings,
  ...nameRecordings,
  ...outputRecordings,
  ...reaperRecordings,
  ...serveRecordings,
};
