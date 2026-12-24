import readers from './record/readers';
import shells from './record/shells';
import usageTotals from './record/usage-totals';
import waiters from './record/waiters';

export default { ...readers, ...shells, ...usageTotals, ...waiters };
