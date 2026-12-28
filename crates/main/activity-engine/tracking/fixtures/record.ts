import './record/no-builtin-modules';
import intervals from './record/intervals';
import ledgers from './record/ledgers';
import readers from './record/readers';
import shells from './record/shells';
import telemetry from './record/telemetry';
import usagePage from './record/usage-page';
import usageTotals from './record/usage-totals';
import waiters from './record/waiters';

export default { ...intervals, ...ledgers, ...readers, ...shells, ...telemetry, ...usagePage, ...usageTotals, ...waiters };
