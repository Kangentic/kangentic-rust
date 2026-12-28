// What the originals answer. tests/recorded/ asks the port the same.
import { drawn } from '../../../../../../scripts/port-record-page';
import { accounts } from './record/accounts';
import { settings } from './record/settings';
import { settingsPanel } from './record/settings-panel';
import { settingsPieces } from './record/settings-pieces';

export default {
  ...accounts(drawn),
  ...settings,
  ...settingsPanel(drawn),
  ...settingsPieces(drawn),
};
