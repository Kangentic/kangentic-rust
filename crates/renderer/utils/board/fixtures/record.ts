// First: some originals read `window` while they load.
import './record/page';
import accounts from './record/accounts';
import board from './record/board';
import drop from './record/drop';
import fields from './record/fields';
import focus from './record/focus';
import formats from './record/formats';
import keys from './record/keys';
import panels from './record/panels';
import progress from './record/progress';
import sharedState from './record/shared-state';
import terminalGrids from './record/terminal-grids';
import text from './record/text';
import window from './record/window';

export default {
  ...accounts,
  ...board,
  ...drop,
  ...fields,
  ...focus,
  ...formats,
  ...keys,
  ...panels,
  ...progress,
  ...sharedState,
  ...terminalGrids,
  ...text,
  ...window,
};
