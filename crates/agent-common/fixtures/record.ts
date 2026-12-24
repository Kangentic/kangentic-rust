import { recordings as nodeRecordings } from './recordings/node';
import { recordings as sharedRecordings } from './recordings/shared';
import { recordings as utilityProcessRecordings } from './recordings/utility-process';

export default {
  ...nodeRecordings,
  ...sharedRecordings,
  ...utilityProcessRecordings,
};
