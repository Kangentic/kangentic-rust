import { recordings as errorRecordings } from './recordings/errors';
import { recordings as historyRecordings } from './recordings/history';
import { recordings as nameRecordings } from './recordings/names';
import { recordings as outputRecordings } from './recordings/output';

export default {
  ...errorRecordings,
  ...historyRecordings,
  ...nameRecordings,
  ...outputRecordings,
};
