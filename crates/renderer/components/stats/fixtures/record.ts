// What the originals answer. tests/recorded/ asks the port the same.
import { drawn } from '../../../../../scripts/port-record-page';
import { charts } from './record/charts';
import { dashboard } from './record/dashboard';
import { liveUsage } from './record/live-usage';
import { stats } from './record/stats';

export default { ...charts, ...dashboard(drawn), ...stats, ...liveUsage };
