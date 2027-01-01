// What the desktop repo changed after 0.74.0. Its recordings are made from a clone: see scripts/port-record.mjs.
import '../../../../../libraries/mcp-server/fixtures/no-builtin-modules';
import '../record/loading-starts';
import approval from './approval';
import deeds from './deeds';
import owner from './owner';
import taskVars from '../record/task-vars';
import '../record/loading-ends';

export default {
  ...approval,
  ...deeds,
  ...owner,
  ...taskVars,
};
