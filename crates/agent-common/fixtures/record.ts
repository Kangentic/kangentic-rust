import { recordings as nodeRecordings } from './recordings/node';
import { recordings as sharedRecordings } from './recordings/shared';

export default {
  ...nodeRecordings,
  ...sharedRecordings,
};
