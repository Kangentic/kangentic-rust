import { recordings as errorRecordings } from './recordings/errors';
import { recordings as nameRecordings } from './recordings/names';

export default {
  ...errorRecordings,
  ...nameRecordings,
};
