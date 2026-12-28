import { recordings as cliRunsRecordings } from './recordings/cli-runs';
import { recordings as cliTargetRecordings } from './recordings/cli-target';
import { recordings as detectorRecordings } from './recordings/detector';
import { recordings as hooksRecordings } from './recordings/hooks';
import { recordings as jsRegexRecordings } from './recordings/js-regex';
import { recordings as nodeRecordings } from './recordings/node';
import { recordings as npmShimTargetRecordings } from './recordings/npm-shim-target';
import { recordings as sharedRecordings } from './recordings/shared';
import { recordings as utilityProcessRecordings } from './recordings/utility-process';

export default {
  ...cliRunsRecordings,
  ...cliTargetRecordings,
  ...detectorRecordings,
  ...hooksRecordings,
  ...jsRegexRecordings,
  ...nodeRecordings,
  ...npmShimTargetRecordings,
  ...sharedRecordings,
  ...utilityProcessRecordings,
};
