import './recordings/no-builtin-modules';
import { recordings as automationRecordings } from './recordings/automations';
import { recordings as cleanupRecordings } from './recordings/cleanup';
import { recordings as columnRecordings } from './recordings/columns';
import { recordings as deliveryRecordings } from './recordings/delivery';
import { recordings as engineRecordings } from './recordings/engine';
import { recordings as promptRecordings } from './recordings/prompts';
import { recordings as resumeRecordings } from './recordings/resumes';
import { recordings as startRecordings } from './recordings/starts';

export default {
  ...columnRecordings,
  ...startRecordings,
  ...promptRecordings,
  ...deliveryRecordings,
  ...resumeRecordings,
  ...cleanupRecordings,
  ...engineRecordings,
  ...automationRecordings,
};
