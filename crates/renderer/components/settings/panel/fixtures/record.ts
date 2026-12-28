// What the originals answer. tests/recorded/ asks the port the same.
import { drawn } from '../../../../../../scripts/port-record-page';
import { accounts } from './record/accounts';
import { charts } from './record/charts';
import { dashboard } from './record/dashboard';
import { settings } from './record/settings';
import { settingsPanel } from './record/settings-panel';
import { settingsPieces } from './record/settings-pieces';
import { stats } from './record/stats';

export default {
  ...accounts(drawn),
  ...charts,
  ...dashboard(drawn),
  ...settings,
  ...settingsPanel(drawn),
  ...settingsPieces(drawn),
  ...stats,
};
