import './record/no-builtin-modules';
import intervals from './record/intervals';
import ledgers from './record/ledgers';
import readers from './record/readers';
import shells from './record/shells';
import telemetry from './record/telemetry';
import waiters from './record/waiters';

export default { ...intervals, ...ledgers, ...readers, ...shells, ...telemetry, ...waiters };
