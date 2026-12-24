import { recordings as columnRecordings } from './recordings/columns';
import { recordings as deliveryRecordings } from './recordings/delivery';
import { recordings as promptRecordings } from './recordings/prompts';
import { recordings as startRecordings } from './recordings/starts';

export default {
  ...columnRecordings,
  ...startRecordings,
  ...promptRecordings,
  ...deliveryRecordings,
};
