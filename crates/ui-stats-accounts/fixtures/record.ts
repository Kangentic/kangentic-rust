// What the originals answer. tests/recorded/ asks the port the same.
import '../../../scripts/port-record-page';
import { charts } from './record/charts';
import { settings } from './record/settings';
import { stats } from './record/stats';

export default {
  ...charts,
  ...settings,
  ...stats,
};
