// First: some originals read `window` while they load.
import './record/page';
import accounts from './record/accounts';
import board from './record/board';
import fields from './record/fields';
import focus from './record/focus';
import formats from './record/formats';
import keys from './record/keys';
import panels from './record/panels';
import progress from './record/progress';
import sharedState from './record/shared-state';
import text from './record/text';

export default {
  ...accounts,
  ...board,
  ...fields,
  ...focus,
  ...formats,
  ...keys,
  ...panels,
  ...progress,
  ...sharedState,
  ...text,
};
