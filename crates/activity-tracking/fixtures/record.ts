import intervals from './record/intervals';
import ledgers from './record/ledgers';
import readers from './record/readers';
import shells from './record/shells';
import usageTotals from './record/usage-totals';
import waiters from './record/waiters';

export default { ...intervals, ...ledgers, ...readers, ...shells, ...usageTotals, ...waiters };
