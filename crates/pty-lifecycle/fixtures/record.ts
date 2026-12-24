import { recordings as inputRecordings } from './recordings/input';
import { recordings as spawnRecordings } from './recordings/spawn';

export default {
  ...spawnRecordings,
  ...inputRecordings,
};
