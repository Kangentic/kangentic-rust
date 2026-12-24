import readers from './record/readers';
import usageTotals from './record/usage-totals';
import waiters from './record/waiters';

export default { ...readers, ...usageTotals, ...waiters };
